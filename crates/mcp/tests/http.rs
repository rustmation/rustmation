use rmcp::{
    ServiceExt,
    model::CallToolRequestParams,
    transport::{
        StreamableHttpClientTransport, streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use rustmation_app::events::RunEvents;
use rustmation_auth::{Principal, Scope, api_tokens};
use rustmation_db::PgPool;
use rustmation_nodes::{BuiltinOptions, Registry};
use serde_json::{Value, json};

async fn user(pool: &PgPool, tenant: &str) -> Principal {
    let email = format!("{tenant}@example.invalid");
    let password = "test password for Rustmation";
    rustmation_auth::create_user(pool, tenant, &email, tenant, password)
        .await
        .unwrap();
    rustmation_auth::login(pool, &email, password)
        .await
        .unwrap()
        .unwrap()
        .1
}

fn tool(name: &'static str, args: Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
}

#[sqlx::test(migrator = "rustmation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn scoped_mcp_roundtrip(pool: PgPool) {
    sqlx::query("INSERT INTO tenants (slug, name) VALUES ('other', 'Other')")
        .execute(&pool)
        .await
        .unwrap();
    let owner = user(&pool, "default").await;
    let other = user(&pool, "other").await;
    let (writer, issued) = api_tokens::issue(
        &pool,
        &owner,
        "writer",
        false,
        [
            Scope::FlowsRead,
            Scope::FlowsWrite,
            Scope::RunsRead,
            Scope::RunsExecute,
        ]
        .into(),
        None,
    )
    .await
    .unwrap();
    let (reader, _) = api_tokens::issue(
        &pool,
        &other,
        "service reader",
        true,
        [Scope::FlowsRead].into(),
        None,
    )
    .await
    .unwrap();
    let router = rustmation_mcp::router(
        pool.clone(),
        Registry::with_builtins(&BuiltinOptions::default()),
        RunEvents::start(pool.clone()),
        vec![],
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let transport = |token: String| {
        StreamableHttpClientTransport::with_client(
            reqwest::Client::new(),
            StreamableHttpClientTransportConfig::with_uri(url.clone()).auth_header(token),
        )
    };
    let writer_client = ().serve(transport(writer.clone())).await.unwrap();
    let reader_client = ().serve(transport(reader)).await.unwrap();
    let catalog = writer_client
        .call_tool(tool("list_node_types", json!({})))
        .await
        .unwrap();
    let catalog = serde_json::to_value(catalog).unwrap();
    let node_types = catalog["structuredContent"]["node_types"]
        .as_array()
        .unwrap();
    for kind in [
        "core.parseJson",
        "core.parseYaml",
        "core.parseXml",
        "core.parseHtml",
        "core.parseCss",
    ] {
        let entry = node_types
            .iter()
            .find(|entry| entry["type"] == kind)
            .unwrap();
        assert_eq!(entry["category"], "Data");
        let details = writer_client
            .call_tool(tool("describe_node_type", json!({"type": kind})))
            .await
            .unwrap();
        let details = serde_json::to_value(details).unwrap();
        let text = &details["structuredContent"]["configSchema"]["fields"][0];
        assert_eq!(text["name"], "text");
        assert_eq!(text["expression"], true);
    }
    for kind in [
        "ai.chat",
        "ai.extract",
        "ai.classify",
        "ai.agent",
        "ai.embed",
    ] {
        let reply = writer_client
            .call_tool(tool("describe_node_type", json!({"type":kind})))
            .await
            .unwrap();
        let reply = serde_json::to_value(reply).unwrap();
        let field = &reply["structuredContent"]["credentials"][0];
        assert_eq!(field["field"], "credential");
        let types = field["types"].as_array().unwrap();
        assert!(types.contains(&json!("opperApi")) && types.contains(&json!("openRouterApi")));
    }
    let reply = writer_client.call_tool(tool("create_flow", json!({
        "name":"Test","operations":[{"op":"add_node","type":"core.set","id":"set","after":"start"}],
    }))).await.unwrap();
    let reply = serde_json::to_value(reply).unwrap();
    let flow = reply["structuredContent"]["id"].as_str().expect("flow ID");
    assert!(
        reader_client
            .call_tool(tool("get_flow", json!({"id":flow})))
            .await
            .is_err()
    );
    assert!(
        reader_client
            .call_tool(tool("create_flow", json!({"name":"Denied"})))
            .await
            .is_err()
    );

    assert!(writer_client.call_tool(tool("patch_flow", json!({"id":flow,"operations":[
        {"op":"rename","name":"Must roll back"}, {"op":"connect","from":"set","to":"start"}
    ]}))).await.is_err());
    let reply = writer_client
        .call_tool(tool("get_flow", json!({"id": flow})))
        .await
        .unwrap();
    let reply = serde_json::to_value(reply).unwrap();
    assert_eq!(reply["structuredContent"]["flow"]["name"], "Test");
    assert_eq!(reply["structuredContent"]["edges"][0]["to"], "set");

    writer_client
        .call_tool(tool(
            "patch_flow",
            json!({"id":flow,"parallel_nodes":true,"operations":[
                {"op":"set_node_disabled","node":"set","disabled":true}
            ]}),
        ))
        .await
        .unwrap();
    assert!(
        writer_client
            .call_tool(tool(
                "patch_flow",
                json!({"id":flow,"parallel_nodes":false,"operations":[
                    {"op":"set_node_disabled","node":"set","disabled":false},
                    {"op":"set_node_disabled","node":"start","disabled":true}
                ]})
            ))
            .await
            .is_err()
    );
    let reply = writer_client
        .call_tool(tool("get_flow", json!({"id":flow})))
        .await
        .unwrap();
    let reply = serde_json::to_value(reply).unwrap();
    assert_eq!(reply["structuredContent"]["nodes"][1]["disabled"], true);
    assert_eq!(reply["structuredContent"]["edges"][0]["to"], "set");
    assert_eq!(
        reply["structuredContent"]["settings"]["parallel_nodes"],
        true
    );

    let reply = writer_client
        .call_tool(tool("run_flow", json!({"flow_id": flow})))
        .await
        .unwrap();
    let reply = serde_json::to_value(reply).unwrap();
    let run = reply["structuredContent"]["run_id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        rustmation_db::runs::get(&pool, owner.tenant_id, run)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        rustmation_db::api_tokens::list(&pool, owner.tenant_id, owner.user_id.unwrap(), false)
            .await
            .unwrap()[0]
            .last_used_at
            .is_some()
    );
    assert!(
        rustmation_db::api_tokens::revoke(
            &pool,
            owner.tenant_id,
            owner.user_id.unwrap(),
            false,
            issued.id
        )
        .await
        .unwrap()
    );
    let status = reqwest::Client::new()
        .post(&url)
        .bearer_auth(writer)
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED);
    server.abort();
}
