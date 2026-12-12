use serde_json::Value;

use super::{Output, ParseResult, SHAPE_ERROR, SIZE_ERROR, array, string};

pub(super) fn write(value: &Value, output: &mut Output) -> ParseResult<()> {
    entries(array(value, "rules")?, output)
}

fn entries(values: &[Value], output: &mut Output) -> ParseResult<()> {
    for value in values {
        match string(value, "type")? {
            "style" => {
                output.push(string(value, "selector")?)?;
                output.push("{")?;
                entries(array(value, "entries")?, output)?;
                output.push("}")?;
            }
            "declaration" => {
                identifier(string(value, "name")?, output)?;
                output.push(":")?;
                output.push(string(value, "value")?)?;
                if value["important"].as_bool().ok_or(SHAPE_ERROR)? {
                    output.push(" !important")?;
                }
                output.push(";")?;
            }
            "atRule" => {
                output.push("@")?;
                identifier(string(value, "name")?, output)?;
                output.push(" ")?;
                output.push(string(value, "prelude")?)?;
                match value.get("block") {
                    Some(Value::Null) => output.push(";")?,
                    Some(Value::String(raw)) => {
                        output.push("{")?;
                        output.push(raw)?;
                        output.push("}")?;
                    }
                    Some(Value::Array(block)) => {
                        output.push("{")?;
                        entries(block, output)?;
                        output.push("}")?;
                    }
                    _ => return Err(SHAPE_ERROR.into()),
                }
            }
            _ => return Err(SHAPE_ERROR.into()),
        }
    }
    Ok(())
}

fn identifier(text: &str, output: &mut Output) -> ParseResult<()> {
    cssparser::serialize_identifier(text, output).map_err(|_| SIZE_ERROR.into())
}
