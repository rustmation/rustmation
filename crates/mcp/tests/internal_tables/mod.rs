use super::{
    BuiltinOptions, PgPool, Registry, RunEvents, Scope, ServiceExt, StreamableHttpClientTransport,
    StreamableHttpClientTransportConfig, api_tokens, json, tool, user,
};

#[sqlx::test(migrator = "wormation_db::MIGRATOR")]
#[ignore = "needs Postgres (just test-db)"]
async fn scoped_internal_table_tools_use_the_same_catalog_as_the_service(pool: PgPool) {
    sqlx::query("INSERT INTO tenants (slug, name) VALUES ('table-other', 'Other')")
        .execute(&pool)
        .await
        .unwrap();
    let owner = user(&pool, "default").await;
    let other = user(&pool, "table-other").await;
    let issue = async |principal, name, scopes| {
        api_tokens::issue(&pool, principal, name, false, scopes, None)
            .await
            .unwrap()
            .0
    };
    let manager = issue(
        &owner,
        "Table manager",
        [Scope::TablesRead, Scope::TablesWrite, Scope::TablesManage].into(),
    )
    .await;
    let reader = issue(&owner, "Table reader", [Scope::TablesRead].into()).await;
    let outsider = issue(&other, "Foreign reader", [Scope::TablesRead].into()).await;
    let router = wormation_mcp::router(
        pool.clone(),
        Registry::with_builtins(&BuiltinOptions::default()),
        RunEvents::start(pool.clone()),
        vec![],
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let transport = |token| {
        StreamableHttpClientTransport::with_client(
            reqwest::Client::new(),
            StreamableHttpClientTransportConfig::with_uri(url.as_str()).auth_header(token),
        )
    };
    let manager = ().serve(transport(manager)).await.unwrap();
    let reader = ().serve(transport(reader)).await.unwrap();
    let outsider = ().serve(transport(outsider)).await.unwrap();
    let advertised = reader.list_tools(None).await.unwrap();
    let row_list = advertised
        .tools
        .iter()
        .find(|tool| tool.name == "list_internal_rows")
        .unwrap();
    let input_schema = serde_json::to_string(&row_list.input_schema).unwrap();
    for property in ["combinator", "children", "starts_with", "ends_with"] {
        assert!(input_schema.contains(property), "{input_schema}");
    }

    let request = json!({"change":{"operation":"create_table","name":"Requests"}});
    assert!(
        reader
            .call_tool(tool("edit_internal_table", request.clone()))
            .await
            .unwrap_err()
            .to_string()
            .contains("tables:manage")
    );
    let response = manager
        .call_tool(tool("edit_internal_table", request))
        .await
        .unwrap()
        .structured_content
        .unwrap();
    let table = response["schema"]["id"].as_str().unwrap();
    let schema = manager
        .call_tool(tool(
            "edit_internal_table",
            json!({
                "table_id": table, "revision": 1,
                "change":{"operation":"add_column","column":{"name":"Sequence","kind":"bigint"}},
            }),
        ))
        .await
        .unwrap()
        .structured_content
        .unwrap();
    let column = schema["schema"]["columns"][0]["id"].as_str().unwrap();
    let row = json!({"table_id": table, "change":{"operation":"create","cells":{"values":{(column):"9223372036854775807"}}}});
    assert!(
        reader
            .call_tool(tool("edit_internal_row", row.clone()))
            .await
            .unwrap_err()
            .to_string()
            .contains("tables:write")
    );
    let created = manager
        .call_tool(tool("edit_internal_row", row))
        .await
        .unwrap()
        .structured_content
        .unwrap();
    let page = reader.call_tool(tool("list_internal_rows", json!({
        "table_id": table, "query":{"filters":[{"column":column,"operator":"equal","value":"9223372036854775807"}]},
    }))).await.unwrap().structured_content.unwrap();
    assert_eq!(page["rows"][0], created);
    let grouped = json!({
        "table_id": table,
        "query": {"filters": {"combinator":"and","children":[
            {"column":column,"operator":"not_empty"},
            {"combinator":"or","children":[
                {"column":column,"operator":"equal","value":"7"},
                {"column":column,"operator":"equal","value":"9223372036854775807"}
            ]}
        ]}}
    });
    let page = reader
        .call_tool(tool("list_internal_rows", grouped.clone()))
        .await
        .unwrap()
        .structured_content
        .unwrap();
    assert_eq!(page["rows"], json!([created]));
    let view = json!({"table_id":table, "name":"Grouped", "filters":grouped["query"]["filters"]});
    assert!(
        reader
            .call_tool(tool("create_internal_table_view", view.clone()))
            .await
            .unwrap_err()
            .to_string()
            .contains("tables:write")
    );
    let saved = manager
        .call_tool(tool("create_internal_table_view", view))
        .await
        .unwrap()
        .structured_content
        .unwrap();
    let list = json!({"table_id":table});
    assert_eq!(
        reader
            .call_tool(tool("list_internal_table_views", list.clone()))
            .await
            .unwrap()
            .structured_content
            .unwrap()["views"],
        json!([saved["view"]])
    );
    assert!(
        outsider
            .call_tool(tool("list_internal_table_views", list))
            .await
            .unwrap_err()
            .to_string()
            .contains("unavailable")
    );
    let delete = json!({"table_id":table,"view_id":saved["view"]["id"]});
    assert!(
        reader
            .call_tool(tool("delete_internal_table_view", delete.clone()))
            .await
            .unwrap_err()
            .to_string()
            .contains("tables:write")
    );
    assert_eq!(
        manager
            .call_tool(tool("delete_internal_table_view", delete))
            .await
            .unwrap()
            .structured_content
            .unwrap(),
        json!({"deleted":true})
    );
    let unavailable = outsider
        .call_tool(tool("list_internal_rows", grouped))
        .await
        .unwrap_err();
    assert!(
        unavailable.to_string().contains("unavailable"),
        "{unavailable}"
    );
    let unavailable = outsider
        .call_tool(tool("get_internal_table", json!({"table_id":table})))
        .await
        .unwrap_err();
    assert!(
        unavailable.to_string().contains("unavailable"),
        "{unavailable}"
    );
    let uuid = table.parse().unwrap();
    let direct = wormation_app::internal_tables::get(
        &pool,
        owner.tenant_id,
        uuid,
        created["id"].as_str().unwrap().parse().unwrap(),
    )
    .await
    .unwrap();
    assert_eq!(
        json!(direct),
        created,
        "MCP and the shared service return the same row"
    );
    reader.cancel().await.unwrap();
    manager.cancel().await.unwrap();
    outsider.cancel().await.unwrap();
    server.abort();
}
