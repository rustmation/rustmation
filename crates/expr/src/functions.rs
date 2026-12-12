use std::{collections::BTreeSet, fmt::Write};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use chrono::{DateTime, Days, NaiveDate, NaiveDateTime, TimeZone, Utc, format::Item};
use chrono_tz::Tz;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::{ExprError, to_text};

pub const MAX_BYTES: usize = 1024 * 1024;
pub const MAX_ITEMS: usize = 10_000;

pub struct Function {
    pub name: &'static str,
    pub signature: &'static str,
    pub description: &'static str,
    pub group: &'static str,
}

impl Function {
    pub fn method_signature(&self) -> Option<String> {
        let (_, arguments) = self.signature.split_once('(')?;
        let arguments = arguments.strip_suffix(')')?;
        if !arguments.is_empty() {
            let rest = arguments.split_once(", ").map_or("", |(_, rest)| rest);
            return Some(format!("{}({rest})", self.name));
        }
        None
    }
}

macro_rules! catalog {
    ($($group:literal => { $($name:ident($min:literal $(, $max:literal)?) => $signature:literal, $description:literal;)* })*) => {
        pub const FUNCTIONS: &[Function] = &[
            $($(Function {
                name: stringify!($name), signature: $signature, description: $description, group: $group,
            },)*)*
        ];

        fn arity(name: &str) -> Option<(usize, usize)> {
            match name {
                $($(stringify!($name) => Some(($min, catalog!(@max $min $(, $max)?))),)*)*
                _ => None,
            }
        }
    };
    (@max $min:literal, $max:literal) => { $max };
    (@max $min:literal) => { $min };
}

catalog! {
    "Text" => {
        upper(1) => "upper(text)", "Convert to uppercase.";
        lower(1) => "lower(text)", "Convert to lowercase.";
        trim(1) => "trim(text)", "Remove leading and trailing whitespace.";
        split(2) => "split(text, separator)", "Split a string into an array.";
        replace(3) => "replace(text, from, to)", "Replace all literal occurrences.";
        contains(2) => "contains(text, part)", "Check for a substring.";
        startsWith(2) => "startsWith(text, prefix)", "Check for a prefix.";
        slice(2, 3) => "slice(value, start, end?)", "Take a range of characters or items.";
        length(1) => "length(value)", "Count characters, items, or object keys.";
        padStart(2, 3) => "padStart(text, length, pad?)", "Pad with spaces or a supplied string.";
        urlEncode(1) => "urlEncode(text)", "Percent-encode a URL component.";
        base64(1) => "base64(text)", "Encode UTF-8 bytes with Base64.";
        hash(1, 2) => "hash(text, algorithm?)", "Return a SHA-256 or MD5 hex digest.";
    }
    "Numbers" => {
        round(1) => "round(number)", "Round to the nearest integer.";
        floor(1) => "floor(number)", "Round down.";
        ceil(1) => "ceil(number)", "Round up.";
        abs(1) => "abs(number)", "Return the absolute value.";
        min(1, 32) => "min(numbers…)", "Return the lowest number from arguments or an array.";
        max(1, 32) => "max(numbers…)", "Return the highest number from arguments or an array.";
        toNumber(1) => "toNumber(value)", "Parse a finite number.";
        format(1, 2) => "format(number, decimals?)", "Format a number with fixed decimal places.";
    }
    "Arrays" => {
        first(1) => "first(array)", "Get the first item, or null.";
        last(1) => "last(array)", "Get the last item, or null.";
        join(1, 2) => "join(array, separator?)", "Join items as text.";
        map(2) => "map(array, path)", "Read a dot path from each item.";
        filter(3) => "filter(array, path, value)", "Keep items whose dot path equals a value.";
        sum(1) => "sum(array)", "Add numbers.";
        avg(1) => "avg(array)", "Average numbers, or return null if empty.";
        unique(1) => "unique(array)", "Keep the first occurrence of each value.";
        sort(1, 2) => "sort(array, path?)", "Sort values or sort objects by a dot path.";
        flatten(1) => "flatten(array)", "Flatten one level.";
        includes(2) => "includes(array, value)", "Check whether an array includes a value.";
        mapBy(2) => "mapBy(array, expression)", "Transform each element using $value and $index.";
        filterBy(2) => "filterBy(array, predicate)", "Keep elements where the predicate returns true.";
        findBy(2) => "findBy(array, predicate)", "Return the first element matching the predicate, or null.";
    }
    "Objects" => {
        keys(1) => "keys(object)", "List object keys.";
        values(1) => "values(object)", "List object values.";
        merge(2, 32) => "merge(objects…)", "Combine objects; later keys overwrite earlier keys.";
        pick(2) => "pick(object, keys)", "Keep the named keys.";
        omit(2) => "omit(object, keys)", "Remove the named keys.";
    }
    "Dates" => {
        now(0) => "now()", "Current UTC date and time.";
        today(0, 1) => "today(timezone?)", "Current calendar date in a time zone.";
        parseDate(1, 3) => "parseDate(text, format?, timezone?)", "Parse a date to RFC 3339.";
        formatDate(2, 3) => "formatDate(date, format, timezone?)", "Format a date with strftime.";
        addDays(2, 3) => "addDays(date, days, timezone?)", "Shift a date by calendar days.";
        diff(2, 3) => "diff(later, earlier, unit?)", "Subtract dates in seconds, minutes, hours, or days.";
        toIso(1) => "toIso(date)", "Return the date as an RFC 3339 UTC timestamp.";
    }
    "Types" => {
        isEmpty(1) => "isEmpty(value)", "Check for null or an empty string, array, or object.";
        isNumber(1) => "isNumber(value)", "Check whether a value is a number.";
        toString(1) => "toString(value)", "Convert a value to display text.";
        toJson(1) => "toJson(value)", "Serialize a value as JSON text.";
        parseJson(1) => "parseJson(text)", "Parse JSON text.";
        uuid(0) => "uuid()", "Generate a random UUID.";
    }
}

fn invalid(message: impl Into<String>) -> ExprError {
    ExprError::Evaluation(message.into())
}

fn text(value: &Value) -> Result<&str, ExprError> {
    value.as_str().ok_or_else(|| invalid("expected text"))
}

fn array(value: &Value) -> Result<&[Value], ExprError> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| invalid("expected an array"))
}

fn object(value: &Value) -> Result<&Map<String, Value>, ExprError> {
    value
        .as_object()
        .ok_or_else(|| invalid("expected an object"))
}

pub fn number(value: &Value) -> Result<f64, ExprError> {
    value.as_f64().ok_or_else(|| invalid("expected a number"))
}

pub fn finite(value: f64) -> Result<Value, ExprError> {
    if !value.is_finite() {
        return Err(invalid("the result is not a finite number"));
    }
    if value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_991.0 {
        return Ok(Value::from(value as i64));
    }
    Ok(Value::from(value))
}

fn integer(value: &Value) -> Result<i64, ExprError> {
    if let Some(value) = value.as_i64() {
        return Ok(value);
    }
    let value = number(value)?;
    if value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_991.0 {
        return Ok(value as i64);
    }
    Err(invalid("expected an integer"))
}

fn path<'a>(item: &'a Value, path: &str) -> &'a Value {
    path.split('.')
        .try_fold(item, |item, part| match item {
            Value::Array(values) => values.get(part.parse::<usize>().ok()?),
            value => value.get(part),
        })
        .unwrap_or(&Value::Null)
}

/// A total ordering for JSON values used by Sort and the expression library.
pub fn compare(left: &Value, right: &Value) -> std::cmp::Ordering {
    fn rank(value: &Value) -> u8 {
        match value {
            Value::Null => 0,
            Value::Bool(_) => 1,
            Value::Number(_) => 2,
            Value::String(_) => 3,
            Value::Array(_) => 4,
            Value::Object(_) => 5,
        }
    }
    match (left, right) {
        (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
        (Value::Number(a), Value::Number(b)) => {
            let integer = |number: &serde_json::Number| {
                number
                    .as_i64()
                    .map(i128::from)
                    .or_else(|| number.as_u64().map(i128::from))
            };
            let mixed = |integer: i128, float: f64| {
                integer.cmp(&(float as i128)).then_with(|| {
                    0.0_f64
                        .partial_cmp(&float.fract())
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
            };
            match (integer(a), integer(b)) {
                (Some(a), Some(b)) => a.cmp(&b),
                (Some(a), None) => mixed(a, b.as_f64().unwrap_or_default()),
                (None, Some(b)) => mixed(b, a.as_f64().unwrap_or_default()).reverse(),
                _ => a
                    .as_f64()
                    .partial_cmp(&b.as_f64())
                    .unwrap_or(std::cmp::Ordering::Equal),
            }
        }
        (Value::String(a), Value::String(b)) => a.cmp(b),
        (Value::Array(_) | Value::Object(_), Value::Array(_) | Value::Object(_))
            if rank(left) == rank(right) =>
        {
            left.to_string().cmp(&right.to_string())
        }
        _ => rank(left).cmp(&rank(right)),
    }
}

fn range(start: i64, end: Option<i64>, length: usize) -> std::ops::Range<usize> {
    let length = length as i64;
    let offset = |index: i64| if index < 0 { (length + index).max(0) } else { index.min(length) } as usize;
    let start = offset(start);
    start..offset(end.unwrap_or(length)).max(start)
}

fn timezone(value: Option<&Value>) -> Result<Tz, ExprError> {
    value
        .map(text)
        .transpose()?
        .unwrap_or("UTC")
        .parse()
        .map_err(|_| invalid("expected an IANA time zone"))
}

pub fn date(value: &str, format: Option<&str>, timezone: Tz) -> Result<DateTime<Tz>, ExprError> {
    if let Some(format) = format {
        if let Ok(date) = DateTime::parse_from_str(value, format) {
            return Ok(date.with_timezone(&timezone));
        }
    } else if let Ok(date) = DateTime::parse_from_rfc3339(value) {
        return Ok(date.with_timezone(&timezone));
    }
    let local = NaiveDateTime::parse_from_str(value, format.unwrap_or("%Y-%m-%dT%H:%M:%S"))
        .or_else(|_| {
            NaiveDate::parse_from_str(value, format.unwrap_or("%Y-%m-%d"))
                .map(|date| date.and_hms_opt(0, 0, 0).expect("midnight is valid"))
        })
        .map_err(|_| invalid("invalid date"))?;
    timezone
        .from_local_datetime(&local)
        .single()
        .ok_or_else(|| invalid("local time is ambiguous or does not exist"))
}

pub fn format_date(date: DateTime<Tz>, pattern: &str) -> Result<String, ExprError> {
    let pattern = chrono::format::StrftimeItems::new(pattern)
        .parse()
        .map_err(|_| invalid("invalid date format"))?;
    let mut result = String::new();
    for item in pattern {
        match item {
            Item::Literal(text) | Item::Space(text) => result.push_str(text),
            item => write!(result, "{}", date.format_with_items(std::iter::once(item)))
                .map_err(|_| invalid("date format cannot be rendered"))?,
        }
        if result.len() > MAX_BYTES {
            return Err(ExprError::Limit("formatted date size"));
        }
    }
    Ok(result)
}

pub fn shift_days(date: DateTime<Tz>, days: i64) -> Result<DateTime<Tz>, ExprError> {
    let duration = Days::new(days.unsigned_abs());
    if days < 0 {
        date.checked_sub_days(duration)
    } else {
        date.checked_add_days(duration)
    }
    .ok_or_else(|| invalid("invalid date after shift"))
}

pub fn value_size(value: &Value) -> Result<usize, ExprError> {
    fn size(value: &Value, remaining: &mut usize, depth: usize) -> Result<(), ExprError> {
        if depth > 64 {
            return Err(ExprError::Limit("value nesting"));
        }
        let bytes = match value {
            Value::String(s) => s.len() + 2,
            Value::Array(values) if values.len() <= MAX_ITEMS => {
                for value in values {
                    size(value, remaining, depth + 1)?;
                }
                values.len() + 2
            }
            Value::Object(values) if values.len() <= MAX_ITEMS => {
                for (key, value) in values {
                    *remaining = remaining
                        .checked_sub(key.len() + 3)
                        .ok_or(ExprError::Limit("value size"))?;
                    size(value, remaining, depth + 1)?;
                }
                values.len() + 2
            }
            Value::Array(_) | Value::Object(_) => return Err(ExprError::Limit("collection size")),
            _ => 24,
        };
        *remaining = remaining
            .checked_sub(bytes)
            .ok_or(ExprError::Limit("value size"))?;
        Ok(())
    }
    let mut remaining = MAX_BYTES;
    size(value, &mut remaining, 0)?;
    Ok(MAX_BYTES - remaining)
}

pub fn call(name: &str, args: &[Value]) -> Result<Value, ExprError> {
    let (min, max) = arity(name).ok_or_else(|| invalid(format!("unknown function `{name}`")))?;
    if !(min..=max).contains(&args.len()) {
        return Err(invalid(format!("wrong number of arguments for `{name}`")));
    }
    let first = args.first().unwrap_or(&Value::Null);
    let out = match name {
        "lower" => text(first)?.to_lowercase().into(),
        "upper" => text(first)?.to_uppercase().into(),
        "trim" => text(first)?.trim().into(),
        "contains" => text(first)?.contains(text(&args[1])?).into(),
        "startsWith" => text(first)?.starts_with(text(&args[1])?).into(),
        "split" => {
            let values = text(first)?
                .split(text(&args[1])?)
                .take(MAX_ITEMS + 1)
                .map(Value::from)
                .collect::<Vec<_>>();
            Value::Array(values)
        }
        "replace" => {
            let src = text(first)?;
            let from = text(&args[1])?;
            let to = text(&args[2])?;
            let n = src.matches(from).count();
            if src
                .len()
                .saturating_add(n.saturating_mul(to.len().saturating_sub(from.len())))
                > MAX_BYTES
            {
                return Err(ExprError::Limit("replacement size"));
            }
            src.replace(from, to).into()
        }
        "slice" => {
            let start = integer(&args[1])?;
            let end = args.get(2).map(integer).transpose()?;
            if let Some(text) = first.as_str() {
                let selected = range(start, end, text.chars().count());
                text.chars()
                    .skip(selected.start)
                    .take(selected.len())
                    .collect::<String>()
                    .into()
            } else {
                let array = array(first)?;
                Value::Array(array[range(start, end, array.len())].to_vec())
            }
        }
        "length" => match first {
            Value::String(text) => text.chars().count().into(),
            Value::Array(items) => items.len().into(),
            Value::Object(map) => map.len().into(),
            _ => return Err(invalid("length requires a string, array, or object")),
        },
        "padStart" => {
            let src = text(first)?;
            let total = usize::try_from(integer(&args[1])?)
                .map_err(|_| invalid("length must be non-negative"))?;
            let pad = args.get(2).map(text).transpose()?.unwrap_or(" ");
            let count = total.saturating_sub(src.chars().count());
            if count > MAX_BYTES / 4 {
                return Err(ExprError::Limit("padding length"));
            }
            let mut out: String = pad.chars().cycle().take(count).collect();
            out.push_str(src);
            out.into()
        }
        "urlEncode" => url::form_urlencoded::byte_serialize(text(first)?.as_bytes())
            .collect::<String>()
            .replace('+', "%20")
            .into(),
        "base64" => STANDARD.encode(text(first)?).into(),
        "hash" => {
            let data = text(first)?.as_bytes();
            match args.get(1).map(text).transpose()?.unwrap_or("sha256") {
                "sha256" => hex::encode(Sha256::digest(data)).into(),
                "md5" => hex::encode(md5::Md5::digest(data)).into(),
                _ => return Err(invalid("hash algorithm must be sha256 or md5")),
            }
        }
        "round" => finite(number(first)?.round())?,
        "floor" => finite(number(first)?.floor())?,
        "ceil" => finite(number(first)?.ceil())?,
        "abs" => finite(number(first)?.abs())?,
        "min" | "max" => {
            let values = first
                .as_array()
                .filter(|_| args.len() == 1)
                .map_or(args, Vec::as_slice);
            let mut values = values.iter().map(number);
            let Some(first) = values.next() else {
                return Ok(Value::Null);
            };
            let combine = if name == "min" { f64::min } else { f64::max };
            finite(values.try_fold(first?, |value, next| Ok(combine(value, next?)))?)?
        }
        "toNumber" => finite(match first {
            Value::String(text) => text
                .trim()
                .parse()
                .map_err(|_| invalid("expected a number"))?,
            _ => number(first)?,
        })?,
        "format" => {
            let decimals = args.get(1).map(integer).transpose()?.unwrap_or(0);
            if !(0..=20).contains(&decimals) {
                return Err(invalid("decimals must be between 0 and 20"));
            }
            format!("{:.*}", decimals as usize, number(first)?).into()
        }
        "first" => array(first)?.first().cloned().unwrap_or(Value::Null),
        "last" => array(first)?.last().cloned().unwrap_or(Value::Null),
        "join" => {
            let separator = args.get(1).map(text).transpose()?.unwrap_or(",");
            let mut result = String::new();
            for (index, item) in array(first)?.iter().enumerate() {
                let value = to_text(item);
                if result
                    .len()
                    .saturating_add(value.len())
                    .saturating_add(separator.len())
                    > MAX_BYTES
                {
                    return Err(ExprError::Limit("joined text size"));
                }
                if index > 0 {
                    result.push_str(separator);
                }
                result.push_str(&value);
            }
            result.into()
        }
        "map" => {
            let field = text(&args[1])?;
            Value::Array(
                array(first)?
                    .iter()
                    .map(|item| path(item, field).clone())
                    .collect(),
            )
        }
        "filter" => {
            let field = text(&args[1])?;
            Value::Array(
                array(first)?
                    .iter()
                    .filter(|item| path(item, field) == &args[2])
                    .cloned()
                    .collect(),
            )
        }
        "sum" | "avg" => {
            let values = array(first)?;
            let sum = values
                .iter()
                .try_fold(0.0, |sum, value| Ok(sum + number(value)?))?;
            match name {
                "sum" => finite(sum)?,
                _ if values.is_empty() => Value::Null,
                _ => finite(sum / values.len() as f64)?,
            }
        }
        "unique" => {
            let mut seen = BTreeSet::new();
            Value::Array(
                array(first)?
                    .iter()
                    .filter(|item| seen.insert(item.to_string()))
                    .cloned()
                    .collect(),
            )
        }
        "sort" => {
            let field = args.get(1).map(text).transpose()?;
            let mut items = array(first)?.to_vec();
            items.sort_by(|a, b| {
                field.map_or_else(
                    || compare(a, b),
                    |field| compare(path(a, field), path(b, field)),
                )
            });
            Value::Array(items)
        }
        "flatten" => {
            let mut values = Vec::new();
            for item in array(first)? {
                if let Value::Array(inner) = item {
                    values.extend(inner.iter().cloned());
                } else {
                    values.push(item.clone());
                }
            }
            Value::Array(values)
        }
        "includes" => array(first)?.contains(&args[1]).into(),
        "keys" => Value::Array(object(first)?.keys().cloned().map(Value::from).collect()),
        "values" => Value::Array(object(first)?.values().cloned().collect()),
        "merge" => {
            let mut values = Map::new();
            for arg in args {
                values.extend(object(arg)?.clone());
                let merged = Value::Object(values);
                value_size(&merged)?;
                let Value::Object(map) = merged else {
                    unreachable!()
                };
                values = map;
            }
            Value::Object(values)
        }
        "pick" | "omit" => {
            let keys = array(&args[1])?
                .iter()
                .map(text)
                .collect::<Result<BTreeSet<_>, _>>()?;
            let keep = name == "pick";
            Value::Object(
                object(first)?
                    .iter()
                    .filter(|(key, _)| keys.contains(key.as_str()) == keep)
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect(),
            )
        }
        "now" => Utc::now().to_rfc3339().into(),
        "today" => Utc::now()
            .with_timezone(&timezone(args.first())?)
            .date_naive()
            .to_string()
            .into(),
        "parseDate" => date(
            text(first)?,
            args.get(1).map(text).transpose()?,
            timezone(args.get(2))?,
        )?
        .to_rfc3339()
        .into(),
        "formatDate" => format_date(
            date(text(first)?, None, timezone(args.get(2))?)?,
            text(&args[1])?,
        )?
        .into(),
        "addDays" => shift_days(
            date(text(first)?, None, timezone(args.get(2))?)?,
            integer(&args[1])?,
        )?
        .to_rfc3339()
        .into(),
        "diff" => {
            let difference = date(text(first)?, None, chrono_tz::UTC)?
                - date(text(&args[1])?, None, chrono_tz::UTC)?;
            let divisor = match args.get(2).map(text).transpose()?.unwrap_or("seconds") {
                "seconds" => 1000.0,
                "minutes" => 60_000.0,
                "hours" => 3_600_000.0,
                "days" => 86_400_000.0,
                _ => {
                    return Err(invalid(
                        "diff unit must be seconds, minutes, hours, or days",
                    ));
                }
            };
            finite(difference.num_milliseconds() as f64 / divisor)?
        }
        "toIso" => date(text(first)?, None, chrono_tz::UTC)?
            .to_rfc3339()
            .into(),
        "isEmpty" => match first {
            Value::Null => true,
            Value::String(s) => s.is_empty(),
            Value::Array(values) => values.is_empty(),
            Value::Object(values) => values.is_empty(),
            _ => false,
        }
        .into(),
        "isNumber" => first.is_number().into(),
        "toString" => to_text(first).into(),
        "toJson" => first.to_string().into(),
        "parseJson" => serde_json::from_str(text(first)?).map_err(|_| invalid("invalid JSON"))?,
        "uuid" => uuid::Uuid::new_v4().to_string().into(),
        _ => unreachable!("function arity already checked"),
    };
    value_size(&out)?;
    Ok(out)
}
