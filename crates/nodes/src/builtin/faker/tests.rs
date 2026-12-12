use std::net::{Ipv4Addr, Ipv6Addr};

use wormation_expr::{LinkedItems, LinkedOutputs};

use super::*;
use crate::builtin::test_support::{ctx, port};
use crate::{BuiltinOptions, ItemParents, Items, LineageContext, PortParents, Registry};

async fn run(config: &Value, input: Items) -> Items {
    port(Faker.execute(ctx(config, input)).await.unwrap(), MAIN)
}

#[tokio::test]
async fn generates_records_once_and_keeps_empty_branches_empty() {
    let node = Registry::with_builtins(&BuiltinOptions::default())
        .get("core.faker")
        .unwrap();
    let result = node
        .execute(ctx(&Value::Null, vec![json!({"source": 1})]))
        .await
        .unwrap();
    let records = port(result, MAIN);
    assert_eq!(records.len(), 1);
    assert!(records[0]["name"].is_string());
    assert!(
        records[0]["email"]
            .as_str()
            .unwrap()
            .ends_with("@example.com")
    );
    assert!(!records[0].as_object().unwrap().contains_key("source"));

    let config = json!({"count": 3, "seed": "catalog"});
    let input = vec![json!({"source": 1}), json!({"source": 2})];
    let mut parents = PortParents::new();
    let outputs = LinkedOutputs::new();
    let mut context = ctx(&config, input.clone());
    context.lineage = Some(LineageContext {
        linked: LinkedItems {
            lineage: &[],
            outputs: &outputs,
        },
        parents: &mut parents,
    });
    let records = port(node.execute(context).await.unwrap(), MAIN);
    assert_eq!(records.len(), 3);
    assert!(parents.is_empty());
    assert_eq!(records, run(&config, input).await);
    assert!(run(&config, Vec::new()).await.is_empty());
}

#[tokio::test]
async fn enriches_items_in_order_and_records_lineage() {
    let config = json!({
        "mode": "enrich",
        "count": 0,
        "fields": [
            {"name": "customer.name", "generator": "choice", "options": ["Test"]},
            {"name": "quantity", "generator": "integer", "min": 3, "max": 3}
        ]
    });
    let mut parents = PortParents::new();
    let outputs = LinkedOutputs::new();
    let mut context = ctx(
        &config,
        vec![
            json!({"customer": "old", "row": 1, "quantity": 0}),
            json!({"customer": {"name": "old", "id": 9}, "row": 2}),
        ],
    );
    context.lineage = Some(LineageContext {
        linked: LinkedItems {
            lineage: &[],
            outputs: &outputs,
        },
        parents: &mut parents,
    });
    assert_eq!(
        port(Faker.execute(context).await.unwrap(), MAIN),
        vec![
            json!({"customer": {"name": "Test"}, "row": 1, "quantity": 3}),
            json!({"customer": {"name": "Test", "id": 9}, "row": 2, "quantity": 3}),
        ]
    );
    assert_eq!(
        parents[MAIN],
        vec![ItemParents::One((0, 0)), ItemParents::One((0, 1))]
    );
    assert!(run(&config, Vec::new()).await.is_empty());
}

#[tokio::test]
async fn derives_seeds_for_reclaims_and_keeps_explicit_seeds_portable_between_runs() {
    let output_for = |config: &'static Value, run_id, node_id| async move {
        let mut context = ctx(config, vec![json!({})]);
        context.run.run_id = run_id;
        context.node_id = node_id;
        Faker.execute(context).await.unwrap()
    };
    let first = output_for(&Value::Null, "a", "bc").await;
    assert_eq!(first, output_for(&Value::Null, "a", "bc").await);
    assert_ne!(first, output_for(&Value::Null, "ab", "c").await);
    assert_ne!(first, output_for(&Value::Null, "a", "other").await);

    let seeded = json!({"seed": "inventory"});
    let mut first = ctx(&seeded, vec![json!({})]);
    first.run.run_id = "first";
    let mut second = ctx(&seeded, vec![json!({})]);
    second.run.run_id = "second";
    second.node_id = "other-node";
    assert_eq!(
        Faker.execute(first).await.unwrap(),
        Faker.execute(second).await.unwrap()
    );
}

#[tokio::test]
async fn catalog_generators_emit_their_advertised_json_types_and_repeat() {
    let fields = Faker.descriptor().config_schema["fields"]
        .as_array()
        .unwrap()
        .clone();
    let catalog = fields
        .iter()
        .find(|field| field["name"] == "fields")
        .unwrap()["generators"]
        .as_array()
        .unwrap();
    assert_eq!(catalog.len(), 34);
    let mut seen = std::collections::BTreeSet::new();
    for group in catalog.chunks(MAX_FIELDS) {
        let fields: Vec<_> = group
            .iter()
            .map(|spec| {
                let id = spec["value"].as_str().unwrap();
                assert!(seen.insert(id));
                let mut field = json!({ "name": id, "generator": id });
                if id == "choice" {
                    field["options"] = json!([null]);
                }
                field
            })
            .collect();
        let config = json!({ "fields": fields, "seed": "mixed", "count": 128 });
        let items = run(&config, vec![json!({})]).await;
        assert_eq!(items, run(&config, vec![json!({})]).await);
        for item in &items {
            let row = item.as_object().unwrap();
            assert_eq!(row.len(), group.len());
            for (id, value) in row {
                match id.as_str() {
                    "latitude" => assert!((-90.0..=90.0).contains(&value.as_f64().unwrap())),
                    "longitude" => assert!((-180.0..=180.0).contains(&value.as_f64().unwrap())),
                    "money" => assert_eq!(value["currency"], "USD"),
                    "integer" => assert!((0..=100).contains(&value.as_i64().unwrap())),
                    "decimal" => assert!((0.0..=100.0).contains(&value.as_f64().unwrap())),
                    "choice" => assert_eq!(*value, Value::Null),
                    "boolean" => assert!(value.is_boolean()),
                    "postalCode" => {
                        let code = value.as_str().unwrap();
                        assert_eq!(code.len(), 5);
                        assert!(code.bytes().all(|byte| byte.is_ascii_digit()));
                    }
                    _ => assert!(
                        value.as_str().is_some_and(|text| !text.is_empty()),
                        "{id}: {value}"
                    ),
                }
            }
            if let Some(email) = row.get("email") {
                assert!(email.as_str().unwrap().ends_with("@example.com"));
                let phone = row["phoneNumber"].as_str().unwrap().parse::<u64>().unwrap();
                assert!((12025550100..=12025550199).contains(&phone));
                let domain = row["domain"].as_str().unwrap();
                let url = url::Url::parse(row["url"].as_str().unwrap()).unwrap();
                assert!(["example.com", "example.net", "example.org"].contains(&domain));
                assert_eq!(url.scheme(), "https");
                assert!(
                    ["example.com", "example.net", "example.org"]
                        .contains(&url.host_str().unwrap())
                );
                let ip: Ipv4Addr = row["ipv4"].as_str().unwrap().parse().unwrap();
                assert!(ip.is_documentation());
                assert!((1..=254).contains(&ip.octets()[3]));
                let ip: Ipv6Addr = row["ipv6"].as_str().unwrap().parse().unwrap();
                assert_eq!(&ip.segments()[..2], &[0x2001, 0xdb8]);
                let uuid = uuid::Uuid::parse_str(row["uuid"].as_str().unwrap()).unwrap();
                assert_eq!(uuid.get_version_num(), 4);
            }
        }
        if items[0].get("postalCode").is_some() {
            assert!(
                items
                    .iter()
                    .any(|row| row["postalCode"].as_str().unwrap().starts_with('0'))
            );
        }
    }
}

#[tokio::test]
async fn accepts_singleton_ranges_and_preserves_choice_types() {
    let config = json!({"fields": [
        {"name": "int", "generator": "integer", "min": i32::MIN, "max": i32::MIN},
        {"name": "decimal", "generator": "decimal", "min": "-0.0120", "max": "-0.012", "scale": 3},
        {"name": "price", "generator": "money", "minMinor": 1299, "maxMinor": 1299, "currency": "EUR"},
        {"name": "date", "generator": "date", "from": "2024-02-29", "to": "2024-02-29"},
        {"name": "timestamp", "generator": "dateTime", "from": "2024-02-29T23:59:59Z", "to": "2024-02-29T23:59:59Z"},
        {"name": "word", "generator": "choice", "options": ["001"]},
        {"name": "number", "generator": "choice", "options": [1.25]},
        {"name": "bool", "generator": "choice", "options": [true]},
        {"name": "null", "generator": "choice", "options": [null]},
        {"name": "sentence", "generator": "sentence", "words": 4}
    ]});
    let mut result = run(&config, vec![json!({})]).await.pop().unwrap();
    let sentence = result.as_object_mut().unwrap().remove("sentence").unwrap();
    assert_eq!(sentence.as_str().unwrap().split_whitespace().count(), 4);
    assert_eq!(
        result,
        json!({
            "int": i32::MIN, "decimal": -0.012, "price": {"amountMinor":1299, "currency":"EUR"},
            "date": "2024-02-29", "timestamp":"2024-02-29T23:59:59Z",
            "word": "001", "number": 1.25, "bool": true, "null": null
        })
    );
}

#[test]
fn rejects_invalid_configs_before_execution() {
    for config in [
        json!({"count": 10_001}),
        json!({"count": 1.5}),
        json!({"mode": "unknown"}),
        json!({"seed": "é".repeat(65)}),
        json!({"fields": []}),
        json!({"fields": vec![json!({"name": "x", "generator": "uuid"}); MAX_FIELDS + 1]}),
        json!({"fields": [{"name": "x", "generator": "uuid"}, {"name": "x", "generator": "email"}]}),
        json!({"fields": [{"name": "x.y", "generator": "uuid"}, {"name": "x", "generator": "email"}]}),
    ] {
        assert!(Faker.check_config(&config).is_err(), "{config}");
    }
    for field in [
        json!({"name": "x. .y", "generator": "uuid"}),
        json!({"name": "x.x.x.x.x.x.x.x.x", "generator": "uuid"}),
        json!({"name": "é".repeat(65), "generator": "uuid"}),
        json!({"name": "x", "generator": "missing"}),
        json!({"name": "x", "generator": "uuid", "min": 1}),
        json!({"name": "x", "generator": "integer", "min": 3, "max": 2}),
        json!({"name": "x", "generator": "decimal", "min": "0.001", "scale": 2}),
        json!({"name": "x", "generator": "decimal", "max": "2147483648", "scale": 0}),
        json!({"name": "x", "generator": "decimal", "max": "1e2"}),
        json!({"name": "x", "generator": "money", "currency": "usd"}),
        json!({"name": "x", "generator": "choice", "options": []}),
        json!({"name": "x", "generator": "choice", "options": [{"key": 1}]}),
        json!({"name": "x", "generator": "choice", "options": [vec![1]]}),
        json!({"name": "x", "generator": "choice", "options": ["x".repeat(257)]}),
        json!({"name": "x", "generator": "date", "from": "2025-02-29"}),
        json!({"name": "x", "generator": "dateTime", "from": "2024-01-01T00:00:00+00:00"}),
        json!({"name": "x", "generator": "dateTime", "from": "2016-12-31T23:59:60Z"}),
        json!({"name": "x", "generator": "sentence", "words": 41}),
    ] {
        let config = json!({"fields": [field]});
        assert!(Faker.check_config(&config).is_err(), "{config}");
    }
}

#[tokio::test]
async fn rejects_large_batches_and_counts_enriched_fields_in_the_byte_budget() {
    let config = json!({"mode": "enrich"});
    let error = Faker
        .execute(ctx(&config, vec![json!({}); MAX_ITEMS + 1]))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("at most 10000 items"));

    // The string's JSON escapes push the combined output over the byte limit.
    let input = vec![json!({"retained": "\u{0}".repeat(MAX_OUTPUT_BYTES / 6)})];
    let error = Faker.execute(ctx(&config, input)).await.unwrap_err();
    assert!(error.to_string().contains("output exceeds 16 MiB"));
}
