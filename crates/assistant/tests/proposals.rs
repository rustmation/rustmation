use rustmation_app::flows::{Patch, default_definition};
use rustmation_assistant::{Purpose, Request, fetch_documentation, prompt, proposal};
use rustmation_nodes::{BuiltinOptions, Registry};
use serde_json::json;

#[test]
fn preview_validates_atomic_edit_without_changing_original() {
    let registry = Registry::with_builtins(&BuiltinOptions::default());
    let base = default_definition();
    let edits: Vec<Patch> = serde_json::from_value(json!([
        {"op":"add_node","type":"core.set","id":"prepare","after":"start"},
        {"op":"set_config","node":"prepare","path":["assignments"],"value":[{"name":"id","value":"{{ $json.id }}"}]},
        {"op":"rename","name":"Prepare request"}
    ])).unwrap();
    let (name, preview) = proposal(&registry, "Original", &base, edits).unwrap();
    assert_eq!(name, "Prepare request");
    assert_eq!(preview.edges[0].to, "prepare");
    assert!(preview.node("prepare").is_some());
    assert!(base.node("prepare").is_none());
    let edits: Vec<Patch> = serde_json::from_value(json!([
        {"op":"rename","name":"Must not be applied"},
        {"op":"connect","from":"prepare","to":"start"}
    ]))
    .unwrap();
    assert!(proposal(&registry, &name, &preview, edits).is_err());
}

#[test]
fn editor_context_contains_draft_and_catalogue_within_the_limit() {
    let registry = Registry::with_builtins(&BuiltinOptions::default());
    let mut request = Request {
        purpose: Purpose::Edit,
        prompt: "Keep orders with valid IDs".into(),
        name: "Orders".into(),
        draft: default_definition(),
        run: None,
        documentation: None,
        history: vec![],
    };
    request.draft.nodes[0]
        .pin_data
        .insert("main".into(), vec![json!({"sample": "private-pin"})]);
    let context = prompt(&registry, &request).unwrap();
    assert!(!context.contains("private-pin"));
    let message: serde_json::Value = serde_json::from_str(&context).unwrap();
    assert!(message["run"].is_null());
    assert_eq!(message["draft"]["nodes"][0]["id"], "start");
    assert!(
        message["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|node| node["type"] == "core.filter")
    );
    request.prompt = "x".repeat(8193);
    assert!(prompt(&registry, &request).is_err());
}

#[tokio::test]
async fn documentation_fetch_rejects_nonpublic_addresses_before_connecting() {
    for location in [
        "http://127.0.0.1/docs",
        "http://[::1]:8080/docs",
        "file:///etc/hosts",
    ] {
        assert!(fetch_documentation(location).await.is_err());
    }
}
