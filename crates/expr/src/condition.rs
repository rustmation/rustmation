//! Structured conditions shared by the If, Filter and Switch nodes.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{ExprError, Scope, render, to_text};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditionGroup {
    #[serde(default)]
    pub combinator: Combinator,
    #[serde(default)]
    pub conditions: Vec<Clause>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Clause {
    Condition(Condition),
    Group(ConditionGroup),
}

impl<'de> Deserialize<'de> for Clause {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        if value.get("conditions").is_some() && value.get("combinator").is_some() {
            serde_json::from_value(value).map(Self::Group)
        } else {
            serde_json::from_value(value).map(Self::Condition)
        }
        .map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Combinator {
    #[default]
    And,
    Or,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Condition {
    /// Template, usually `{{ $json.field }}`.
    #[serde(default)]
    pub left: String,
    pub operator: Operator,
    /// Template; ignored by unary operators.
    #[serde(default)]
    pub right: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Operator {
    Equals,
    NotEquals,
    Contains,
    NotContains,
    StartsWith,
    EndsWith,
    Regex,
    IsEmpty,
    IsNotEmpty,
    Gt,
    Gte,
    Lt,
    Lte,
    IsTrue,
    IsFalse,
    Exists,
    NotExists,
}

impl ConditionGroup {
    pub fn validate(value: &Value, path: &str) -> Result<(), String> {
        fn walk(
            group: &Value,
            path: &str,
            depth: usize,
            groups: &mut usize,
            conditions: &mut usize,
        ) -> Result<(), String> {
            *groups += 1;
            if depth > 4 || *groups > 16 {
                return Err(format!(
                    "{path}: use at most 16 groups and four group levels"
                ));
            }
            if let Some(value) = group.get("combinator") {
                serde_json::from_value::<Combinator>(value.clone())
                    .map_err(|error| format!("{path}: {error}"))?;
            }
            let entries = group.get("conditions").and_then(Value::as_array);
            if depth > 1 {
                if entries.is_none_or(Vec::is_empty) || group.get("combinator").is_none() {
                    return Err(format!("{path}: select a combinator and add a condition"));
                }
                if group.get("operator").is_some() {
                    return Err(format!("{path}: a group cannot have a condition operator"));
                }
            }
            for (index, entry) in entries.into_iter().flatten().enumerate() {
                let path = format!("{path}.{}", index + 1);
                if entry.get("conditions").is_some() || entry.get("combinator").is_some() {
                    walk(entry, &path, depth + 1, groups, conditions)?;
                } else {
                    *conditions += 1;
                    if *conditions > 64 {
                        return Err(format!("{path}: use at most 64 conditions"));
                    }
                    serde_json::from_value::<Condition>(entry.clone())
                        .map_err(|error| format!("{path}: {error}"))?;
                }
            }
            Ok(())
        }

        let nested = value["conditions"].as_array().is_some_and(|entries| {
            entries
                .iter()
                .any(|entry| entry.get("conditions").is_some() || entry.get("combinator").is_some())
        });
        if nested {
            if serde_json::to_vec(value).expect("JSON serializes").len() > 64 * 1024 {
                return Err(format!("{path}: grouped conditions allow at most 64 KiB"));
            }
            walk(value, path, 1, &mut 0, &mut 0)
        } else {
            serde_json::from_value::<Self>(value.clone())
                .map(|_| ())
                .map_err(|error| format!("{path}: {error}"))
        }
    }

    /// An empty group matches everything.
    pub fn evaluate(&self, scope: &Scope) -> Result<bool, ExprError> {
        match self.combinator {
            Combinator::And => {
                for c in &self.conditions {
                    if !c.evaluate(scope)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Combinator::Or => {
                for c in &self.conditions {
                    if c.evaluate(scope)? {
                        return Ok(true);
                    }
                }
                Ok(self.conditions.is_empty())
            }
        }
    }
}

impl Clause {
    fn evaluate(&self, scope: &Scope) -> Result<bool, ExprError> {
        match self {
            Self::Condition(condition) => condition.evaluate(scope),
            Self::Group(group) => group.evaluate(scope),
        }
    }
}

impl Condition {
    pub fn evaluate(&self, scope: &Scope) -> Result<bool, ExprError> {
        use Operator::*;
        let left = render(&self.left, scope)?;
        let right = || render(&self.right, scope);
        Ok(match self.operator {
            Equals => loose_eq(&left, &right()?),
            NotEquals => !loose_eq(&left, &right()?),
            Contains => contains(&left, &right()?),
            NotContains => !contains(&left, &right()?),
            StartsWith => to_text(&left).starts_with(&to_text(&right()?)),
            EndsWith => to_text(&left).ends_with(&to_text(&right()?)),
            Regex => {
                let re = regex::Regex::new(&to_text(&right()?))
                    .map_err(|e| ExprError::Regex(e.to_string()))?;
                re.is_match(&to_text(&left))
            }
            IsEmpty => is_empty(&left),
            IsNotEmpty => !is_empty(&left),
            Gt => compare(&left, &right()?).is_some_and(|o| o.is_gt()),
            Gte => compare(&left, &right()?).is_some_and(|o| o.is_ge()),
            Lt => compare(&left, &right()?).is_some_and(|o| o.is_lt()),
            Lte => compare(&left, &right()?).is_some_and(|o| o.is_le()),
            IsTrue => truthy(&left) == Some(true),
            IsFalse => truthy(&left) == Some(false),
            Exists => !left.is_null(),
            NotExists => left.is_null(),
        })
    }
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// Numbers compare numerically (strings holding numbers are coerced),
/// everything else by its text form.
fn loose_eq(a: &Value, b: &Value) -> bool {
    if (a.is_number() || b.is_number())
        && let (Some(x), Some(y)) = (number(a), number(b))
    {
        return x == y;
    }
    a == b || to_text(a) == to_text(b)
}

fn compare(a: &Value, b: &Value) -> Option<std::cmp::Ordering> {
    match (number(a), number(b)) {
        (Some(x), Some(y)) => x.partial_cmp(&y),
        _ => match (a, b) {
            (Value::String(x), Value::String(y)) => Some(x.cmp(y)),
            _ => None,
        },
    }
}

fn contains(haystack: &Value, needle: &Value) -> bool {
    match haystack {
        Value::Array(items) => items.iter().any(|i| loose_eq(i, needle)),
        Value::Object(map) => map.contains_key(&to_text(needle)),
        other => to_text(other).contains(&to_text(needle)),
    }
}

fn is_empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}

fn truthy(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::String(s) if s.eq_ignore_ascii_case("true") => Some(true),
        Value::String(s) if s.eq_ignore_ascii_case("false") => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn check(item: Value, op: Operator, left: &str, right: &str) -> bool {
        let run_input = Value::Null;
        let items = [item];
        let scope = Scope::bare("r", &run_input).item(&items[0], &items, 0);
        Condition {
            left: left.into(),
            operator: op,
            right: right.into(),
        }
        .evaluate(&scope)
        .unwrap()
    }

    #[test]
    fn compares_numbers_and_strings() {
        let item = json!({ "age": 20, "name": "Ada Lovelace", "tags": ["x"], "ok": true });
        assert!(check(item.clone(), Operator::Gte, "{{ $json.age }}", "18"));
        assert!(!check(item.clone(), Operator::Lt, "{{ $json.age }}", "18"));
        assert!(check(
            item.clone(),
            Operator::Equals,
            "{{ $json.age }}",
            "20.0"
        ));
        assert!(check(
            item.clone(),
            Operator::Equals,
            "{{ $json.ok }}",
            "true"
        ));
        assert!(check(
            item.clone(),
            Operator::StartsWith,
            "{{ $json.name }}",
            "Ada"
        ));
        assert!(check(
            item.clone(),
            Operator::Contains,
            "{{ $json.tags }}",
            "x"
        ));
        assert!(check(
            item.clone(),
            Operator::Regex,
            "{{ $json.name }}",
            "^A.*e$"
        ));
        assert!(check(item.clone(), Operator::IsTrue, "{{ $json.ok }}", ""));
        assert!(check(
            item.clone(),
            Operator::NotExists,
            "{{ $json.nope }}",
            ""
        ));
        assert!(check(item, Operator::IsEmpty, "{{ $json.nope }}", ""));
    }

    #[test]
    fn groups_combine() {
        let run_input = Value::Null;
        let items = [json!({ "a": 1, "b": 2 })];
        let scope = Scope::bare("r", &run_input).item(&items[0], &items, 0);
        let group: ConditionGroup = serde_json::from_value(json!({
            "combinator": "or",
            "conditions": [
                { "left": "{{ $json.a }}", "operator": "equals", "right": "5" },
                { "left": "{{ $json.b }}", "operator": "gt", "right": "1" }
            ]
        }))
        .unwrap();
        assert!(group.evaluate(&scope).unwrap());
        assert!(ConditionGroup::default().evaluate(&scope).unwrap());
    }

    #[test]
    fn bad_regex_is_an_error() {
        let run_input = Value::Null;
        let scope = Scope::bare("r", &run_input);
        let c = Condition {
            left: "x".into(),
            operator: Operator::Regex,
            right: "(".into(),
        };
        assert!(matches!(c.evaluate(&scope), Err(ExprError::Regex(_))));
    }
}
