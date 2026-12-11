use std::fmt;

use serde::de::{DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

use super::{DEPTH_ERROR, ENTRY_ERROR, Entries, ParseResult, check_depth};

pub(super) fn parse(text: &str) -> ParseResult {
    let mut deserializer = serde_json::Deserializer::from_str(text);
    let value = ReadValue {
        depth: 0,
        entries: &mut Entries::default(),
    }
    .deserialize(&mut deserializer)
    .map_err(diagnostic)?;
    deserializer.end().map_err(diagnostic)?;
    Ok(value)
}

fn diagnostic(error: serde_json::Error) -> String {
    // Use fixed diagnostics rather than forwarding values from deserializer errors.
    let detail = error.to_string();
    let reason = if detail.starts_with(DEPTH_ERROR) {
        DEPTH_ERROR
    } else if detail.starts_with(ENTRY_ERROR) {
        ENTRY_ERROR
    } else {
        "invalid JSON document"
    };
    format!(
        "{reason} at line {}, column {}",
        error.line(),
        error.column()
    )
}

struct ReadValue<'a> {
    depth: usize,
    entries: &'a mut Entries,
}

impl<'de> DeserializeSeed<'de> for ReadValue<'_> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        self.entries.add(1).map_err(D::Error::custom)?;
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for ReadValue<'_> {
    type Value = Value;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_unit<E: Error>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_bool<E: Error>(self, value: bool) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_i64<E: Error>(self, value: i64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_u64<E: Error>(self, value: u64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_f64<E: Error>(self, value: f64) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_str<E: Error>(self, value: &str) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_string<E: Error>(self, value: String) -> Result<Value, E> {
        Ok(value.into())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut input: A) -> Result<Value, A::Error> {
        let depth = self.depth + 1;
        check_depth(depth).map_err(A::Error::custom)?;
        let mut values = Vec::new();
        while let Some(value) = input.next_element_seed(ReadValue {
            depth,
            entries: self.entries,
        })? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut input: A) -> Result<Value, A::Error> {
        let depth = self.depth + 1;
        check_depth(depth).map_err(A::Error::custom)?;
        let mut values = Map::new();
        while let Some(key) = input.next_key::<String>()? {
            let value = input.next_value_seed(ReadValue {
                depth,
                entries: self.entries,
            })?;
            values.insert(key, value);
        }
        Ok(Value::Object(values))
    }
}
