use std::collections::HashSet;

use async_trait::async_trait;
use chrono::{Datelike, Timelike};
use chrono_tz::Tz;
use rustmation_expr::{compare, date, format_date, render_string, shift_days};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::descriptor;
use crate::util::{config, schema, set_path};
use crate::{MAIN, Node, NodeContext, NodeDescriptor, NodeError, NodeResult, PortItems};

pub struct SplitOut;
pub struct Aggregate;
pub struct Sort;
pub struct Limit;
pub struct Deduplicate;
pub struct DateTime;

const MAX_SPLIT_OUTPUT_BYTES: usize = 16 * 1024 * 1024;

fn field<'a>(item: &'a Value, path: &str) -> &'a Value {
    if path.is_empty() {
        return item;
    }
    path.split('.')
        .try_fold(item, |item, part| match item {
            Value::Array(values) => values.get(part.parse::<usize>().ok()?),
            value => value.get(part),
        })
        .unwrap_or(&Value::Null)
}

fn remove_field(object: &mut Map<String, Value>, path: &str) {
    if let Some((head, tail)) = path.split_once('.') {
        if let Some(Value::Object(child)) = object.get_mut(head) {
            remove_field(child, tail);
        }
    } else {
        object.remove(path);
    }
}

fn text(name: &str, label: &str, default: &str) -> Value {
    schema::with(
        schema::field(name, label, "string"),
        "default",
        json!(default),
    )
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SplitConfig {
    field: String,
    output_field: String,
    keep_other_fields: bool,
}

#[async_trait]
impl Node for SplitOut {
    fn descriptor(&self) -> NodeDescriptor {
        descriptor(
            "core.splitOut",
            "Split Out",
            "Data",
            "Turn the values of an array field into separate items.",
            "ungroup",
            schema::form(vec![
                text("field", "Array field", ""),
                text(
                    "outputField",
                    "Output field (defaults to the array field)",
                    "",
                ),
                schema::field("keepOtherFields", "Keep other fields", "boolean"),
            ]),
        )
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg: SplitConfig = config(ctx.config)?;
        let source = cfg.field.trim();
        if source.is_empty() {
            return Err(NodeError::Config("select an array field".into()));
        }
        let output = if cfg.output_field.trim().is_empty() {
            source
        } else {
            cfg.output_field.trim()
        };
        let mut items = Vec::new();
        let mut errors = Vec::new();
        let mut bytes = 0usize;
        for (index, item) in ctx.take_main().into_iter().enumerate() {
            let Some(values) = field(&item, source).as_array() else {
                ctx.item_error(
                    &mut errors,
                    index,
                    &item,
                    format!("`{source}` is not an array"),
                )?;
                continue;
            };
            if items.len().saturating_add(values.len()) > 100_000 {
                return Err(NodeError::Execution(
                    "Split Out is limited to 100,000 output items".into(),
                ));
            }
            let mut other = if cfg.keep_other_fields {
                item.as_object().cloned().unwrap_or_default()
            } else {
                Map::new()
            };
            if cfg.keep_other_fields {
                remove_field(&mut other, source);
            }
            for value in values {
                let mut result = other.clone();
                set_path(&mut result, output, value.clone());
                let result = Value::Object(result);
                bytes += result.to_string().len();
                if bytes > MAX_SPLIT_OUTPUT_BYTES {
                    return Err(NodeError::Execution(
                        "Split Out output exceeds 16 MiB".into(),
                    ));
                }
                items.push(result);
            }
        }
        Ok(NodeResult::with_errors(
            PortItems::from([(MAIN.into(), items)]),
            errors,
        ))
    }
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct AggregateConfig {
    output_field: String,
}

impl Default for AggregateConfig {
    fn default() -> Self {
        Self {
            output_field: "items".into(),
        }
    }
}

#[async_trait]
impl Node for Aggregate {
    fn descriptor(&self) -> NodeDescriptor {
        descriptor(
            "core.aggregate",
            "Aggregate",
            "Data",
            "Collect the input items into an array in one item.",
            "layers",
            schema::form(vec![text("outputField", "Output field", "items")]),
        )
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg: AggregateConfig = config(ctx.config)?;
        if cfg.output_field.trim().is_empty() {
            return Err(NodeError::Config("set an output field".into()));
        }
        let mut value = Map::new();
        set_path(
            &mut value,
            cfg.output_field.trim(),
            Value::Array(ctx.take_main()),
        );
        Ok(NodeResult::main(vec![Value::Object(value)]))
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct SortConfig {
    field: String,
    descending: bool,
}

#[async_trait]
impl Node for Sort {
    fn descriptor(&self) -> NodeDescriptor {
        descriptor(
            "core.sort",
            "Sort",
            "Data",
            "Sort items by a field, keeping ties in input order.",
            "arrow-down-wide-narrow",
            schema::form(vec![
                text("field", "Sort field", ""),
                schema::field("descending", "Descending", "boolean"),
            ]),
        )
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg: SortConfig = config(ctx.config)?;
        let mut items = ctx.take_main();
        items.sort_by(|a, b| {
            let order = compare(field(a, cfg.field.trim()), field(b, cfg.field.trim()));
            if cfg.descending {
                order.reverse()
            } else {
                order
            }
        });
        Ok(NodeResult::main(items))
    }
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct LimitConfig {
    count: usize,
    keep_last: bool,
}

impl Default for LimitConfig {
    fn default() -> Self {
        Self {
            count: 10,
            keep_last: false,
        }
    }
}

#[async_trait]
impl Node for Limit {
    fn descriptor(&self) -> NodeDescriptor {
        descriptor(
            "core.limit",
            "Limit",
            "Data",
            "Keep only the first or last items.",
            "list-end",
            schema::form(vec![
                schema::with(
                    schema::field("count", "Maximum items", "number"),
                    "default",
                    json!(10),
                ),
                schema::field("keepLast", "Keep last items", "boolean"),
            ]),
        )
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg: LimitConfig = config(ctx.config)?;
        let mut items = ctx.take_main();
        if cfg.keep_last {
            items.drain(..items.len().saturating_sub(cfg.count));
        } else {
            items.truncate(cfg.count);
        }
        Ok(NodeResult::main(items))
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct DedupConfig {
    field: String,
}

#[async_trait]
impl Node for Deduplicate {
    fn descriptor(&self) -> NodeDescriptor {
        descriptor(
            "core.deduplicate",
            "Remove Duplicates",
            "Data",
            "Keep the first item for each distinct value.",
            "copy-minus",
            schema::form(vec![text(
                "field",
                "Field (blank compares whole items)",
                "",
            )]),
        )
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg: DedupConfig = config(ctx.config)?;
        let mut items = ctx.take_main();
        let mut seen = HashSet::new();
        items.retain(|item| seen.insert(field(item, cfg.field.trim()).to_string()));
        Ok(NodeResult::main(items))
    }
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
enum DateMode {
    #[default]
    Format,
    Shift,
    Extract,
}

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct DateConfig {
    mode: DateMode,
    source: String,
    input_format: String,
    format: String,
    timezone: Tz,
    days: i64,
    output_field: String,
}

impl Default for DateConfig {
    fn default() -> Self {
        Self {
            mode: DateMode::Format,
            source: "{{ $json.date }}".into(),
            input_format: String::new(),
            format: "%Y-%m-%d".into(),
            timezone: chrono_tz::UTC,
            days: 0,
            output_field: "date".into(),
        }
    }
}

impl DateConfig {
    fn transform(&self, text: &str) -> Result<Value, rustmation_expr::ExprError> {
        let input_format = (!self.input_format.is_empty()).then_some(self.input_format.as_str());
        let date = date(text, input_format, self.timezone)?;
        Ok(match self.mode {
            DateMode::Format => format_date(date, &self.format)?.into(),
            DateMode::Shift => shift_days(date, self.days)?.to_rfc3339().into(),
            DateMode::Extract => json!({
                "year": date.year(), "month": date.month(), "day": date.day(),
                "hour": date.hour(), "minute": date.minute(), "second": date.second(),
                "weekday": date.weekday().number_from_monday(), "timezone": self.timezone.name(),
            }),
        })
    }
}

#[async_trait]
impl Node for DateTime {
    fn descriptor(&self) -> NodeDescriptor {
        descriptor(
            "core.dateTime",
            "Date & Time",
            "Data",
            "Format a date, shift calendar days, or extract its parts.",
            "calendar-cog",
            schema::form(vec![
                schema::select(
                    "mode",
                    "Operation",
                    &[
                        ("format", "Format"),
                        ("shift", "Shift days"),
                        ("extract", "Extract parts"),
                    ],
                    "format",
                ),
                schema::with(
                    text("source", "Date expression", "{{ $json.date }}"),
                    "expression",
                    json!(true),
                ),
                text("inputFormat", "Input format (blank for ISO)", ""),
                text("timezone", "Time zone", "UTC"),
                schema::show_if(
                    text("format", "Output format", "%Y-%m-%d"),
                    "mode",
                    &["format"],
                ),
                schema::show_if(schema::field("days", "Days", "number"), "mode", &["shift"]),
                text("outputField", "Output field", "date"),
            ]),
        )
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg: DateConfig = config(ctx.config)?;
        if cfg.output_field.trim().is_empty() {
            return Err(NodeError::Config("set an output field".into()));
        }
        let items = ctx.take_main();
        let scope = ctx.scope();
        let mut output = Vec::with_capacity(items.len());
        let mut errors = Vec::new();
        for (index, item) in items.iter().enumerate() {
            match render_string(&cfg.source, &scope.item(item, &items, index))
                .and_then(|text| cfg.transform(&text))
            {
                Ok(date) => {
                    let mut value = item.as_object().cloned().unwrap_or_default();
                    set_path(&mut value, cfg.output_field.trim(), date);
                    output.push(Value::Object(value));
                }
                Err(error) => ctx.item_error(&mut errors, index, item, error)?,
            }
        }
        Ok(NodeResult::with_errors(
            PortItems::from([(MAIN.into(), output)]),
            errors,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Items,
        builtin::test_support::{ctx, port},
    };

    async fn apply(node: &dyn Node, config: Value, items: Items) -> Items {
        port(node.execute(ctx(&config, items)).await.unwrap(), MAIN)
    }

    #[tokio::test]
    async fn splits_sorts_deduplicates_limits_and_aggregates() {
        let items = apply(
            &SplitOut,
            json!({"field": "data.values", "outputField": "key", "keepOtherFields": true}),
            vec![json!({"origin": "first", "data": {"values": [3, 1, 3, 2], "count": 4}})],
        )
        .await;
        assert_eq!(items.len(), 4);
        assert_eq!(
            items[0],
            json!({"origin": "first", "data": {"count": 4}, "key": 3})
        );
        let items = apply(&Sort, json!({"field": "key"}), items).await;
        let items = apply(&Deduplicate, json!({"field": "key"}), items).await;
        let items = apply(&Limit, json!({"count": 2, "keepLast": true}), items).await;
        assert_eq!(
            items
                .iter()
                .map(|item| item["key"].as_i64().unwrap())
                .collect::<Vec<_>>(),
            [2, 3]
        );
        let aggregate = apply(
            &Aggregate,
            json!({"outputField": "results.items"}),
            items.clone(),
        )
        .await;
        assert_eq!(aggregate, [json!({"results": {"items": items}})]);
    }

    #[tokio::test]
    async fn transforms_dates_using_the_selected_time_zone() {
        let input = vec![json!({"date": "2026-07-01T22:30:00Z"})];
        let date = apply(
            &DateTime,
            json!({"timezone": "Europe/Berlin", "outputField": "result"}),
            input.clone(),
        )
        .await;
        assert_eq!(date[0]["result"], "2026-07-02");
        let shifted = apply(
            &DateTime,
            json!({"mode": "shift", "days": -1, "timezone": "Europe/Berlin"}),
            input.clone(),
        )
        .await;
        assert_eq!(shifted[0]["date"], "2026-07-01T00:30:00+02:00");
        let extracted = apply(
            &DateTime,
            json!({"mode": "extract", "timezone": "Europe/Berlin"}),
            input,
        )
        .await;
        assert_eq!(extracted[0]["date"]["hour"], 0);
    }
}
