use std::fmt::Write as _;

use serde_json::Value;

use super::{Output, ParseResult, SIZE_ERROR};

pub(super) fn write(value: &Value, output: &mut Output) -> ParseResult<()> {
    write_value(value, output, "")?;
    output.push("\n")
}

fn write_value(value: &Value, output: &mut Output, indent: &str) -> ParseResult<()> {
    match value {
        Value::Object(fields) if !fields.is_empty() => {
            for (index, (key, value)) in fields.iter().enumerate() {
                if index != 0 {
                    output.push("\n")?;
                    output.push(indent)?;
                }
                // YAML limits implicit keys to 1,024 characters including escapes.
                let explicit = key.chars().take(161).count() > 160;
                if explicit {
                    output.push("? ")?;
                }
                write_string(key, output)?;
                if explicit {
                    output.push("\n")?;
                    output.push(indent)?;
                }
                output.push(":")?;
                write_child(value, output, indent)?;
            }
            Ok(())
        }
        Value::Array(values) if !values.is_empty() => {
            for (index, value) in values.iter().enumerate() {
                if index != 0 {
                    output.push("\n")?;
                    output.push(indent)?;
                }
                output.push("-")?;
                write_child(value, output, indent)?;
            }
            Ok(())
        }
        Value::String(value) => write_string(value, output),
        _ => output.json(value),
    }
}

fn write_child(value: &Value, output: &mut Output, indent: &str) -> ParseResult<()> {
    let collection = match value {
        Value::Object(fields) => !fields.is_empty(),
        Value::Array(values) => !values.is_empty(),
        _ => false,
    };
    if collection {
        let indent = format!("{indent}  ");
        output.push("\n")?;
        output.push(&indent)?;
        write_value(value, output, &indent)
    } else {
        output.push(" ")?;
        write_value(value, output, indent)
    }
}

fn write_string(text: &str, output: &mut Output) -> ParseResult<()> {
    output.push("\"")?;
    let mut start = 0;
    for (index, ch) in text.char_indices() {
        match ch {
            '"' | '\\' => {
                output.push(&text[start..index])?;
                write!(output, "\\{ch}").map_err(|_| SIZE_ERROR)?;
            }
            '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}' => {
                output.push(&text[start..index])?;
                write!(output, "\\u{:04x}", ch as u32).map_err(|_| SIZE_ERROR)?;
            }
            ch if ch.is_control() => {
                output.push(&text[start..index])?;
                write!(output, "\\u{:04x}", ch as u32).map_err(|_| SIZE_ERROR)?;
            }
            _ => continue,
        }
        start = index + ch.len_utf8();
    }
    output.push(&text[start..])?;
    output.push("\"")
}
