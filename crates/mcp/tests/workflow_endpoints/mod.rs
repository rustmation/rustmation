use std::time::Duration;

use sqlx::ConnectOptions;
use tokio_util::sync::CancellationToken;
use wormation_auth::token_hash;
use wormation_db::{
    flows,
    mcp_workflows::{self as store, IssueToken},
    versions,
};

use super::*;

async fn save(pool: &PgPool, owner: &Principal, id: Option<Uuid>, edition: &str) -> Uuid {
    let definition = serde_json::from_value(json!({
        "nodes": [
            {"id":"start", "type":"trigger.start"},
            {"id":"answer", "type":"core.set", "config": {"keepOnlySet":true, "assignments":[
                {"name":"edition", "type":"string", "value":edition},
                {"name":"keyword", "type":"string", "value":"{{ $json.keyword }}"}
            ]}},
            {"id":"internal", "type":"core.set", "config": {"assignments":[
                {"name":"internal", "type":"string", "value":"internal row"}
            ]}}
        ],
        "edges":[{"from":"start","to":"answer"}, {"from":"answer","to":"internal"}]
    }))
    .unwrap();
    flows::save(
        pool,
        owner.tenant_id,
        flows::Save {
            id,
            name: "Lookup",
            definition: &definition,
            enabled: true,
            settings: None,
            credentials: &[],
            registrations: &[],
        },
    )
    .await
    .unwrap()
    .unwrap()
    .id
}

fn registration(name: &str, flow: Uuid, version: i64, existing: Option<(Uuid, i64)>) -> Value {
    json!({
        "existing": existing.map(|(id, revision)| json!({"id": id, "expected_revision": revision})),
        "name": name,
        "tools": [{
            "name": name, "description": "Look up a keyword in the published edition",
            "flow": flow, "flow_version": version, "trigger_node": "start", "result_node": "answer", "result_port": "main",
            "input_schema":{"type":"object","properties":{"keyword":{"type":"string","maxLength":40}},
                "required":["keyword"],"additionalProperties": false}
        }]
    })
}

async fn access(pool: &PgPool, owner: &Principal, endpoint: Uuid) -> String {
    let token = api_tokens::generate_workflow_token();
    store::issue_token(
        pool,
        IssueToken {
            tenant: owner.tenant_id,
            endpoint,
            actor: owner.user_id.unwrap(),
            name: "Test client",
            hash: &token_hash(&token),
            expires_at: chrono::Utc::now() + chrono::TimeDelta::hours(1),
        },
    )
    .await
    .unwrap()
    .unwrap();
    token
}

fn response(result: rmcp::model::CallToolResult) -> Value {
    assert_ne!(result.is_error, Some(true), "{result:?}");
    result.structured_content.unwrap()
}

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn workflow_endpoints_use_published_versions_and_only_return_the_selected_result(
    pool: PgPool,
) {
    let other: Uuid = sqlx::query_scalar(
        "INSERT INTO tenants (slug, name) VALUES ('mcp-remote', 'Other') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let owner = user(&pool, "default").await;
    let (admin, _) = api_tokens::issue(
        &pool,
        &owner,
        "endpoint admin",
        true,
        [Scope::Admin].into(),
        None,
    )
    .await
    .unwrap();
    let router = wormation_mcp::router(
        pool.clone(),
        Registry::with_builtins(&BuiltinOptions::default()),
        RunEvents::start(pool.clone()),
        vec![],
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let transport = |path: &str, token: &str| {
        StreamableHttpClientTransport::with_client(
            reqwest::Client::new(),
            StreamableHttpClientTransportConfig::with_uri(format!("{base}{path}"))
                .auth_header(token.to_owned()),
        )
    };
    let admin = ().serve(transport("/mcp", &admin)).await.unwrap();
    let flow = save(&pool, &owner, None, "first").await;
    let mut ids = Vec::new();
    for (name, id) in [
        ("lookup_article", flow),
        ("lookup_other", save(&pool, &owner, None, "other").await),
    ] {
        let endpoint = response(
            admin
                .call_tool(tool(
                    "publish_workflow_endpoint",
                    registration(name, id, 1, None),
                ))
                .await
                .unwrap(),
        );
        ids.push(endpoint["id"].as_str().unwrap().parse::<Uuid>().unwrap());
    }
    let endpoint = ids[0];
    let main_path = format!("/mcp/workflows/{}/{endpoint}", owner.tenant_id);
    let other_path = format!("/mcp/workflows/{}/{}", owner.tenant_id, ids[1]);
    let main_token = access(&pool, &owner, endpoint).await;
    let other_token = access(&pool, &owner, ids[1]).await;
    assert!(().serve(transport(&other_path, &main_token)).await.is_err());
    assert!(
        ().serve(transport(
            &format!("/mcp/workflows/{other}/{endpoint}"),
            &main_token
        ))
        .await
        .is_err()
    );
    assert!(().serve(transport("/mcp", &main_token)).await.is_err());
    let main = ().serve(transport(&main_path, &main_token)).await.unwrap();
    let other_client = ().serve(transport(&other_path, &other_token)).await.unwrap();
    for (client, expected) in [(&main, "lookup_article"), (&other_client, "lookup_other")] {
        let listed = client.list_tools(None).await.unwrap();
        let names = listed
            .tools
            .iter()
            .map(|tool| tool.name.as_ref())
            .collect::<Vec<_>>();
        assert_eq!(names, [expected, "get_call_status"]);
        assert_eq!(listed.tools[0].input_schema["required"], json!(["keyword"]));
    }
    let invalid = main
        .call_tool(tool("lookup_article", json!({"keyword":12})))
        .await
        .unwrap();
    assert_eq!(invalid.is_error, Some(true));
    assert_eq!(
        queue::depth(&pool).await.unwrap(),
        0,
        "invalid input must not enqueue"
    );
    assert!(main.call_tool(tool("list_flows", json!({}))).await.is_err());
    assert!(
        main.call_tool(tool("lookup_other", json!({"keyword":"isolated"})))
            .await
            .is_err()
    );

    // Saving a new draft leaves the reviewed version available.
    save(&pool, &owner, Some(flow), "second").await;
    let pending = response(
        main.call_tool(tool("lookup_article", json!({"keyword":"coffee"})))
            .await
            .unwrap(),
    );
    assert_eq!(pending["status"], "queued");
    assert_eq!(pending["flow_version"], 1);
    let call_id = pending["call_id"].clone();
    let denied = other_client
        .call_tool(tool("get_call_status", json!({"call_id":call_id})))
        .await
        .unwrap();
    assert_eq!(denied.is_error, Some(true));

    let shutdown = CancellationToken::new();
    let worker = tokio::spawn(wormation_worker::embedded(
        pool.connect_options().to_url_lossy().to_string(),
        false,
        false,
        None,
        shutdown.clone(),
    ));
    let run: Uuid = call_id.as_str().unwrap().parse().unwrap();
    let event = RunEvents::start(pool.clone());
    assert_eq!(
        wormation_app::runs::wait(&pool, &event, owner.tenant_id, run, 15)
            .await
            .unwrap()
            .status,
        RunStatus::Succeeded
    );
    let result = response(
        main.call_tool(tool("get_call_status", json!({"call_id": call_id})))
            .await
            .unwrap(),
    );
    assert_eq!(
        result["items"],
        json!([{"edition":"first","keyword":"coffee"}])
    );
    assert!(!result.to_string().contains("internal row"));

    versions::publish(
        &pool,
        owner.tenant_id,
        versions::Publish {
            table_authority: Default::default(),
            flow,
            draft_version: 2,
            published_version: Some(1),
            actor: owner.user_id,
            registrations: &[],
            credentials: &[],
        },
    )
    .await
    .unwrap()
    .unwrap();
    let main = ().serve(transport(&main_path, &main_token)).await.unwrap();
    assert_eq!(main.list_tools(None).await.unwrap().tools.len(), 1);
    assert!(
        main.call_tool(tool("lookup_article", json!({"keyword":"coffee"})))
            .await
            .is_err()
    );
    let revised = response(
        admin
            .call_tool(tool(
                "publish_workflow_endpoint",
                registration("lookup_article", flow, 2, Some((endpoint, 1))),
            ))
            .await
            .unwrap(),
    );
    assert_eq!(revised["revision"], 2);
    let result = response(
        main.call_tool(tool("lookup_article", json!({"keyword":"coffee"})))
            .await
            .unwrap(),
    );
    assert_eq!(result["flow_version"], 2);
    assert_eq!(
        result["items"],
        json!([{"edition":"second","keyword":"coffee"}])
    );
    let result = response(
        other_client
            .call_tool(tool("lookup_other", json!({"keyword":"tea"})))
            .await
            .unwrap(),
    );
    assert_eq!(
        result["items"],
        json!([{"edition":"other","keyword":"tea"}])
    );

    let unpublished = response(
        admin
            .call_tool(tool(
                "unpublish_workflow_endpoint",
                json!({"id": endpoint, "expected_revision": 2}),
            ))
            .await
            .unwrap(),
    );
    assert_eq!(unpublished["published"], false);
    assert!(
        main.call_tool(tool("lookup_article", json!({"keyword":"coffee"})))
            .await
            .is_err()
    );
    shutdown.cancel();
    tokio::time::timeout(Duration::from_secs(5), worker)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    server.abort();
}
