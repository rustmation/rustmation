use std::net::{Ipv4Addr, Ipv6Addr};
use std::ops::RangeInclusive;

use chrono::{DateTime, Datelike, NaiveDate, SecondsFormat};
use fake::{
    Fake,
    faker::{
        address::en as address, company::en as company, currency::en as currency,
        internet::en as internet, job::en as job, lorem::en as lorem, name::en as name,
    },
};
use rand::{RngExt, rngs::ChaCha12Rng, seq::IndexedRandom};
use serde_json::{Map, Value, json};

const DOMAINS: [&str; 3] = ["example.com", "example.net", "example.org"];
const ALPHANUMERIC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
const PRODUCT_ADJECTIVES: [&str; 8] = [
    "Classic",
    "Compact",
    "Everyday",
    "Folding",
    "Lightweight",
    "Mini",
    "Portable",
    "Travel",
];
const PRODUCT_NOUNS: [&str; 8] = [
    "Backpack",
    "Desk Lamp",
    "Notebook",
    "Organizer",
    "Pouch",
    "Stand",
    "Storage Box",
    "Travel Mug",
];

type Sample = fn(&mut ChaCha12Rng) -> Value;

#[derive(Clone, Copy)]
enum Source {
    Fixed(Sample),
    Money,
    Integer,
    Decimal,
    Choice,
    Date,
    DateTime,
    Sentence,
}

struct Entry(&'static str, &'static str, Source);

use Source::Fixed;

const CATALOG: &[(&str, &[Entry])] = &[
    (
        "People & work",
        &[
            Entry(
                "firstName",
                "First name",
                Fixed(|rng| text(name::FirstName(), rng)),
            ),
            Entry(
                "lastName",
                "Last name",
                Fixed(|rng| text(name::LastName(), rng)),
            ),
            Entry(
                "fullName",
                "Full name",
                Fixed(|rng| text(name::Name(), rng)),
            ),
            Entry(
                "username",
                "Username",
                Fixed(|rng| text(internet::Username(), rng)),
            ),
            Entry(
                "email",
                "Email",
                Fixed(|rng| json!(format!("user-{:08x}@example.com", rng.random::<u32>()))),
            ),
            Entry(
                "phoneNumber",
                "Phone number",
                Fixed(|rng| json!(format!("+120255501{:02}", rng.random_range(0..100)))),
            ),
            Entry(
                "company",
                "Company name",
                Fixed(|rng| text(company::CompanyName(), rng)),
            ),
            Entry(
                "jobTitle",
                "Job title",
                Fixed(|rng| text(job::Title(), rng)),
            ),
        ],
    ),
    (
        "Locations",
        &[
            Entry(
                "streetAddress",
                "Street address",
                Fixed(|rng| {
                    let number: String = address::BuildingNumber().fake_with_rng(rng);
                    let street: String = address::StreetName().fake_with_rng(rng);
                    json!(format!("{number} {street}"))
                }),
            ),
            Entry("city", "City", Fixed(|rng| text(address::CityName(), rng))),
            Entry(
                "state",
                "State",
                Fixed(|rng| text(address::StateName(), rng)),
            ),
            Entry(
                "postalCode",
                "Postal code",
                Fixed(|rng| json!(format!("{:05}", rng.random_range(0..100_000)))),
            ),
            Entry(
                "country",
                "Country",
                Fixed(|rng| text(address::CountryName(), rng)),
            ),
            Entry(
                "countryCode",
                "Country code",
                Fixed(|rng| text(address::CountryCode(), rng)),
            ),
            Entry(
                "latitude",
                "Latitude",
                Fixed(|rng| json!(rng.random_range(-90.0_f64..=90.0))),
            ),
            Entry(
                "longitude",
                "Longitude",
                Fixed(|rng| json!(rng.random_range(-180.0_f64..=180.0))),
            ),
        ],
    ),
    (
        "Commerce",
        &[
            Entry(
                "productName",
                "Product name",
                Fixed(|rng| {
                    let adjective =
                        PRODUCT_ADJECTIVES[rng.random_range(0..PRODUCT_ADJECTIVES.len())];
                    let noun = PRODUCT_NOUNS[rng.random_range(0..PRODUCT_NOUNS.len())];
                    json!(format!("{adjective} {noun}"))
                }),
            ),
            Entry(
                "sku",
                "SKU",
                Fixed(|rng| {
                    let mut sku = String::from("SKU-");
                    sku.extend((0..8).map(|_| {
                        char::from(ALPHANUMERIC[rng.random_range(0..ALPHANUMERIC.len())])
                    }));
                    json!(sku)
                }),
            ),
            Entry(
                "currencyCode",
                "Currency code",
                Fixed(|rng| text(currency::CurrencyCode(), rng)),
            ),
            Entry("money", "Money", Source::Money),
        ],
    ),
    (
        "Web & IDs",
        &[
            Entry(
                "domain",
                "Domain",
                Fixed(|rng| json!(DOMAINS[rng.random_range(0..DOMAINS.len())])),
            ),
            Entry(
                "url",
                "URL",
                Fixed(|rng| {
                    let domain = DOMAINS[rng.random_range(0..DOMAINS.len())];
                    json!(format!(
                        "https://{domain}/sample/{:08x}",
                        rng.random::<u32>()
                    ))
                }),
            ),
            Entry(
                "ipv4",
                "IPv4 address",
                Fixed(|rng| {
                    let [a, b, c] =
                        [[192, 0, 2], [198, 51, 100], [203, 0, 113]][rng.random_range(0..3)];
                    json!(Ipv4Addr::new(a, b, c, rng.random_range(1..=254)).to_string())
                }),
            ),
            Entry(
                "ipv6",
                "IPv6 address",
                Fixed(|rng| {
                    json!(
                        Ipv6Addr::from((0x2001_0db8_u128 << 96) | (rng.random::<u128>() >> 32))
                            .to_string()
                    )
                }),
            ),
            Entry(
                "uuid",
                "UUID v4",
                Fixed(|rng| json!(uuid::Builder::from_random_bytes(rng.random()).into_uuid())),
            ),
            Entry(
                "hexColor",
                "Hex color",
                Fixed(|rng| json!(format!("#{:06x}", rng.random_range(0..=0xff_ffff_u32)))),
            ),
        ],
    ),
    (
        "Values",
        &[
            Entry("integer", "Integer", Source::Integer),
            Entry("decimal", "Decimal", Source::Decimal),
            Entry(
                "boolean",
                "Boolean",
                Fixed(|rng| json!(rng.random::<bool>())),
            ),
            Entry("choice", "Choice", Source::Choice),
        ],
    ),
    (
        "Date & time",
        &[
            Entry("date", "Date", Source::Date),
            Entry("dateTime", "Date and time (UTC)", Source::DateTime),
        ],
    ),
    (
        "Text",
        &[
            Entry("word", "Word", Fixed(|rng| text(lorem::Word(), rng))),
            Entry("sentence", "Sentence", Source::Sentence),
        ],
    ),
];

fn text<T>(source: T, rng: &mut ChaCha12Rng) -> Value
where
    String: fake::Dummy<T>,
{
    Value::String(source.fake_with_rng(rng))
}

#[derive(Clone, Copy)]
enum ParameterValue {
    Integer(i32),
    Text(&'static str),
    Choices,
}

struct Parameter {
    name: &'static str,
    label: &'static str,
    value: ParameterValue,
}

impl Parameter {
    const fn integer(name: &'static str, label: &'static str, default: i32) -> Self {
        Self {
            name,
            label,
            value: ParameterValue::Integer(default),
        }
    }

    const fn text(name: &'static str, label: &'static str, default: &'static str) -> Self {
        Self {
            name,
            label,
            value: ParameterValue::Text(default),
        }
    }

    fn default_value(&self) -> Option<Value> {
        match self.value {
            ParameterValue::Integer(value) => Some(value.into()),
            ParameterValue::Text(value) => Some(value.into()),
            ParameterValue::Choices => None,
        }
    }

    fn schema(&self) -> Value {
        let kind = match self.value {
            ParameterValue::Integer(_) => "number",
            ParameterValue::Text(_) => "string",
            ParameterValue::Choices => "choices",
        };
        let mut field = json!({ "name": self.name, "label": self.label, "type": kind });
        if let Some(value) = self.default_value() {
            field["default"] = value;
        } else {
            field["required"] = json!(true);
        }
        field
    }
}

impl Source {
    fn parameters(self) -> &'static [Parameter] {
        match self {
            Self::Fixed(_) => &[],
            Self::Money => {
                const {
                    &[
                        Parameter::integer("minMinor", "Minimum (minor units)", 100),
                        Parameter::integer("maxMinor", "Maximum (minor units)", 10_000),
                        Parameter::text("currency", "Currency", "USD"),
                    ]
                }
            }
            Self::Integer => {
                const {
                    &[
                        Parameter::integer("min", "Minimum", 0),
                        Parameter::integer("max", "Maximum", 100),
                    ]
                }
            }
            Self::Decimal => {
                const {
                    &[
                        Parameter::text("min", "Minimum", "0"),
                        Parameter::text("max", "Maximum", "100"),
                        Parameter::integer("scale", "Decimal places (0–6)", 2),
                    ]
                }
            }
            Self::Choice => &[Parameter {
                name: "options",
                label: "Options (JSON array)",
                value: ParameterValue::Choices,
            }],
            Self::Date => {
                const {
                    &[
                        Parameter::text("from", "From (YYYY-MM-DD)", "2000-01-01"),
                        Parameter::text("to", "To (YYYY-MM-DD)", "2020-12-31"),
                    ]
                }
            }
            Self::DateTime => {
                const {
                    &[
                        Parameter::text("from", "From (UTC)", "2000-01-01T00:00:00Z"),
                        Parameter::text("to", "To (UTC)", "2020-12-31T23:59:59Z"),
                    ]
                }
            }
            Self::Sentence => const { &[Parameter::integer("words", "Words (1–40)", 8)] },
        }
    }
}

pub(super) fn catalog() -> Vec<Value> {
    CATALOG
        .iter()
        .flat_map(|(category, entries)| {
            entries.iter().map(move |Entry(id, label, source)| {
            let parameters: Vec<_> = source.parameters().iter().map(Parameter::schema).collect();
            json!({ "value": id, "label": label, "category": category, "parameters": parameters })
        })
        })
        .collect()
}

pub(super) enum Generator {
    Fixed(Sample),
    Money {
        amount: RangeInclusive<i32>,
        currency: String,
    },
    Integer(RangeInclusive<i32>),
    Decimal {
        steps: RangeInclusive<i32>,
        factor: f64,
    },
    Choice(Vec<Value>),
    Date(RangeInclusive<i32>),
    DateTime(RangeInclusive<i64>),
    Sentence(usize),
}

pub(super) fn compile(id: &str, mut options: Map<String, Value>) -> Result<Generator, String> {
    let source = CATALOG
        .iter()
        .flat_map(|(_, entries)| entries.iter())
        .find_map(|Entry(value, _, source)| (*value == id).then_some(*source))
        .ok_or_else(|| format!("unknown generator `{id}`"))?;
    let parameters = source.parameters();
    if let Some(name) = options
        .keys()
        .find(|name| !parameters.iter().any(|field| field.name == *name))
    {
        return Err(format!("`{id}` does not accept option `{name}`"));
    }
    for parameter in parameters {
        if !options.contains_key(parameter.name)
            && let Some(value) = parameter.default_value()
        {
            options.insert(parameter.name.into(), value);
        }
    }

    let integer = |name: &str| {
        options
            .get(name)
            .and_then(Value::as_i64)
            .and_then(|value| i32::try_from(value).ok())
            .ok_or_else(|| format!("`{name}` must be a signed 32-bit integer"))
    };
    let string = |name: &str| {
        options
            .get(name)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("`{name}` must be a string"))
    };
    Ok(match source {
        Source::Fixed(sample) => Generator::Fixed(sample),
        Source::Money => {
            let currency = string("currency")?;
            if currency.len() != 3 || !currency.bytes().all(|byte| byte.is_ascii_uppercase()) {
                return Err("`currency` must be a three-letter uppercase code".into());
            }
            Generator::Money {
                amount: range(
                    integer("minMinor")?,
                    integer("maxMinor")?,
                    "minMinor",
                    "maxMinor",
                )?,
                currency: currency.to_owned(),
            }
        }
        Source::Integer => {
            Generator::Integer(range(integer("min")?, integer("max")?, "min", "max")?)
        }
        Source::Decimal => {
            let scale = integer("scale")?;
            if !(0..=6).contains(&scale) {
                return Err("`scale` must be an integer from 0 to 6".into());
            }
            let bound = |name: &str| {
                scaled_decimal(string(name)?, scale as usize)
                    .ok_or_else(|| format!("`{name}` must be a decimal string exact at scale {scale} within signed 32-bit scaled bounds"))
            };
            Generator::Decimal {
                steps: range(bound("min")?, bound("max")?, "min", "max")?,
                factor: f64::from(10_i32.pow(scale as u32)),
            }
        }
        Source::Choice => match options.remove("options") {
            Some(Value::Array(values))
                if (1..=100).contains(&values.len()) && values.iter().all(valid_choice) =>
            {
                Generator::Choice(values)
            }
            _ => return Err(
                "`options` must contain 1–100 JSON scalar values (strings at most 256 UTF-8 bytes)"
                    .into(),
            ),
        },
        Source::Date => {
            let bound = |name: &str| {
                let value = string(name)?;
                NaiveDate::parse_from_str(value, "%Y-%m-%d")
                    .ok()
                    .filter(|date| {
                        value.len() == 10 && date.format("%Y-%m-%d").to_string() == value
                    })
                    .map(|date| date.num_days_from_ce())
                    .ok_or_else(|| format!("`{name}` must be a date in YYYY-MM-DD format"))
            };
            Generator::Date(range(bound("from")?, bound("to")?, "from", "to")?)
        }
        Source::DateTime => {
            let bound = |name: &str| {
                let value = string(name)?;
                DateTime::parse_from_rfc3339(value)
                    .ok()
                    .map(|time| time.to_utc())
                    .filter(|time| {
                        value.len() == 20
                            && time.timestamp_subsec_nanos() == 0
                            && time.to_rfc3339_opts(SecondsFormat::Secs, true) == value
                    })
                    .map(|time| time.timestamp())
                    .ok_or_else(|| {
                        format!("`{name}` must be a UTC timestamp in YYYY-MM-DDTHH:MM:SSZ format")
                    })
            };
            Generator::DateTime(range(bound("from")?, bound("to")?, "from", "to")?)
        }
        Source::Sentence => {
            let words = integer("words")?;
            if !(1..=40).contains(&words) {
                return Err("`words` must be an integer from 1 to 40".into());
            }
            Generator::Sentence(words as usize)
        }
    })
}

fn range<T: Ord>(
    min: T,
    max: T,
    min_name: &str,
    max_name: &str,
) -> Result<RangeInclusive<T>, String> {
    if min > max {
        return Err(format!("`{min_name}` must be at most `{max_name}`"));
    }
    Ok(min..=max)
}

fn valid_choice(value: &Value) -> bool {
    match value {
        Value::Array(_) | Value::Object(_) => false,
        Value::String(value) => value.len() <= 256,
        _ => true,
    }
}

fn scaled_decimal(value: &str, scale: usize) -> Option<i32> {
    let unsigned = value.strip_prefix('-').unwrap_or(value);
    let (whole, fraction) = match unsigned.split_once('.') {
        Some((_, "")) => return None,
        Some(parts) => parts,
        None => (unsigned, ""),
    };
    let fraction = fraction.trim_end_matches('0');
    if whole.is_empty()
        || fraction.len() > scale
        || !whole.bytes().all(|digit| digit.is_ascii_digit())
        || !fraction.bytes().all(|digit| digit.is_ascii_digit())
    {
        return None;
    }
    let sign = if value.starts_with('-') { "-" } else { "" };
    format!(
        "{sign}{whole}{fraction}{:0>width$}",
        "",
        width = scale - fraction.len()
    )
    .parse()
    .ok()
}

impl Generator {
    pub(super) fn generate(&self, rng: &mut ChaCha12Rng) -> Value {
        match self {
            Self::Fixed(sample) => sample(rng),
            Self::Money { amount, currency } => json!({
                "amountMinor": rng.random_range(amount.clone()),
                "currency": currency,
            }),
            Self::Integer(range) => json!(rng.random_range(range.clone())),
            Self::Decimal { steps, factor } => {
                json!(f64::from(rng.random_range(steps.clone())) / factor)
            }
            Self::Choice(options) => options
                .choose(rng)
                .expect("validated nonempty options")
                .clone(),
            Self::Date(range) => json!(
                NaiveDate::from_num_days_from_ce_opt(rng.random_range(range.clone()))
                    .expect("days between validated dates")
                    .format("%Y-%m-%d")
                    .to_string()
            ),
            Self::DateTime(range) => json!(
                DateTime::from_timestamp(rng.random_range(range.clone()), 0)
                    .expect("seconds between validated timestamps")
                    .to_rfc3339_opts(SecondsFormat::Secs, true)
            ),
            Self::Sentence(words) => text(lorem::Sentence(*words..*words + 1), rng),
        }
    }
}
