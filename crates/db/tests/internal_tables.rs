use serde_json::{Value, json};
use wormation_db::{DEFAULT_TENANT_ID as TENANT, PgPool, Uuid, internal_tables::*};

async fn create(pool: &PgPool, name: &str) -> Schema {
    update_schema(
        pool,
        TENANT,
        None,
        None,
        None,
        SchemaEdit::CreateTable { name: name.into() },
    )
    .await
    .unwrap()
    .unwrap()
}

async fn alter(pool: &PgPool, schema: &Schema, change: SchemaEdit) -> Result<Option<Schema>> {
    update_schema(
        pool,
        TENANT,
        None,
        Some(schema.table.id),
        Some(schema.table.revision),
        change,
    )
    .await
}

async fn add(
    pool: &PgPool,
    schema: &Schema,
    name: &str,
    kind: Kind,
    target: Option<Uuid>,
    label: Option<Uuid>,
) -> Schema {
    alter(
        pool,
        schema,
        SchemaEdit::AddColumn {
            column: ColumnSpec {
                name: name.into(),
                kind,
                length: None,
                target_table: target,
                label_column: label,
            },
        },
    )
    .await
    .unwrap()
    .unwrap()
}

async fn write(pool: &PgPool, table: Uuid, changes: &[RowEdit]) -> Result<Vec<Row>> {
    let mut tx = pool.begin().await?;
    set_timeouts(&mut tx).await?;
    let schema = row_schema(&mut tx, TENANT, table, true).await?;
    let rows = edit_rows(&mut tx, TENANT, None, &schema, changes).await?;
    tx.commit().await?;
    Ok(rows)
}

fn create_row(values: impl IntoIterator<Item = (Uuid, Value)>) -> RowEdit {
    RowEdit::Create {
        cells: CellPatch {
            values: values.into_iter().collect(),
            ..Default::default()
        },
    }
}

async fn page(pool: &PgPool, table: Uuid, query: &RowQuery, bytes: usize) -> Result<RowPage> {
    let mut tx = pool.begin().await?;
    set_timeouts(&mut tx).await?;
    let schema = row_schema(&mut tx, TENANT, table, false).await?;
    list_rows(&mut tx, TENANT, &schema, query, bytes).await
}

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn typed_rows_links_filters_and_cursors_are_tenant_scoped(pool: PgPool) {
    let mut customers = create(&pool, " Customers ").await;
    assert_eq!(customers.table.name, "Customers");
    assert!(matches!(
        update_schema(
            &pool,
            TENANT,
            None,
            None,
            None,
            SchemaEdit::CreateTable {
                name: "customers".into()
            }
        )
        .await,
        Err(Error::Conflict(_))
    ));
    customers = add(&pool, &customers, "Name", Kind::Varchar, None, None).await;
    let label = customers.columns[0].id;
    let customer = write(
        &pool,
        customers.table.id,
        &[create_row([(label, json!("Münch_100%"))])],
    )
    .await
    .unwrap()
    .remove(0);
    let mut requests = create(&pool, "Requests").await;
    let cases = [
        (
            "Customer",
            Kind::Link,
            json!(customer.id),
            json!(customer.id),
        ),
        ("Quantity", Kind::Int, json!(i32::MIN), json!(i32::MIN)),
        (
            "Sequence",
            Kind::Bigint,
            json!("9223372036854775807"),
            json!("9223372036854775807"),
        ),
        ("Ratio", Kind::Float, json!(1.25), json!(1.25)),
        ("Paid", Kind::Boolean, json!(false), json!(false)),
        ("Title", Kind::Varchar, json!(""), json!("")),
        ("Detail", Kind::Text, json!("日本語"), json!("日本語")),
        ("Data", Kind::Json, Value::Null, Value::Null),
        ("Day", Kind::Date, json!("2028-02-29"), json!("2028-02-29")),
        (
            "Local",
            Kind::Datetime,
            json!("2028-02-29T12:31:45"),
            json!("2028-02-29T12:31:45"),
        ),
        (
            "Recorded",
            Kind::Timestamp,
            json!("2028-02-29T12:31:45.1234+02:00"),
            json!("2028-02-29T10:31:45.1234Z"),
        ),
        ("Clock", Kind::Time, json!("12:31:45"), json!("12:31:45")),
        (
            "Amount",
            Kind::Money,
            json!("-999999999999999.9999"),
            json!("-999999999999999.9999"),
        ),
    ];
    for (name, kind, _, _) in &cases {
        let link = *kind == Kind::Link;
        requests = add(
            &pool,
            &requests,
            name,
            *kind,
            link.then_some(customers.table.id),
            link.then_some(label),
        )
        .await;
    }
    let link = requests.columns[0].id;
    let json_column = requests.columns[7].id;
    let requests_id = requests.table.id;
    let values = || {
        requests
            .columns
            .iter()
            .zip(&cases)
            .map(|(column, (_, _, input, _))| (column.id, input.clone()))
    };
    let rows = write(&pool, requests_id, &[create_row(values()), create_row([])])
        .await
        .unwrap();
    assert_eq!(rows[0].values.0.len(), cases.len());
    for (column, (_, _, _, expected)) in requests.columns.iter().zip(&cases) {
        assert_eq!(&rows[0].values.0[&column.id], expected, "{}", column.name);
    }
    assert!(!rows[1].values.0.contains_key(&json_column));
    let mut tx = pool.begin().await.unwrap();
    let labels = link_labels(&mut tx, TENANT, &requests, &rows)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(labels[&rows[0].id][&link], "Münch_100%");

    let empty = |operator| Filter {
        column: json_column,
        operator,
        value: Value::Null,
        upper: Value::Null,
    };
    for (operator, expected) in [
        (FilterOperator::Equal, rows[0].id),
        (FilterOperator::Empty, rows[1].id),
    ] {
        let selected = page(
            &pool,
            requests_id,
            &RowQuery {
                filters: vec![empty(operator)],
                ..Default::default()
            },
            PAGE_BYTES,
        )
        .await
        .unwrap();
        assert_eq!(
            selected.rows.iter().map(|row| row.id).collect::<Vec<_>>(),
            [expected]
        );
    }
    let first = page(
        &pool,
        requests_id,
        &RowQuery {
            limit: Some(1),
            ..Default::default()
        },
        PAGE_BYTES,
    )
    .await
    .unwrap();
    let cursor = first.next_cursor.clone();
    let next = page(
        &pool,
        requests_id,
        &RowQuery {
            cursor: cursor.clone(),
            ..Default::default()
        },
        PAGE_BYTES,
    )
    .await
    .unwrap();
    assert!(first.rows[0].id < next.rows[0].id);
    assert!(!next.has_more);
    assert!(matches!(
        page(
            &pool,
            requests_id,
            &RowQuery {
                cursor: cursor.clone(),
                filters: vec![empty(FilterOperator::Empty)],
                ..Default::default()
            },
            PAGE_BYTES
        )
        .await,
        Err(Error::Conflict(_))
    ));

    let renamed = alter(
        &pool,
        &requests,
        SchemaEdit::RenameColumn {
            column_id: link,
            name: "Account".into(),
        },
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(renamed.columns[0].id, link);
    assert_eq!(renamed.columns[0].key, requests.columns[0].key);
    assert!(matches!(
        page(
            &pool,
            requests_id,
            &RowQuery {
                cursor,
                ..Default::default()
            },
            PAGE_BYTES
        )
        .await,
        Err(Error::Conflict(_))
    ));
    assert!(matches!(
        alter(
            &pool,
            &requests,
            SchemaEdit::DeleteColumn { column_id: link }
        )
        .await,
        Err(Error::Conflict(_))
    ));
    assert!(matches!(
        alter(&pool, &customers, SchemaEdit::DeleteTable).await,
        Err(Error::Conflict(_))
    ));
    let blocked = write(
        &pool,
        customers.table.id,
        &[RowEdit::Delete {
            id: customer.id,
            revision: Some(customer.revision),
        }],
    )
    .await
    .unwrap_err();
    assert!(
        blocked.to_string().contains("“Account” in “Requests”"),
        "{blocked:?}"
    );
    let missing = write(
        &pool,
        requests_id,
        &[create_row([(link, json!(Uuid::new_v4()))])],
    )
    .await
    .unwrap_err();
    assert!(
        missing
            .to_string()
            .contains("Account: linked row is unavailable"),
        "{missing}"
    );
    assert!(matches!(
        write(
            &pool,
            requests_id,
            &[
                create_row([]),
                create_row([(requests.columns[12].id, json!("0.12345"))])
            ]
        )
        .await,
        Err(Error::Invalid(_))
    ));
    assert_eq!(
        page(&pool, requests_id, &RowQuery::default(), PAGE_BYTES)
            .await
            .unwrap()
            .rows
            .len(),
        2
    );

    let cleared = write(
        &pool,
        requests_id,
        &[RowEdit::Update {
            id: rows[0].id,
            revision: Some(rows[0].revision),
            cells: CellPatch {
                clear: [link, json_column].into(),
                ..Default::default()
            },
        }],
    )
    .await
    .unwrap()
    .remove(0);
    assert!(!cleared.values.0.contains_key(&json_column));
    assert!(matches!(
        write(
            &pool,
            requests_id,
            &[RowEdit::Delete {
                id: rows[0].id,
                revision: Some(rows[0].revision)
            }]
        )
        .await,
        Err(Error::Conflict(_))
    ));
    write(
        &pool,
        customers.table.id,
        &[RowEdit::Delete {
            id: customer.id,
            revision: Some(customer.revision),
        }],
    )
    .await
    .unwrap();
    let removed = alter(
        &pool,
        &renamed,
        SchemaEdit::DeleteColumn { column_id: link },
    )
    .await
    .unwrap()
    .unwrap();
    let replaced = add(
        &pool,
        &removed,
        "Account",
        Kind::Link,
        Some(customers.table.id),
        None,
    )
    .await;
    let new = replaced.columns.last().unwrap();
    assert_ne!(new.id, link);
    assert_ne!(new.key, renamed.columns[0].key);
    let other: Uuid = sqlx::query_scalar(
        "INSERT INTO tenants (slug, name) VALUES ('table-other', 'Other') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(tables(&pool, other, "").await.unwrap().is_empty());
    assert!(matches!(
        schema(&pool, other, requests_id).await,
        Err(Error::Missing("table"))
    ));
    update_schema(
        &pool,
        other,
        None,
        None,
        None,
        SchemaEdit::CreateTable {
            name: "Requests".into(),
        },
    )
    .await
    .unwrap();
}

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn byte_limited_pages_and_concurrent_link_or_delete_keep_all_rows_consistent(pool: PgPool) {
    let target = create(&pool, "Targets").await;
    let target_row = write(&pool, target.table.id, &[create_row([])])
        .await
        .unwrap()
        .remove(0);
    let source = add(
        &pool,
        &create(&pool, "Sources").await,
        "Reference",
        Kind::Link,
        Some(target.table.id),
        None,
    )
    .await;
    let text = add(&pool, &source, "Text", Kind::Text, None, None).await;
    let create = [create_row([(text.columns[0].id, json!(target_row.id))])];
    let delete = [RowEdit::Delete {
        id: target_row.id,
        revision: Some(target_row.revision),
    }];
    let (created, deleted) = tokio::join!(
        write(&pool, source.table.id, &create),
        write(&pool, target.table.id, &delete),
    );
    assert_ne!(created.is_ok(), deleted.is_ok());
    if let Err(error) = created {
        assert!(matches!(error, Error::Invalid(_)), "{error:?}");
    }
    if let Err(error) = deleted {
        assert!(matches!(error, Error::Conflict(_)), "{error:?}");
    }
    let inserted = write(
        &pool,
        source.table.id,
        &[
            create_row([(text.columns[1].id, json!("a".repeat(9000)))]),
            create_row([(text.columns[1].id, json!("b".repeat(9000)))]),
            create_row([(text.columns[1].id, json!("c".repeat(9000)))]),
        ],
    )
    .await
    .unwrap();
    let mut ids = Vec::new();
    let mut cursor = None;
    let filter = Filter {
        column: text.columns[1].id,
        operator: FilterOperator::NotEmpty,
        value: Value::Null,
        upper: Value::Null,
    };
    loop {
        let part = page(
            &pool,
            source.table.id,
            &RowQuery {
                cursor,
                filters: vec![filter.clone()],
                ..Default::default()
            },
            10_000,
        )
        .await
        .unwrap();
        assert_eq!(part.rows.len(), 1);
        ids.push(part.rows[0].id);
        cursor = part.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    let mut expected = inserted.into_iter().map(|row| row.id).collect::<Vec<_>>();
    expected.sort_unstable();
    assert_eq!(ids, expected);
}

#[sqlx::test(migrations = false)]
#[ignore = "needs Postgres (just test-db)"]
async fn upgrade_provisions_the_catalog_for_existing_and_new_tenants(pool: PgPool) {
    wormation_db::MIGRATOR
        .run_to(20261212031000, &pool)
        .await
        .unwrap();
    let existing: Uuid = sqlx::query_scalar(
        "INSERT INTO tenants (slug, name) VALUES ('old-table-tenant', 'Existing') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let flow: Uuid = sqlx::query_scalar(
        "WITH workflow AS (
             INSERT INTO flows (tenant_id, name, definition, enabled, published_version)
             VALUES ($1, 'Existing workflow', '{\"nodes\":[],\"edges\":[]}', true, 1)
             RETURNING id, definition
         ), snapshot AS (
             INSERT INTO flow_versions (tenant_id, flow_id, version, name, definition, settings)
             SELECT $1, id, 1, 'Existing workflow', definition, '{}' FROM workflow
         )
         SELECT id FROM workflow",
    )
    .bind(existing)
    .fetch_one(&pool)
    .await
    .unwrap();
    wormation_db::MIGRATOR.run(&pool).await.unwrap();
    let access: i16 = sqlx::query_scalar("SELECT internal_table_access FROM flow_versions WHERE tenant_id = $1 AND flow_id = $2 AND version = 1")
        .bind(existing).bind(flow).fetch_one(&pool).await.unwrap();
    assert_eq!(access, Access::None.code());
    let new: Uuid = sqlx::query_scalar(
        "INSERT INTO tenants (slug, name) VALUES ('new-table-tenant', 'New') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    for (tenant, namespace) in [
        (existing, "tenant_old_table_tenant"),
        (new, "tenant_new_table_tenant"),
    ] {
        let schema = update_schema(
            &pool,
            tenant,
            None,
            None,
            None,
            SchemaEdit::CreateTable {
                name: "Customers".into(),
            },
        )
        .await
        .unwrap()
        .unwrap();
        let qualified = format!("{namespace}.it_{}", schema.table.id.simple());
        assert!(
            sqlx::query_scalar::<_, bool>("SELECT to_regclass($1) IS NOT NULL")
                .bind(qualified)
                .fetch_one(&pool)
                .await
                .unwrap()
        );
    }
}
