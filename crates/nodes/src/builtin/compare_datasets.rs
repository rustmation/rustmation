use std::collections::{HashMap, HashSet};

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Map, Value};

use super::{
    descriptor,
    merge::{INPUT1, INPUT2},
};
use crate::util::{KeyValue, config, get_path, schema};
use crate::{Node, NodeContext, NodeDescriptor, NodeError, NodeResult, PortItems};

pub struct CompareDatasets;

const LEFT_ONLY: &str = "leftOnly";
const EQUAL: &str = "equal";
const CHANGED: &str = "changed";
const RIGHT_ONLY: &str = "rightOnly";
const MAX_KEY_FIELDS: usize = 16;

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Config {
    keys: Vec<KeyValue>,
    ignored_fields: String,
}

impl Config {
    fn parse(value: &Value) -> Result<Self, NodeError> {
        let config: Self = config(value)?;
        let valid_path = |path: &str| path.trim().split('.').all(|part| !part.trim().is_empty());
        if !(1..=MAX_KEY_FIELDS).contains(&config.keys.len()) {
            return Err(NodeError::Config(format!(
                "select between 1 and {MAX_KEY_FIELDS} key pairs"
            )));
        }
        if config
            .keys
            .iter()
            .any(|pair| !valid_path(&pair.name) || !valid_path(&pair.value))
        {
            return Err(NodeError::Config(
                "each key pair needs a left and right field path".into(),
            ));
        }
        Ok(config)
    }
}

#[async_trait]
impl Node for CompareDatasets {
    fn descriptor(&self) -> NodeDescriptor {
        NodeDescriptor {
            inputs: vec![INPUT1.into(), INPUT2.into()],
            outputs: [LEFT_ONLY, EQUAL, CHANGED, RIGHT_ONLY]
                .map(str::to_owned)
                .into(),
            ..descriptor(
                "core.compareDatasets",
                "Compare Datasets",
                "Data",
                "Match rows from two inputs by key and route equal, changed, and unmatched rows.",
                "diff",
                schema::form(vec![
                    schema::field(
                        "keys",
                        "Key pairs (Name = Input 1, Value = Input 2)",
                        "keyValue",
                    ),
                    schema::field(
                        "ignoredFields",
                        "Ignore top-level fields (one per line)",
                        "text",
                    ),
                ]),
            )
        }
    }

    fn check_config(&self, value: &Value) -> Result<(), String> {
        Config::parse(value)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let config = Config::parse(ctx.config)?;
        let left = ctx.inputs.remove(INPUT1).unwrap_or_default();
        let right = ctx.inputs.remove(INPUT2).unwrap_or_default();
        let matches = match_positions(&left, &right, &config.keys)?;
        let ignored: HashSet<_> = config
            .ignored_fields
            .lines()
            .map(str::trim)
            .filter(|field| !field.is_empty())
            .collect();

        let mut right: Vec<_> = right.into_iter().map(Some).collect();
        let mut left_only = Vec::new();
        let mut equal = Vec::new();
        let mut changed = Vec::new();
        let mut sources = ctx.output_sources();
        for (index, (row, matched)) in left.into_iter().zip(matches).enumerate() {
            let Some(position) = matched else {
                sources.record(LEFT_ONLY, (0, index), None);
                left_only.push(row);
                continue;
            };
            // Each right position can match only one left row: both inputs' keys are unique.
            let other = right[position].take().expect("right match is unique");
            let parents = ((0, index), Some((1, position)));
            if equivalent(&row, &other, &ignored) {
                sources.record(EQUAL, parents.0, parents.1);
                equal.push(row);
            } else {
                sources.record(CHANGED, parents.0, parents.1);
                changed.push(Value::Object(Map::from_iter([
                    ("left".into(), row),
                    ("right".into(), other),
                ])));
            }
        }
        let right_only = right
            .into_iter()
            .enumerate()
            .filter_map(|(index, row)| {
                let row = row?;
                sources.record(RIGHT_ONLY, (1, index), None);
                Some(row)
            })
            .collect();
        ctx.record_sources(sources);
        Ok(NodeResult::Output(PortItems::from([
            (LEFT_ONLY.into(), left_only),
            (EQUAL.into(), equal),
            (CHANGED.into(), changed),
            (RIGHT_ONLY.into(), right_only),
        ])))
    }
}

fn match_positions(
    left: &[Value],
    right: &[Value],
    fields: &[KeyValue],
) -> Result<Vec<Option<usize>>, NodeError> {
    let right_paths: Vec<_> = fields.iter().map(|pair| pair.value.trim()).collect();
    let mut right_index = HashMap::with_capacity(right.len());
    for (index, row) in right.iter().enumerate() {
        if let Some(key) = row_key(row, &right_paths, INPUT2, index)?
            && right_index.insert(key, index).is_some()
        {
            return Err(duplicate_key(INPUT2, index));
        }
    }

    let left_paths: Vec<_> = fields.iter().map(|pair| pair.name.trim()).collect();
    let mut seen = HashSet::with_capacity(left.len());
    left.iter()
        .enumerate()
        .map(|(index, row)| {
            let Some(key) = row_key(row, &left_paths, INPUT1, index)? else {
                return Ok(None);
            };
            let matched = right_index.get(&key).copied();
            if !seen.insert(key) {
                return Err(duplicate_key(INPUT1, index));
            }
            Ok(matched)
        })
        .collect()
}

fn row_key<'a>(
    row: &'a Value,
    paths: &[&str],
    port: &str,
    index: usize,
) -> Result<Option<Vec<&'a Value>>, NodeError> {
    let key: Option<Vec<_>> = paths
        .iter()
        .map(|path| get_path(row, path).filter(|value| !value.is_null()))
        .collect();
    if key.as_ref().is_some_and(|parts| {
        parts
            .iter()
            .any(|value| value.is_array() || value.is_object())
    }) {
        return Err(NodeError::Execution(format!(
            "{port} item {}: key fields must be strings, numbers, or booleans",
            index + 1
        )));
    }
    Ok(key)
}

fn duplicate_key(port: &str, index: usize) -> NodeError {
    NodeError::Execution(format!("{port} item {}: duplicate key", index + 1))
}

fn equivalent(left: &Value, right: &Value, ignored: &HashSet<&str>) -> bool {
    let Some((left, right)) = left.as_object().zip(right.as_object()) else {
        return left == right;
    };
    left.iter()
        .all(|(field, value)| ignored.contains(field.as_str()) || right.get(field) == Some(value))
        && right
            .keys()
            .all(|field| ignored.contains(field.as_str()) || left.contains_key(field))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{Items, builtin::test_support::ctx_ports};

    async fn compare(config: &Value, left: Items, right: Items) -> Result<PortItems, NodeError> {
        let input = PortItems::from([(INPUT1.into(), left), (INPUT2.into(), right)]);
        match CompareDatasets.execute(ctx_ports(config, input)).await? {
            NodeResult::Output(output) => Ok(output),
            other => panic!("expected output, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn matches_composite_keys_without_reordering_rows() {
        let config = json!({
            "keys": [{ "name": "id", "value": "id" }, { "name": "scope", "value": "scope" }],
            "ignoredFields": "updated\nextra"
        });
        let first = json!({ "id": 1, "scope": "A", "updated": 1 });
        let before = json!({ "id": 1, "scope": "B", "enabled": false });
        let after = json!({ "id": 1, "scope": "B", "enabled": true });
        let missing = json!({ "id": 1, "scope": null });
        let absent = json!({ "id": 3 });
        let typed = json!({ "id": "1", "scope": "A" });
        let right_only = json!({ "id": 2, "scope": "C" });
        let result = compare(
            &config,
            vec![
                first.clone(),
                before.clone(),
                missing.clone(),
                absent.clone(),
                typed.clone(),
            ],
            vec![
                right_only.clone(),
                after.clone(),
                json!({ "scope": "A", "id": 1, "extra": true }),
                missing.clone(),
            ],
        )
        .await
        .unwrap();
        assert_eq!(result[EQUAL], vec![first]);
        assert_eq!(
            result[CHANGED],
            vec![json!({ "left": before, "right": after })]
        );
        assert_eq!(result[LEFT_ONLY], vec![missing.clone(), absent, typed]);
        assert_eq!(result[RIGHT_ONLY], vec![right_only, missing]);
    }

    #[tokio::test]
    async fn handles_aliases_and_an_empty_side_and_rejects_duplicate_keys() {
        let config = json!({ "keys": [{ "name": "item.id", "value": "ref" }] });
        let left = json!({ "item": { "id": 1 } });
        let right = json!({ "ref": 1 });
        for (a, b, side) in [
            (vec![left.clone(); 2], vec![], INPUT1),
            (vec![], vec![right.clone(); 2], INPUT2),
        ] {
            let error = compare(&config, a, b).await.unwrap_err();
            assert_eq!(error.to_string(), format!("{side} item 2: duplicate key"));
        }
        let result = compare(&config, vec![left.clone()], vec![right.clone()])
            .await
            .unwrap();
        assert_eq!(
            result[CHANGED],
            vec![json!({ "left": left, "right": right })]
        );
        let result = compare(&config, vec![], vec![right.clone()]).await.unwrap();
        assert_eq!(result[RIGHT_ONLY], vec![right]);
        assert!(result[LEFT_ONLY].is_empty());
        assert!(
            CompareDatasets
                .check_config(&json!({ "keys": [] }))
                .is_err()
        );
    }
}
