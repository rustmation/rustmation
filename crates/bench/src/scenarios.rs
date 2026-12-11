use clap::ValueEnum;
use rustmation_api_proto::{Flow, FlowEdge, FlowNode};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum Scenario {
    #[default]
    LatencySmall,
    Throughput,
    FanoutItems,
    ForkJoin,
    AsymmetricFork,
    WideFork,
    WideJoin,
    BigData,
    BigDataShort,
    WaitHeavy,
    EditorPage,
    NativeSet,
    WasmCode,
    CompareDatasets,
    CompareCode,
}

impl Scenario {
    pub fn id(self) -> &'static str {
        match self {
            Self::LatencySmall => "latency-small",
            Self::Throughput => "throughput",
            Self::FanoutItems => "fanout-items",
            Self::ForkJoin => "fork-join",
            Self::AsymmetricFork => "asymmetric-fork",
            Self::WideFork => "wide-fork",
            Self::WideJoin => "wide-join",
            Self::BigData => "big-data",
            Self::BigDataShort => "big-data-short",
            Self::WaitHeavy => "wait-heavy",
            Self::EditorPage => "editor-page",
            Self::NativeSet => "native-set",
            Self::WasmCode => "wasm-code",
            Self::CompareDatasets => "compare-datasets",
            Self::CompareCode => "compare-code",
        }
    }

    pub fn runs(self) -> usize {
        match self {
            Self::LatencySmall | Self::WaitHeavy => 1_000,
            Self::Throughput => 0,
            Self::FanoutItems => 20,
            Self::ForkJoin | Self::AsymmetricFork => 100,
            Self::WideFork => 20,
            Self::WideJoin | Self::BigData | Self::BigDataShort => 3,
            Self::EditorPage => 100,
            Self::NativeSet | Self::WasmCode => 200,
            Self::CompareDatasets | Self::CompareCode => 24,
        }
    }

    pub fn samples_rss(self) -> bool {
        self.fork()
            || matches!(
                self,
                Self::FanoutItems
                    | Self::WideFork
                    | Self::WideJoin
                    | Self::BigData
                    | Self::BigDataShort
                    | Self::CompareDatasets
                    | Self::CompareCode
            )
    }

    pub fn fork(self) -> bool {
        matches!(self, Self::ForkJoin | Self::AsymmetricFork)
    }

    pub fn webhook(self) -> bool {
        matches!(self, Self::LatencySmall | Self::Throughput)
    }

    pub fn compares_datasets(self) -> bool {
        matches!(self, Self::CompareDatasets | Self::CompareCode)
    }

    pub fn input(self) -> Value {
        let count = match self {
            Self::FanoutItems => 10_000,
            Self::WideJoin => 75_000,
            Self::BigData | Self::BigDataShort | Self::EditorPage => 100_000,
            _ => return json!({}),
        };
        Value::Array(
            (0..count)
                .map(|id| json!({"id": id, "group": id % 3}))
                .collect(),
        )
    }

    pub fn flow(self, id: String, mock_url: &str) -> Flow {
        let mut flow = Flow {
            id,
            name: format!("Benchmark: {}", self.id()),
            enabled: true,
            nodes: vec![node("start", "trigger.start", json!({}))],
            ..Default::default()
        };
        match self {
            Self::LatencySmall | Self::Throughput => {
                flow.nodes.extend([
                    node("set", "core.set", assignment()),
                    node(
                        "if",
                        "core.if",
                        json!({"conditions": condition("{{ $json.bench }}", "equals", "yes")}),
                    ),
                    node(
                        "http",
                        "core.http",
                        json!({"url": mock_url, "method": "GET"}),
                    ),
                ]);
                flow.edges.extend([
                    edge("start", "main", "set", "main"),
                    edge("set", "main", "if", "main"),
                    edge("if", "true", "http", "main"),
                ]);
            }
            Self::FanoutItems => {
                let rules: Vec<_> = (0..3).map(|i| json!({"conditions": condition("{{ $json.group }}", "equals", &i.to_string())})).collect();
                flow.nodes.extend([
                    node("set", "core.set", assignment()),
                    node(
                        "filter",
                        "core.filter",
                        json!({"conditions": condition("{{ $json.id }}", "gte", "10")}),
                    ),
                    node("switch", "core.switch", json!({"rules": rules})),
                    node("merge-a", "core.merge", json!({})),
                    node("merge-b", "core.merge", json!({})),
                ]);
                flow.edges.extend([
                    edge("start", "main", "set", "main"),
                    edge("set", "main", "filter", "main"),
                    edge("filter", "main", "switch", "main"),
                    edge("switch", "0", "merge-a", "input1"),
                    edge("switch", "1", "merge-a", "input2"),
                    edge("merge-a", "main", "merge-b", "input1"),
                    edge("switch", "2", "merge-b", "input2"),
                ]);
            }
            Self::ForkJoin | Self::AsymmetricFork => {
                let (left, right) = if self == Self::AsymmetricFork {
                    ("fast", "slow")
                } else {
                    ("equal", "equal")
                };
                let request = |id, path| {
                    node(
                        id,
                        "core.http",
                        json!({
                            "url": format!("{}/{path}", mock_url.trim_end_matches('/')),
                            "method": "GET",
                        }),
                    )
                };
                flow.nodes.extend([
                    request("left", left),
                    request("right", right),
                    node("format", "core.set", assignment()),
                    node("merge", "core.merge", json!({})),
                ]);
                flow.edges.extend([
                    edge("start", "main", "left", "main"),
                    edge("start", "main", "right", "main"),
                    edge("left", "main", "format", "main"),
                    edge("format", "main", "merge", "input1"),
                    edge("right", "main", "merge", "input2"),
                ]);
            }
            Self::WideFork => {
                for i in 0..12 {
                    let id = format!("request-{i}");
                    flow.nodes.push(node(
                        &id,
                        "core.http",
                        json!({
                            "url": format!("{}/equal", mock_url.trim_end_matches('/')),
                        }),
                    ));
                    flow.edges.push(edge("start", "main", &id, "main"));
                }
                flow.nodes.push(node("last", "core.noop", json!({})));
                for i in 0..12 {
                    flow.edges
                        .push(edge(&format!("request-{i}"), "main", "last", "main"));
                }
            }
            Self::WideJoin => {
                for (id, port) in [("left", "input1"), ("right", "input2")] {
                    flow.nodes.push(node(id, "core.noop", json!({})));
                    flow.edges.push(edge("start", "main", id, "main"));
                    flow.edges.push(edge(id, "main", "merge", port));
                }
                flow.nodes
                    .push(node("merge", "core.merge", json!({ "mode": "append" })));
            }
            Self::BigData | Self::BigDataShort => {
                let nodes = if self == Self::BigData { 10 } else { 2 };
                for i in 1..nodes {
                    let id = format!("pass-{i}");
                    let previous = flow.nodes.last().expect("start node").id.clone();
                    flow.nodes.push(node(&id, "core.noop", json!({})));
                    flow.edges.push(edge(&previous, "main", &id, "main"));
                }
            }
            Self::WaitHeavy => {
                flow.nodes.push(node(
                    "wait",
                    "core.wait",
                    json!({"amount": 10, "unit": "seconds"}),
                ));
                flow.edges.push(edge("start", "main", "wait", "main"));
            }
            Self::EditorPage => {}
            Self::NativeSet | Self::WasmCode => {
                let transform = if self == Self::NativeSet {
                    node("transform", "core.set", assignment())
                } else {
                    node(
                        "transform",
                        "core.code",
                        json!({
                            "mode": "all",
                            "source": "return items.map(item => ({ ...item, bench: 'yes' }));"
                        }),
                    )
                };
                flow.nodes.push(transform);
                flow.edges.push(edge("start", "main", "transform", "main"));
            }
            Self::CompareDatasets => {
                for (id, port) in [("left", "input1"), ("right", "input2")] {
                    flow.nodes.push(node(
                        id,
                        "core.splitOut",
                        json!({"field": id, "outputField": "row"}),
                    ));
                    flow.edges.push(edge("start", "main", id, "main"));
                    flow.edges.push(edge(id, "main", "compare", port));
                }
                flow.nodes.push(node(
                    "compare",
                    "core.compareDatasets",
                    json!({"keys": [{"name": "row.id", "value": "row.id"}]}),
                ));
            }
            Self::CompareCode => {
                flow.nodes.push(node(
                    "compare",
                    "core.code",
                    json!({ "mode": "all", "source": include_str!("compare-datasets.js") }),
                ));
                flow.edges.push(edge("start", "main", "compare", "main"));
            }
        }
        flow
    }
}

fn assignment() -> Value {
    json!({"assignments": [{"name": "bench", "value": "yes", "type": "string"}]})
}

fn condition(left: &str, operator: &str, right: &str) -> Value {
    json!({"conditions": [{"left": left, "operator": operator, "right": right}]})
}

fn node(id: &str, kind: &str, config: Value) -> FlowNode {
    FlowNode {
        id: id.into(),
        r#type: kind.into(),
        config_json: config.to_string(),
        ..Default::default()
    }
}

fn edge(from: &str, from_port: &str, to: &str, to_port: &str) -> FlowEdge {
    FlowEdge {
        from: from.into(),
        to: to.into(),
        from_port: from_port.into(),
        to_port: to_port.into(),
    }
}
