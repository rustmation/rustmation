use rustmation_n8n_import::{Conversion, convert};
use serde_json::json;

const LATENCY: &str = include_str!("../../../bench/n8n/flows/latency-small.json");
const FANOUT: &str = include_str!("../../../bench/n8n/flows/fanout-items.json");

#[test]
fn benchmark_exports_convert_and_keep_port_order() {
    let latency = convert(LATENCY).unwrap();
    assert_eq!(
        latency
            .definition
            .nodes
            .iter()
            .map(|node| node.kind.as_str())
            .collect::<Vec<_>>(),
        ["trigger.webhook", "core.set", "core.if", "core.http"],
    );
    let branch = latency
        .definition
        .edges
        .iter()
        .find(|edge| edge.from == "n3")
        .unwrap();
    assert_eq!(branch.from_port, "true");
    assert_eq!(
        latency.definition.nodes[2].config["conditions"]["conditions"][0]["left"],
        "{{ $json.bench }}"
    );

    let fanout = convert(FANOUT).unwrap();
    assert_eq!(
        fanout
            .definition
            .edges
            .iter()
            .filter(|edge| edge.from == "n5")
            .map(|edge| (edge.from_port.as_str(), edge.to_port.as_str()))
            .collect::<Vec<_>>(),
        [("0", "input1"), ("1", "input2"), ("2", "input2")],
    );
    let total = latency.nodes.len() + fanout.nodes.len();
    let converted = latency
        .nodes
        .iter()
        .chain(&fanout.nodes)
        .filter(|row| row.status == Conversion::Converted)
        .count();
    assert_eq!((converted, total), (11, 11));
}

#[test]
fn rewrites_supported_expressions_and_reports_untranslated_input() {
    let workflow = json!({
        "name":"Conversion review",
        "nodes":[
            {"name":"Incoming","type":"n8n-nodes-base.manualTrigger"},
            {"name":"Set","type":"n8n-nodes-base.set","typeVersion":3.4,"parameters":{
                "assignments":{"assignments":[
                    {"name":"word","type":"string","value":"={{ $('Incoming').item.json.word.toUpperCase() }}"},
                    {"name":"index","type":"number","value":"={{ $itemIndex + 1 }}"},
                    {"name":"custom","type":"string","value":"={{ new Date().toISOString() }}"}
                ]}
            }},
            {"name":"Unsupported","type":"n8n-nodes-base.fictitious","parameters":{"password":"a-secret"}},
            {"name":"HTTP","type":"n8n-nodes-base.httpRequest","typeVersion":4.2,
             "parameters":{"url":"https://example.org","authentication":"genericCredentialType"},
             "credentials":{"httpHeaderAuth":{"name":"Old key","id":"untrusted-id"}}}
        ],
        "connections":{"Incoming":{"main":[[{"node":"Set","index":0}]]},"Set":{"main":[[{"node":"Unsupported"}]]}}
    });
    let mut import = convert(&workflow.to_string()).unwrap();
    let assignments = &import.definition.nodes[1].config["assignments"];
    assert_eq!(assignments[0]["value"], "{{ $('n1').item.word.upper() }}");
    assert_eq!(assignments[1]["value"], "{{ $index + 1 }}");
    assert_eq!(assignments[2]["value"], "{{ new Date().toISOString() }}");
    assert!(import.nodes[1].status == Conversion::Partial);
    assert!(import.nodes[2].status == Conversion::Unsupported);
    assert!(
        import
            .definition
            .nodes
            .iter()
            .any(|node| node.kind == "core.note")
    );
    let exported = serde_json::to_string(&import).unwrap();
    assert!(!exported.contains("a-secret") && !exported.contains("untrusted-id"));
    assert_eq!(import.credentials[0].name, "Old key");
    import.bind(&[("n4:credential".into(), "chosen-id".into())].into());
    assert_eq!(import.definition.nodes[3].config["credential"], "chosen-id");
}
