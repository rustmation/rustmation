use std::{collections::BTreeMap, sync::LazyLock};

use regex::Regex;
use rustmation_engine::Node;
use serde_json::{Value, json};

use crate::Source;

pub fn node(source: &Source, issues: &mut Vec<String>) -> Option<(&'static str, Value)> {
    let p = &source.parameters;
    let major = source.type_version.floor() as u32;
    let standard = source.kind.strip_prefix("n8n-nodes-base.");
    let node = match (standard.unwrap_or(&source.kind), major) {
        ("manualTrigger", 1) => ("trigger.start", json!({})),
        ("executeWorkflowTrigger", 1) => ("trigger.subflow", json!({})),
        ("webhook", 1..=2) => {
            let mode = match p["responseMode"].as_str().unwrap_or("onReceived") {
                "lastNode" => "whenFinished",
                "responseNode" => "respond",
                _ => "immediately",
            };
            let path = p["path"]
                .as_str()
                .filter(|path| rustmation_triggers::valid_path(path))
                .unwrap_or("imported-webhook");
            (
                "trigger.webhook",
                json!({"path":path,"methods":p["httpMethod"].as_str().unwrap_or("GET"),"responseMode":mode,
                "auth": if source.credentials.is_empty() { "none" } else { "credential" }}),
            )
        }
        ("scheduleTrigger", 1) => {
            let interval = p["rule"]["interval"].as_array()?;
            if interval.len() != 1 {
                issues.push("Set up multiple schedule intervals as separate triggers.".into());
                return None;
            }
            let expression = cron(&interval[0])?;
            issues.push(
                "Check the original workflow timezone; the imported schedule defaults to UTC."
                    .into(),
            );
            (
                "trigger.cron",
                json!({"expression":expression,"timezone":"UTC"}),
            )
        }
        ("httpRequest", 3..=4) => {
            if p["options"]
                .as_object()
                .is_some_and(|options| !options.is_empty())
            {
                issues.push(
                    "Review HTTP options such as redirects, pagination and response handling."
                        .into(),
                );
            }
            let credential = p["authentication"]
                .as_str()
                .is_some_and(|auth| auth != "none")
                || !source.credentials.is_empty();
            let body_kind = match (
                p["sendBody"].as_bool(),
                p["contentType"].as_str(),
                p["specifyBody"].as_str(),
            ) {
                (Some(true), None | Some("json"), Some("json")) => "json",
                (Some(true), Some("raw"), _) => "raw",
                (Some(true), Some("form-urlencoded"), _) => "form",
                (Some(true), _, _) => {
                    issues.push("Configure the HTTP body format and its fields manually.".into());
                    "none"
                }
                _ => "none",
            };
            let mut headers = pairs(&p["headerParameters"]["parameters"]);
            headers.retain(|pair| {
                let key = pair["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                if matches!(
                    key.as_str(),
                    "authorization" | "cookie" | "proxy-authorization" | "x-api-key"
                ) {
                    issues.push(
                        "An inline authentication header was omitted; use a credential.".into(),
                    );
                    false
                } else {
                    true
                }
            });
            (
                "core.http",
                json!({
                    "method": p["method"].as_str().unwrap_or("GET"), "url": p["url"].as_str().unwrap_or(""),
                    "authMode": if credential { "credential" } else { "none" },
                    "headers":headers, "query": pairs(&p["queryParameters"]["parameters"]),
                    "bodyType": body_kind, "body": if body_kind == "json" {text(&p["jsonBody"])} else {text(&p["body"])},
                    "bodyFields":pairs(&p["bodyParameters"]["parameters"]), "contentType":p["rawContentType"].as_str().unwrap_or(""),
                }),
            )
        }
        ("if" | "filter", 2) => {
            let kind = if standard == Some("if") {
                "core.if"
            } else {
                "core.filter"
            };
            (
                kind,
                json!({"conditions":conditions(&p["conditions"], issues)?}),
            )
        }
        ("switch", 3) if p["mode"].as_str().unwrap_or("rules") == "rules" => {
            let rules = p["rules"]["values"]
                .as_array()?
                .iter()
                .map(|rule| Some(json!({"conditions":conditions(&rule["conditions"], issues)?})))
                .collect::<Option<Vec<_>>>()?;
            let fallback = p["options"]["fallbackOutput"] == "extra";
            if !fallback
                && !p["options"]["fallbackOutput"].is_null()
                && p["options"]["fallbackOutput"] != "none"
            {
                issues.push("Reconnect unmatched items to the intended output.".into());
            }
            (
                "core.switch",
                json!({"rules":rules,"fallback":fallback,"mode": if p["options"]["allMatchingOutputs"] == true { "all" } else { "first" }}),
            )
        }
        ("merge", 2..=3) if p["numberInputs"].as_u64().unwrap_or(2) == 2 => {
            let mode = match (
                p["mode"].as_str().unwrap_or("append"),
                p["combineBy"].as_str(),
            ) {
                ("append", _) => "append",
                ("combine", Some("combineByPosition")) => "combineByPosition",
                _ => {
                    issues.push("Only append and combine by position are converted; review the original merge.".into());
                    return None;
                }
            };
            ("core.merge", json!({"mode":mode}))
        }
        ("set", 3) if p["mode"].as_str().unwrap_or("manual") == "manual" => {
            let assignments = p["assignments"]["assignments"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|row| {
                    let ty = match row["type"].as_str() {
                        Some("string") => "string",
                        Some("number") => "number",
                        Some("boolean") => "boolean",
                        Some("object" | "array") => "json",
                        _ => "auto",
                    };
                    json!({"name":row["name"],"value":text(&row["value"]),"type":ty})
                })
                .collect::<Vec<_>>();
            (
                "core.set",
                json!({"assignments":assignments,"keepOnlySet":p["includeOtherFields"] != true}),
            )
        }
        ("wait", 1) if p["resume"].as_str().unwrap_or("timeInterval") == "timeInterval" => (
            "core.wait",
            json!({"amount":p["amount"].as_u64().unwrap_or(1),"unit":p["unit"].as_str().unwrap_or("hours")}),
        ),
        ("executeCommand", 1) => {
            issues.push("Shell Execute is disabled unless enabled by the operator. Review this command before using it.".into());
            (
                "core.shell",
                json!({"command":p["command"],"mode":if p["executeOnce"] == false { "perItem" } else { "once" }}),
            )
        }
        ("respondToWebhook", 1) => {
            issues.push("Review response status, headers and item selection.".into());
            (
                "core.respond",
                json!({"status":p["options"]["responseCode"].as_u64().unwrap_or(200),"body":text(&p["responseBody"])}),
            )
        }
        ("code", 1..=2) if matches!(p["language"].as_str(), None | Some("javaScript")) => {
            issues.push(
                "Adapt n8n item wrappers, global helpers and asynchronous APIs to Rustmation Code."
                    .into(),
            );
            (
                "core.code",
                json!({"source":p["jsCode"].as_str().unwrap_or(""),"mode":if p["mode"] == "runOnceForEachItem" { "each" } else { "all" }}),
            )
        }
        ("splitOut", 1) => (
            "core.splitOut",
            json!({"field":p["fieldToSplitOut"],"outputField":p["options"]["destinationFieldName"].as_str().unwrap_or(""),
                "keepOtherFields":p["include"] == "allOtherFields"}),
        ),
        ("aggregate", 1) if p["aggregate"] == "aggregateAllItemData" => (
            "core.aggregate",
            json!({"outputField":p["destinationFieldName"].as_str().unwrap_or("data")}),
        ),
        ("sort", 1)
            if p["sortFieldsUi"]["sortField"]
                .as_array()
                .is_some_and(|fields| fields.len() == 1) =>
        {
            (
                "core.sort",
                json!({"field":p["sortFieldsUi"]["sortField"][0]["fieldName"],"descending":p["sortFieldsUi"]["sortField"][0]["order"] == "descending"}),
            )
        }
        ("limit", 1) => (
            "core.limit",
            json!({"count":p["maxItems"].as_u64().unwrap_or(1),"keepLast":p["keep"] == "lastItems"}),
        ),
        ("removeDuplicates", 1..=2)
            if p["operation"]
                .as_str()
                .is_none_or(|value| value == "removeDuplicateInputItems") =>
        {
            (
                "core.deduplicate",
                json!({"field":p["fieldsToCompare"].as_str().unwrap_or("")}),
            )
        }
        ("executeWorkflow", 1) => {
            issues.push(
                "Select the destination Rustmation flow; n8n workflow IDs do not carry over."
                    .into(),
            );
            ("core.executeFlow", json!({}))
        }
        ("stickyNote", 1) => ("core.note", json!({"text":p["content"]})),
        ("noOp", 1) => ("core.noop", json!({})),
        ("@n8n/n8n-nodes-langchain.agent", 1..=3) => {
            issues.push("Select a model credential and recreate attached tools or memory.".into());
            (
                "ai.agent",
                json!({"prompt":p["text"].as_str().unwrap_or("")}),
            )
        }
        (
            "@n8n/n8n-nodes-langchain.lmChatOpenAi" | "@n8n/n8n-nodes-langchain.lmChatAnthropic",
            1,
        ) => {
            issues.push("Map the model credential on the destination AI node; n8n model connections are reported separately.".into());
            (
                "ai.chat",
                json!({"model":p["model"]["value"].as_str().or(p["model"].as_str()).unwrap_or("")}),
            )
        }
        (name, version) if standard.is_some() && (1..=2).contains(&version) => {
            integration(name, p, issues)?
        }
        _ => return None,
    };
    Some(node)
}

fn integration(name: &str, p: &Value, issues: &mut Vec<String>) -> Option<(&'static str, Value)> {
    let operation = p["operation"].as_str().unwrap_or("");
    let (kind, config) = match (name, operation) {
        ("slack", "post") => (
            "integration.slack",
            json!({"operation":"send","body":json!({"channel":text(&p["channelId"]["value"]),"text":text(&p["text"])}).to_string()}),
        ),
        ("telegram", "sendMessage") => (
            "integration.telegram",
            json!({"operation":"send","body":json!({"chat_id":p["chatId"],"text":p["text"]}).to_string()}),
        ),
        ("discord", "send") => (
            "integration.discord",
            json!({"operation":"send","channel":text(&p["channelId"]["value"]),"body":json!({"content":p["content"]}).to_string()}),
        ),
        ("redis", "get" | "set" | "delete") => (
            "integration.redis",
            json!({"operation":operation,"key":p["key"],"value":p["value"],"expires":p["ttl"]}),
        ),
        ("postgres", "executeQuery") => (
            "integration.postgres",
            json!({"operation":"query","sql":p["query"]}),
        ),
        ("mySql", "executeQuery") => (
            "integration.mysql",
            json!({"operation":"query","sql":p["query"]}),
        ),
        ("emailSend", "send" | "") => (
            "integration.smtp",
            json!({"from":p["fromEmail"],"to":p["toEmail"],"subject":p["subject"],"text":p["text"]}),
        ),
        ("github", "getAll" | "create") if p["resource"] == "issue" => (
            "integration.github",
            json!({
                "operation":if operation=="create"{"createIssue"}else{"issues"},
                "owner":p["owner"].as_str().or(p["owner"]["value"].as_str()).unwrap_or(""),
                "repository":p["repository"].as_str().or(p["repository"]["value"].as_str()).unwrap_or(""),
                "body":json!({"title":p["title"],"body":p["body"]}).to_string(),
            }),
        ),
        _ => return None,
    };
    issues.push("Review service parameters and map the integration credential.".into());
    Some((kind, config))
}

fn cron(schedule: &Value) -> Option<String> {
    let hour = schedule["triggerAtHour"].as_u64().unwrap_or(0);
    let minute = schedule["triggerAtMinute"].as_u64().unwrap_or(0);
    match schedule["field"].as_str().unwrap_or("days") {
        "cronExpression" => Some(schedule["expression"].as_str()?.into()),
        "minutes" => Some(format!(
            "*/{} * * * *",
            schedule["minutesInterval"].as_u64().unwrap_or(1)
        )),
        "hours" => Some(format!(
            "{minute} */{} * * *",
            schedule["hoursInterval"].as_u64().unwrap_or(1)
        )),
        "days" if schedule["daysInterval"].as_u64().unwrap_or(1) == 1 => {
            Some(format!("{minute} {hour} * * *"))
        }
        _ => None,
    }
}

fn pairs(rows: &Value) -> Vec<Value> {
    rows.as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| Some(json!({"name":row["name"].as_str()?,"value":text(&row["value"])})))
        .collect()
}

fn text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(value) => value.clone(),
        value => value.to_string(),
    }
}

fn conditions(value: &Value, issues: &mut Vec<String>) -> Option<Value> {
    let rules = value["conditions"].as_array()?;
    let mut translated = Vec::new();
    for rule in rules {
        let op = match rule["operator"]["operation"].as_str()? {
            "equals" => "equals",
            "notEquals" => "notEquals",
            "contains" => "contains",
            "notContains" => "notContains",
            "startsWith" => "startsWith",
            "endsWith" => "endsWith",
            "regex" => "regex",
            "empty" => "isEmpty",
            "notEmpty" => "isNotEmpty",
            "gt" => "gt",
            "gte" => "gte",
            "lt" => "lt",
            "lte" => "lte",
            "true" => "isTrue",
            "false" => "isFalse",
            "exists" => "exists",
            "notExists" => "notExists",
            op => {
                issues.push(format!("Unsupported condition operator `{op}`."));
                return None;
            }
        };
        translated.push(json!({"operator":op,"left":text(&rule["leftValue"]),"right":text(&rule["rightValue"])}));
    }
    if value["options"]["caseSensitive"] == false {
        issues.push("Review case-insensitive comparison settings.".into());
    }
    Some(
        json!({"combinator":if value["combinator"] == "or" { "or" } else { "and" }, "conditions":translated}),
    )
}

pub fn output(node: &Node, index: usize) -> Option<String> {
    match node.kind.as_str() {
        "core.if" => ["true", "false"].get(index).map(|name| (*name).into()),
        "core.switch" => {
            let rules = node.config["rules"].as_array()?.len();
            if index < rules {
                Some(index.to_string())
            } else if index == rules && node.config["fallback"] == true {
                Some("fallback".into())
            } else {
                None
            }
        }
        "core.note" => None,
        "core.noop" => Some("main".into()),
        _ => (index == 0).then(|| "main".into()),
    }
}

pub fn credential_field(kind: &str, source: &str) -> Option<&'static str> {
    (matches!(kind, "trigger.webhook" | "core.http")
        || kind.starts_with("integration.")
        || (matches!(kind, "ai.chat" | "ai.agent")
            && matches!(source, "openAiApi" | "anthropicApi")))
    .then_some("credential")
}

pub fn expressions(value: &mut Value, nodes: &BTreeMap<&str, &str>, issues: &mut Vec<String>) {
    match value {
        Value::String(text) if text.contains("{{") => {
            if let Some(source) = text.strip_prefix('=') {
                *text = source.to_owned();
            }
            let mut unsupported = false;
            *text = rustmation_expr::map_templates(text, |inner| {
                let converted = convert_expression(inner, nodes);
                unsupported |= converted.is_none();
                converted.unwrap_or_else(|| inner.to_owned())
            })
            .unwrap_or_else(|_| {
                unsupported = true;
                text.clone()
            });
            if unsupported && !issues.iter().any(|issue| issue == EXPRESSION_WARNING) {
                issues.push(EXPRESSION_WARNING.into());
            }
        }
        Value::Array(values) => values
            .iter_mut()
            .for_each(|value| expressions(value, nodes, issues)),
        Value::Object(object) => object
            .values_mut()
            .for_each(|value| expressions(value, nodes, issues)),
        _ => {}
    }
}

const EXPRESSION_WARNING: &str = "One or more JavaScript expressions require manual translation.";

fn convert_expression(inner: &str, nodes: &BTreeMap<&str, &str>) -> Option<String> {
    // Whitelist primitive operations, simple paths and positioned references.
    // Do not guess equivalence for arbitrary JavaScript functions.
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r#"^\$\((?:'([^'\\]*)'|"([^"\\]*)")\)\.(item|first\(\))\.json\b|^"(?:[^"\\]|\\.)*"|^'(?:[^'\\]|\\.)*'|^\.([A-Za-z_][A-Za-z0-9_]*)\(\)|^\$[A-Za-z_][A-Za-z0-9_]*|^[A-Za-z_][A-Za-z0-9_]*|^[0-9]+(?:\.[0-9]+)?|^(?:\?\?|\?\.|===|!==|==|!=|>=|<=|&&|\|\||[\s.\[\]+*/%<>=!?:,()-])"#,
    ).expect("static expression grammar")
    });
    let mut rest = inner;
    let mut output = String::new();
    while !rest.is_empty() {
        let capture = TOKEN.captures(rest)?;
        let token = capture.get(0)?.as_str();
        if let Some(name) = capture.get(1).or_else(|| capture.get(2)) {
            let id = nodes.get(name.as_str())?;
            let selector = if capture.get(3)?.as_str() == "item" {
                "item"
            } else {
                "all()[0]"
            };
            output.push_str(&format!("$('{id}').{selector}"));
        } else if let Some(method) = capture.get(4) {
            output.push_str(match method.as_str() {
                "toUpperCase" => ".upper()",
                "toLowerCase" => ".lower()",
                "trim" => ".trim()",
                _ => return None,
            });
        } else {
            if token.starts_with('$') && !matches!(token, "$json" | "$itemIndex") {
                return None;
            }
            if token.as_bytes()[0].is_ascii_alphabetic()
                && !matches!(token, "true" | "false" | "null")
                && !output.trim_end().ends_with('.')
            {
                return None;
            }
            output.push_str(match token {
                "$itemIndex" => "$index",
                "===" => "==",
                "!==" => "!=",
                "==" | "!=" => return None,
                _ => token,
            });
        }
        rest = &rest[token.len()..];
    }
    rustmation_expr::check_syntax(&output).ok()?;
    Some(output)
}
