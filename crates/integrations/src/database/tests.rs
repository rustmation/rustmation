use std::{collections::BTreeMap, time::Instant};

use wormation_credentials::{CredentialResolver, ResolveError, SecretFields};
use wormation_db::{Uuid, credential_jobs::DatabaseCatalogRequest};
use wormation_nodes::{NodeContext, PortItems, RunInfo, execute_with_parameters};

use super::*;

struct TestCredential {
    db: Database,
    port: String,
}

impl TestCredential {
    fn resolved(&self) -> Resolved {
        Resolved {
            kind: self.db.credential_kind().into(),
            public: BTreeMap::from([
                ("host".into(), "127.0.0.1".into()),
                ("port".into(), self.port.clone()),
                (
                    "username".into(),
                    if matches!(self.db, Database::Postgres) {
                        "postgres".into()
                    } else {
                        "root".into()
                    },
                ),
                ("database".into(), "wormation_test".into()),
                ("tls".into(), "disable".into()),
            ]),
            secrets: SecretFields::from_strings(BTreeMap::from([(
                "password".into(),
                "wormation-test".into(),
            )])),
        }
    }

    async fn execute(&self, mut config: Value, input: Vec<Value>) -> Result<PortItems, NodeError> {
        config["credential"] = json!(Uuid::nil());
        match execute_with_parameters(
            &self.db,
            NodeContext {
                node_id: "database",
                config: &config,
                inputs: BTreeMap::from([("main".into(), input)]),
                run: RunInfo {
                    run_id: "test",
                    tenant_id: None,
                    manual: true,
                    input: &Value::Null,
                    variables: &Value::Null,
                },
                resumed: false,
                credentials: self,
                collect_item_errors: false,
                cancellation: Default::default(),
                node_outputs: None,
                lineage: None,
                ai: None,
            },
        )
        .await?
        {
            NodeResult::Output(ports) => Ok(ports),
            _ => panic!("expected database output"),
        }
    }

    async fn sql(&self, operation: &str, sql: &str) -> PortItems {
        self.execute(
            json!({"operation": operation, "sql": sql, "sqlVersion": 1}),
            vec![json!({})],
        )
        .await
        .unwrap()
    }
}

#[async_trait]
impl CredentialResolver for TestCredential {
    async fn resolve(&self, _: Uuid) -> Result<Resolved, ResolveError> {
        Ok(self.resolved())
    }
}

#[tokio::test]
async fn live_postgres_database_nodes() {
    live(Database::Postgres, "WORMATION_TEST_DATABASE_POSTGRES_PORT").await;
}

#[tokio::test]
async fn live_mysql_database_nodes() {
    live(Database::Mysql, "WORMATION_TEST_DATABASE_MYSQL_PORT").await;
}

#[tokio::test]
async fn live_mariadb_database_nodes() {
    live(Database::Mariadb, "WORMATION_TEST_DATABASE_MARIADB_PORT").await;
}

struct CacheRedis(String);

#[async_trait]
impl CredentialResolver for CacheRedis {
    async fn resolve(&self, _: Uuid) -> Result<Resolved, ResolveError> {
        Ok(Resolved {
            kind: "redis".into(),
            public: BTreeMap::from([
                ("host".into(), "127.0.0.1".into()),
                ("port".into(), self.0.clone()),
                ("tls".into(), "disable".into()),
            ]),
            secrets: SecretFields::from_strings(BTreeMap::new()),
        })
    }
}

#[tokio::test]
async fn live_content_cache_pilot_matches_redis_and_postgres() {
    let (Ok(pg_port), Ok(redis_port)) = (
        std::env::var("WORMATION_TEST_DATABASE_POSTGRES_PORT"),
        std::env::var("WORMATION_TEST_VALKEY_PORT"),
    ) else {
        eprintln!(
            "Skipping: set WORMATION_TEST_DATABASE_POSTGRES_PORT and WORMATION_TEST_VALKEY_PORT"
        );
        return;
    };
    let pg = TestCredential {
        db: Database::Postgres,
        port: pg_port,
    };
    let credentials = CacheRedis(redis_port);
    let mut registry = wormation_nodes::Registry::with_builtins(&Default::default());
    crate::kv::register(&mut registry);
    let redis = registry.get("integration.redis").unwrap();
    let id = Uuid::new_v4().simple().to_string();
    let relation = format!("cache_pilot_{id}");
    let key = format!("https://example.test/articles/{id}");
    pg.sql("execute", &format!(
        "CREATE TABLE {relation} (url text PRIMARY KEY, content jsonb NOT NULL, expires_at timestamptz NOT NULL)"
    )).await;

    let redis_call = async |operation: &str, ttl: u32, document: &Value| {
        let config = json!({
            "credential": Uuid::nil(), "operation": operation, "key": "{{ $json.url }}",
            "value": "{{ $json.document }}", "expires": ttl,
        });
        let output = redis
            .execute(NodeContext {
                node_id: "redis",
                config: &config,
                inputs: PortItems::from([(
                    "main".into(),
                    vec![json!({"url": key, "document": document.to_string()})],
                )]),
                run: RunInfo {
                    run_id: "cache-pilot",
                    tenant_id: None,
                    manual: true,
                    input: &Value::Null,
                    variables: &Value::Null,
                },
                resumed: false,
                credentials: &credentials,
                collect_item_errors: false,
                cancellation: Default::default(),
                node_outputs: None,
                lineage: None,
                ai: None,
            })
            .await
            .unwrap();
        let NodeResult::Output(ports) = output else {
            panic!("expected Redis output")
        };
        ports["main"][0].clone()
    };
    let lookup = json!({
        "operation": "query", "sqlVersion": 1,
        "sql": format!("SELECT content FROM {relation} WHERE url = $1 AND expires_at > now()"),
        "parameters": ["{{ $json.url }}"],
    });
    let input =
        |doc: &Value, ttl| vec![json!({"url": key, "document": doc.to_string(), "ttl": ttl})];
    let upsert = json!({
        "operation": "execute", "sqlVersion": 1,
        "sql": format!("INSERT INTO {relation} (url, content, expires_at)
            VALUES ($1, $2::text::jsonb, now() + make_interval(secs => $3::bigint::float8))
            ON CONFLICT (url) DO UPDATE SET content = EXCLUDED.content, expires_at = EXCLUDED.expires_at"),
        "parameters": ["{{ $json.url }}", "{{ $json.document }}", "{{ $json.ttl }}"],
    });
    assert!(redis_call("get", 0, &Value::Null).await["value"].is_null());
    assert!(
        pg.execute(lookup.clone(), input(&Value::Null, 0))
            .await
            .unwrap()["main"]
            .is_empty()
    );

    let current = json!({"title":"Käse & Kaffee","body":"Corrected article","revision":2});
    for doc in [
        json!({"title":"Käse & Kaffee","body":"Original article","revision":1}),
        current.clone(),
    ] {
        assert_eq!(redis_call("set", 30, &doc).await["stored"], true);
        assert_eq!(
            pg.execute(upsert.clone(), input(&doc, 30)).await.unwrap()["main"][0]["rowsAffected"],
            1
        );
        let redis_hit = redis_call("get", 0, &Value::Null).await;
        assert_eq!(
            serde_json::from_str::<Value>(redis_hit["value"].as_str().unwrap()).unwrap(),
            doc
        );
        assert_eq!(
            pg.execute(lookup.clone(), input(&Value::Null, 0))
                .await
                .unwrap()["main"][0]["content"],
            doc
        );
    }
    let mut redis_ms = Vec::new();
    let mut pg_ms = Vec::new();
    for _ in 0..30 {
        let start = Instant::now();
        let redis_hit = redis_call("get", 0, &Value::Null).await;
        redis_ms.push(start.elapsed());
        assert_eq!(
            serde_json::from_str::<Value>(redis_hit["value"].as_str().unwrap()).unwrap(),
            current
        );
        let start = Instant::now();
        let pg_hit = pg
            .execute(lookup.clone(), input(&Value::Null, 0))
            .await
            .unwrap();
        pg_ms.push(start.elapsed());
        assert_eq!(pg_hit["main"][0]["content"], current);
    }
    redis_ms.sort();
    pg_ms.sort();
    println!(
        "30 verified content hits per node, p50/p95 including connection: Redis {:.3}/{:.3} ms; PostgreSQL {:.3}/{:.3} ms",
        redis_ms[14].as_secs_f64() * 1000.0,
        redis_ms[28].as_secs_f64() * 1000.0,
        pg_ms[14].as_secs_f64() * 1000.0,
        pg_ms[28].as_secs_f64() * 1000.0,
    );

    redis_call("set", 1, &current).await;
    pg.execute(upsert, input(&current, 1)).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    assert!(redis_call("get", 0, &Value::Null).await["value"].is_null());
    assert!(pg.execute(lookup, input(&Value::Null, 0)).await.unwrap()["main"].is_empty());
    pg.sql("execute", &format!("DROP TABLE {relation}")).await;
    println!("Both caches verified cold miss, initial fill, overwrite by key, and expiry miss.");
}

async fn live(db: Database, port_var: &str) {
    let Ok(port) = std::env::var(port_var) else {
        eprintln!("Skipping: {port_var} is not set");
        return;
    };
    let fixture = TestCredential { db, port };
    let namespace = if matches!(db, Database::Postgres) {
        "public"
    } else {
        "wormation_test"
    };
    let relation = format!("order rows {}", &Uuid::new_v4().simple().to_string()[..12]);
    let table = format!(
        "{}.{}",
        db.quote(namespace).unwrap(),
        db.quote(&relation).unwrap()
    );
    let sort_column = db.quote("sort group").unwrap();
    fixture
        .sql(
            "execute",
            &format!("CREATE TABLE {table} (id INTEGER PRIMARY KEY, {sort_column} INTEGER, name VARCHAR(64), amount DECIMAL(20, 2))"),
        )
        .await;
    let inserted = fixture
        .execute(
            json!({"operation":"insert", "namespace": namespace, "relation": relation,
                   "values": r#"{"id": 2, "sort group": 1, "name": "O'Reilly"}"#}),
            vec![json!({})],
        )
        .await
        .unwrap();
    assert_eq!(inserted["main"], vec![json!({"rowsAffected": 1})]);
    fixture
        .sql(
            "execute",
            &format!(
                "INSERT INTO {table} VALUES (1, 1, 'first', 123456789012345.67), (3, 2, 'third', NULL), (4, NULL, 'ignored', NULL)"
            ),
        )
        .await;
    fixture
        .execute(
            json!({"operation":"upsert", "namespace":namespace, "relation":relation,
                   "keys":"id", "values": r#"{"id": 3, "sort group": 2, "name": "updated"}"#}),
            vec![json!({})],
        )
        .await
        .unwrap();

    let mut request = DatabaseCatalogRequest {
        namespace: None,
        relation: None,
        search: namespace.into(),
        offset: 0,
        limit: 50,
    };
    let connection = Instant::now();
    test(&fixture.resolved()).await.unwrap();
    let connect_elapsed = connection.elapsed();
    let page = browse(&fixture.resolved(), &request).await.unwrap();
    assert!(page.names.iter().any(|name| name == namespace));
    request.search = relation.clone();
    request.namespace = Some(namespace.into());
    assert_eq!(
        browse(&fixture.resolved(), &request).await.unwrap().names,
        [relation.as_str()]
    );
    request.search.clear();
    request.relation = Some(relation.clone());
    request.limit = 2;
    let page = browse(&fixture.resolved(), &request).await.unwrap();
    assert_eq!(page.names, ["amount", "id"]);
    request.offset = page.next_offset.unwrap();
    let last = browse(&fixture.resolved(), &request).await.unwrap();
    assert_eq!(last.names, ["name", "sort group"]);
    assert_eq!(last.next_offset, None);

    let mut config = json!({
        "operation": "select", "namespace": namespace, "relation": relation,
        "columns": ["id", "name"],
        "filters": [
            {"column": "sort group", "operator": "isNotNull"},
            {"column": "id", "operator": "in", "value": "{{ $json.ids }}"}
        ],
        "sort": [{"column": "sort group", "direction": "asc"}],
        "limit": 2, "pagination": true, "offset": "{{ $json.offset }}"
    });
    let start = Instant::now();
    let first = fixture
        .execute(config.clone(), vec![json!({"ids":[1,2,3,4], "offset":0})])
        .await
        .unwrap();
    let built_elapsed = start.elapsed();
    assert_eq!(
        first["main"],
        [
            json!({"id":1,"name":"first"}),
            json!({"id":2,"name":"O'Reilly"})
        ]
    );
    assert_eq!(
        first["page"],
        [json!({"rowsReturned":2,"hasMore":true,"nextOffset":2})]
    );
    let raw = Instant::now();
    let equivalent = fixture.sql("query", &format!("SELECT id, name FROM {table} WHERE {sort_column} IS NOT NULL AND id IN (1,2,3,4) ORDER BY {sort_column}, id LIMIT 2")).await;
    eprintln!(
        "{} smoke timing: connect={connect_elapsed:?} select_rows={built_elapsed:?} raw_sql={:?}",
        db.kind(),
        raw.elapsed()
    );
    assert_eq!(first["main"], equivalent["main"]);
    let last = fixture
        .execute(config.clone(), vec![json!({"ids":[1,2,3,4], "offset":2})])
        .await
        .unwrap();
    assert_eq!(last["main"], [json!({"id":3,"name":"updated"})]);
    let empty = fixture
        .execute(config.clone(), vec![json!({"ids":[1,2,3,4], "offset":8})])
        .await
        .unwrap();
    assert!(empty["main"].is_empty());
    assert_eq!(
        empty["page"],
        [json!({"rowsReturned":0,"hasMore":false,"nextOffset":null})]
    );
    let mut grouped = config.clone();
    grouped["filters"] = json!({
        "combinator": "and",
        "children": [
            {"combinator": "or", "children": [
                {"column": "name", "operator": "eq", "value": "{{ $json.name }}"},
                {"column": "id", "operator": "in", "value": [1, 3]}
            ]},
            {"column": "sort group", "operator": "isNotNull"}
        ]
    });
    for (offset, rows, has_more, next_offset) in [
        (0, 2, true, json!(2)),
        (2, 1, false, Value::Null),
        (4, 0, false, Value::Null),
    ] {
        let output = fixture
            .execute(
                grouped.clone(),
                vec![json!({"name":"O'Reilly", "offset":offset})],
            )
            .await
            .unwrap();
        let bind = db.marker(1);
        let expected = fixture.execute(json!({
            "operation":"query", "sqlVersion":1, "sql":format!(
                "SELECT id, name FROM {table} WHERE (name = {bind} OR id IN (1, 3)) AND {sort_column} IS NOT NULL ORDER BY {sort_column}, id LIMIT 2 OFFSET {offset}"
            ),
            "parameters": ["O'Reilly"]
        }), vec![json!({})]).await.unwrap();
        assert_eq!(output["main"], expected["main"]);
        assert_eq!(
            output["page"],
            [json!({
                "rowsReturned":rows, "hasMore":has_more, "nextOffset":next_offset
            })]
        );
    }
    let mut precedence = grouped.clone();
    precedence["filters"]["children"][0]["children"][1]["value"] = json!([1, 3, 4]);
    precedence["pagination"] = json!(false);
    precedence["limit"] = json!(10);
    let output = fixture
        .execute(precedence, vec![json!({"name":"O'Reilly"})])
        .await
        .unwrap();
    assert_eq!(
        output["main"].len(),
        3,
        "the null condition applies to both OR branches"
    );
    let mut invalid = grouped.clone();
    invalid["filters"]["children"][0]["children"] = json!([]);
    assert!(db.check_config(&invalid).unwrap_err().contains("filters.1"));
    invalid["filters"]["children"] =
        json!(vec![json!({"column":"id","operator":"eq","value":1}); 65]);
    assert!(
        db.check_config(&invalid)
            .unwrap_err()
            .contains("filters.65")
    );
    assert!(serde_json::from_value::<Vec<Value>>(grouped["filters"].clone()).is_err());
    let mut bound = grouped.clone();
    bound["pagination"] = json!(false);
    bound["$expressions"] = json!({
        "filters": "{{ $json.conditions }}",
        "filterMatch": "{{ $json.match }}"
    });
    let result = fixture
        .execute(
            bound,
            vec![json!({
                "conditions": [
                    {"column":"id","operator":"eq","value":2},
                    {"column":"id","operator":"eq","value":3}
                ],
                "match": "any"
            })],
        )
        .await
        .unwrap();
    assert_eq!(
        result["main"],
        [
            json!({"id":2,"name":"O'Reilly"}),
            json!({"id":3,"name":"updated"})
        ]
    );
    let mut grouped_with_match = grouped;
    grouped_with_match["filterMatch"] = json!("all");
    assert!(db.check_config(&grouped_with_match).is_err());

    config["pagination"] = json!(false);
    config["filters"] = json!([{"column":"name","operator":"eq","value":"O'Reilly"}]);
    let filtered = fixture.execute(config, vec![json!({})]).await.unwrap();
    assert_eq!(filtered["main"], [json!({"id":2,"name":"O'Reilly"})]);
    assert!(!filtered.contains_key("page"));

    let amount = fixture
        .sql(
            "query",
            &format!("SELECT amount FROM {table} WHERE id = 1;"),
        )
        .await;
    assert_eq!(amount["main"][0]["amount"], "123456789012345.67");
    let show = if matches!(db, Database::Postgres) {
        "SHOW server_version"
    } else {
        "SHOW TABLES"
    };
    assert!(!fixture.sql("query", show).await["main"].is_empty());
    if matches!(db, Database::Postgres) {
        let changed = fixture
            .sql(
                "query",
                &format!("UPDATE {table} SET name = 'new' WHERE id = 1 RETURNING id"),
            )
            .await;
        assert_eq!(changed["main"], [json!({"id":1})]);
    }

    let sql = if matches!(db, Database::Postgres) {
        "SELECT $1::text AS name"
    } else {
        "SELECT ? AS name"
    };
    for (options, expected) in [
        (json!({}), 2),
        (json!({"sqlVersion":1}), 1),
        (json!({"sqlVersion":1,"sqlMode":"each"}), 2),
    ] {
        let mut config = options;
        config["sql"] = json!(sql);
        config["parameters"] = json!(r#"["{{ $json.name }}"]"#);
        let rows = fixture
            .execute(
                config,
                vec![json!({"name":"first"}), json!({"name":"second"})],
            )
            .await
            .unwrap();
        assert_eq!(rows["main"].len(), expected);
        assert_eq!(rows["main"][0]["name"], "first");
    }

    assert!(
        fixture
            .execute(
                json!({"sqlVersion":1,"sql":"SELECT 1; SELECT 2"}),
                vec![json!({})]
            )
            .await
            .is_err()
    );
    fixture.sql("execute", &format!("DROP TABLE {table}")).await;
}

#[test]
fn database_fields_use_the_editor_visibility_contract() {
    for db in [Database::Postgres, Database::Mysql, Database::Mariadb] {
        let schema = db.descriptor().config_schema;
        let fields = schema["fields"].as_array().unwrap();
        let sql = fields.iter().find(|field| field["name"] == "sql").unwrap();
        assert_eq!(sql["showIf"], json!({"operation":["query","execute"]}));
        assert_eq!(
            db.output_ports(&json!({"operation":"select","pagination":true})),
            ["main", "page"]
        );
        assert_eq!(
            db.output_ports(&json!({"operation":"query","pagination":true})),
            ["main"]
        );
    }
}
