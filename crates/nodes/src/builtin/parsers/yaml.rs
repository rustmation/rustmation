use saphyr_parser::{Event, Marker, Parser, ScalarStyle, StrInput, Tag};
use serde_json::{Map, Number, Value};

use super::{Entries, ParseResult, check_depth};

pub(super) fn parse(text: &str) -> ParseResult {
    let mut document = Document {
        parser: Parser::new_from_str(text),
        entries: Entries::default(),
    };
    document.next()?; // StreamStart
    let (start, pos) = document.next()?;
    if matches!(start, Event::StreamEnd) {
        return Ok(Value::Null);
    }
    if !matches!(start, Event::DocumentStart(_)) {
        return Err(at("expected a YAML document", pos));
    }
    let (event, pos) = document.next()?;
    let value = document.value(event, pos, 0)?;
    let (end, pos) = document.next()?;
    if !matches!(end, Event::DocumentEnd) {
        return Err(at("expected the end of the document", pos));
    }
    let (end, pos) = document.next()?;
    if !matches!(end, Event::StreamEnd) {
        return Err(at("expected a single YAML document", pos));
    }
    Ok(value)
}

struct Document<'a> {
    parser: Parser<'a, StrInput<'a>>,
    entries: Entries,
}

impl<'a> Document<'a> {
    fn next(&mut self) -> ParseResult<(Event<'a>, Marker)> {
        self.parser
            .next_event()
            .ok_or("unexpected end of YAML stream")?
            .map(|(event, span)| (event, span.start))
            .map_err(|error| at("invalid YAML syntax", *error.marker()))
    }

    fn value(&mut self, event: Event<'a>, pos: Marker, depth: usize) -> ParseResult {
        self.entries.add(1).map_err(|error| at(error, pos))?;
        match event {
            Event::Scalar(text, style, _, tag) => {
                scalar(&text, style, tag.as_deref()).map_err(|error| at(error, pos))
            }
            Event::SequenceStart(_, tag) => {
                collection_tag(tag.as_deref(), "seq").map_err(|error| at(error, pos))?;
                check_depth(depth + 1).map_err(|error| at(error, pos))?;
                let mut values = Vec::new();
                loop {
                    let (event, pos) = self.next()?;
                    if matches!(event, Event::SequenceEnd) {
                        return Ok(Value::Array(values));
                    }
                    values.push(self.value(event, pos, depth + 1)?);
                }
            }
            Event::MappingStart(_, tag) => {
                collection_tag(tag.as_deref(), "map").map_err(|error| at(error, pos))?;
                check_depth(depth + 1).map_err(|error| at(error, pos))?;
                let mut values = Map::new();
                loop {
                    let (event, pos) = self.next()?;
                    if matches!(event, Event::MappingEnd) {
                        return Ok(Value::Object(values));
                    }
                    let Value::String(key) = self.value(event, pos, depth + 1)? else {
                        return Err(at("mapping keys must be strings", pos));
                    };
                    if values.contains_key(&key) {
                        return Err(at("duplicate mapping key", pos));
                    }
                    let (event, pos) = self.next()?;
                    values.insert(key, self.value(event, pos, depth + 1)?);
                }
            }
            Event::Alias(_) => Err(at("aliases are not supported", pos)),
            _ => Err(at("expected a YAML value", pos)),
        }
    }
}

fn at(reason: &str, pos: Marker) -> String {
    format!("{reason} at line {}, column {}", pos.line(), pos.col() + 1)
}

fn collection_tag(tag: Option<&Tag>, expected: &str) -> Result<(), &'static str> {
    match tag {
        None => Ok(()),
        Some(tag)
            if is_non_specific(tag) || tag.is_yaml_core_schema() && tag.suffix == expected =>
        {
            Ok(())
        }
        _ => Err("unsupported collection tag"),
    }
}

fn scalar(text: &str, style: ScalarStyle, tag: Option<&Tag>) -> Result<Value, &'static str> {
    match tag {
        Some(tag) if tag.is_yaml_core_schema() => match tag.suffix.as_str() {
            "str" => Ok(text.into()),
            "null" if is_null(text) => Ok(Value::Null),
            "bool" => boolean(text).map(Value::Bool).ok_or("invalid !!bool value"),
            "int" => integer(text).ok_or("invalid !!int value")?,
            "float" => float(text).ok_or("invalid !!float value")?,
            _ => Err("unsupported or invalid scalar tag"),
        },
        Some(tag) if is_non_specific(tag) => Ok(text.into()),
        Some(_) => Err("unsupported scalar tag"),
        None if style != ScalarStyle::Plain => Ok(text.into()),
        None if is_null(text) => Ok(Value::Null),
        None => {
            if let Some(value) = boolean(text) {
                return Ok(value.into());
            }
            if let Some(value) = integer(text).or_else(|| float(text)) {
                return value;
            }
            Ok(text.into())
        }
    }
}

fn is_non_specific(tag: &Tag) -> bool {
    tag.handle.is_empty() && tag.suffix == "!"
}

fn is_null(text: &str) -> bool {
    matches!(text, "" | "~" | "null" | "Null" | "NULL")
}

fn boolean(text: &str) -> Option<bool> {
    match text {
        "true" | "True" | "TRUE" => Some(true),
        "false" | "False" | "FALSE" => Some(false),
        _ => None,
    }
}

fn integer(text: &str) -> Option<Result<Value, &'static str>> {
    let (radix, digits, negative) = if let Some(digits) = text.strip_prefix("0x") {
        (16, digits, false)
    } else if let Some(digits) = text.strip_prefix("0o") {
        (8, digits, false)
    } else {
        (
            10,
            text.strip_prefix(['+', '-']).unwrap_or(text),
            text.starts_with('-'),
        )
    };
    if digits.is_empty() || !digits.chars().all(|digit| digit.is_digit(radix)) {
        return None;
    }
    let magnitude = u64::from_str_radix(digits, radix).ok();
    let value = if negative {
        magnitude
            .filter(|value| *value <= i64::MIN.unsigned_abs())
            .map(|value| Value::from((value as i64).wrapping_neg()))
    } else {
        magnitude.map(Value::from)
    };
    Some(value.ok_or("integer is outside the JSON number range"))
}

fn float(text: &str) -> Option<Result<Value, &'static str>> {
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    if matches!(unsigned, ".inf" | ".Inf" | ".INF") || matches!(text, ".nan" | ".NaN" | ".NAN") {
        return Some(Err("non-finite numbers are not supported"));
    }
    // Rust accepts all finite spellings from the YAML Core float pattern, but
    // also accepts `inf` and `NaN`. Those bare values are strings in YAML.
    if !unsigned.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        return None;
    }
    let number = text.parse::<f64>().ok()?;
    Some(
        Number::from_f64(number)
            .map(Value::Number)
            .ok_or("non-finite numbers are not supported"),
    )
}
