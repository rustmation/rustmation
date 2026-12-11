use crate::{Error, ExternalFields, SecretFields};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Field {
    pub name: &'static str,
    pub label: &'static str,
    pub secret: bool,
    pub required: bool,
}

const fn field(name: &'static str, label: &'static str, secret: bool, required: bool) -> Field {
    Field {
        name,
        label,
        secret,
        required,
    }
}

const ORIGIN: Field = field("origin", "Allowed origin", false, true);
const TEST_PATH: Field = field("testPath", "Test endpoint path (optional)", false, false);
const CLIENT_ID: Field = field("clientId", "Client ID", false, true);
const CLIENT_SECRET: Field = field("clientSecret", "Client secret", true, true);
const TOKEN_URL: Field = field("tokenUrl", "Token URL", false, true);
const SCOPE: Field = field("scope", "Scopes", false, false);
const API_KEY: Field = field("apiKey", "API key", true, true);
const MODEL: Field = field("model", "Default model", false, false);
const BASE_URL: Field = field("baseUrl", "Base URL", false, false);
const INPUT_RATE: Field = field(
    "inputPricePerMillion",
    "USD per million input tokens",
    false,
    false,
);
const OUTPUT_RATE: Field = field(
    "outputPricePerMillion",
    "USD per million output tokens",
    false,
    false,
);
pub const OPPER_API: &str = "opperApi";
pub const OPENROUTER_API: &str = "openRouterApi";
const HOST: Field = field("host", "Host", false, true);
const PORT: Field = field("port", "Port", false, false);
const USERNAME: Field = field("username", "Username", false, true);
const PASSWORD: Field = field("password", "Password", true, true);

pub const MQTT_PROTOCOL_VERSION: &str = "protocolVersion";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MqttVersion {
    V31,
    V311,
    V5,
}

impl MqttVersion {
    pub fn parse(value: Option<&str>) -> Result<Self, Error> {
        match value {
            Some("3.1") => Ok(Self::V31),
            None | Some("3.1.1") => Ok(Self::V311),
            Some("5.0") => Ok(Self::V5),
            Some(_) => Err(Error::InvalidMqttVersion),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::V31 => "3.1",
            Self::V311 => "3.1.1",
            Self::V5 => "5.0",
        }
    }
}

pub struct CredentialType {
    pub id: &'static str,
    pub label: &'static str,
    pub fields: &'static [Field],
}

pub const TYPES: &[CredentialType] = &[
    CredentialType {
        id: "webhookBearer",
        label: "Webhook Bearer",
        fields: &[field("token", "Bearer token", true, true)],
    },
    CredentialType {
        id: "webhookBasic",
        label: "Webhook Basic",
        fields: &[USERNAME, PASSWORD],
    },
    CredentialType {
        id: "webhookHeader",
        label: "Webhook Header",
        fields: &[
            field("header", "Header name", false, true),
            field("value", "Header value", true, true),
        ],
    },
    CredentialType {
        id: "httpBearer",
        label: "HTTP Bearer",
        fields: &[
            ORIGIN,
            field("token", "Bearer token", true, true),
            TEST_PATH,
        ],
    },
    CredentialType {
        id: "httpBasic",
        label: "HTTP Basic",
        fields: &[ORIGIN, USERNAME, PASSWORD, TEST_PATH],
    },
    CredentialType {
        id: "httpHeader",
        label: "HTTP Header",
        fields: &[
            ORIGIN,
            field("header", "Header name", false, true),
            field("value", "Header value", true, true),
            TEST_PATH,
        ],
    },
    CredentialType {
        id: "httpQueryKey",
        label: "HTTP Query Key",
        fields: &[
            ORIGIN,
            field("parameter", "Parameter name", false, true),
            field("value", "Parameter value", true, true),
            TEST_PATH,
        ],
    },
    CredentialType {
        id: "oauth2ClientCredentials",
        label: "OAuth 2 Client Credentials",
        fields: &[
            ORIGIN,
            CLIENT_ID,
            CLIENT_SECRET,
            TOKEN_URL,
            SCOPE,
            TEST_PATH,
        ],
    },
    CredentialType {
        id: "oauth2AuthorizationCode",
        label: "OAuth 2 Authorization Code",
        fields: &[
            ORIGIN,
            CLIENT_ID,
            CLIENT_SECRET,
            TOKEN_URL,
            SCOPE,
            field("authorizationUrl", "Authorization URL", false, true),
            TEST_PATH,
        ],
    },
    CredentialType {
        id: "anthropicApi",
        label: "Anthropic API",
        fields: &[API_KEY, BASE_URL, MODEL, INPUT_RATE, OUTPUT_RATE],
    },
    CredentialType {
        id: "openAiApi",
        label: "OpenAI-compatible API",
        fields: &[API_KEY, BASE_URL, MODEL, INPUT_RATE, OUTPUT_RATE],
    },
    CredentialType {
        id: OPPER_API,
        label: "Opper AI",
        fields: &[API_KEY, MODEL, INPUT_RATE, OUTPUT_RATE],
    },
    CredentialType {
        id: OPENROUTER_API,
        label: "OpenRouter",
        fields: &[API_KEY, MODEL, INPUT_RATE, OUTPUT_RATE],
    },
    CredentialType {
        id: "ollama",
        label: "Ollama",
        fields: &[
            field("baseUrl", "Base URL", false, true),
            field("apiKey", "API key", true, false),
            MODEL,
            INPUT_RATE,
            OUTPUT_RATE,
        ],
    },
    CredentialType {
        id: "mcpServer",
        label: "MCP Server",
        fields: &[
            field("baseUrl", "Streamable HTTP URL", false, true),
            field("token", "Bearer token", true, false),
        ],
    },
    CredentialType {
        id: "smtp",
        label: "SMTP",
        fields: &[
            HOST,
            PORT,
            USERNAME,
            PASSWORD,
            field("tls", "TLS (starttls or implicit)", false, false),
        ],
    },
    CredentialType {
        id: "postgres",
        label: "PostgreSQL",
        fields: &[
            HOST,
            PORT,
            USERNAME,
            PASSWORD,
            field("database", "Database", false, true),
            field("tls", "TLS (verify-full or disable)", false, false),
        ],
    },
    CredentialType {
        id: "mysql",
        label: "MySQL",
        fields: &[
            HOST,
            PORT,
            USERNAME,
            PASSWORD,
            field("database", "Database", false, true),
            field("tls", "TLS (verify-full or disable)", false, false),
        ],
    },
    CredentialType {
        id: "redis",
        label: "Redis / Valkey",
        fields: &[
            HOST,
            PORT,
            field("username", "Username", false, false),
            field("password", "Password", true, false),
            field("database", "Database index", false, false),
            field("tls", "TLS (verify-full or disable)", false, false),
        ],
    },
    CredentialType {
        id: "telegramBot",
        label: "Telegram Bot",
        fields: &[ORIGIN, field("token", "Bot token", true, true)],
    },
    CredentialType {
        id: "s3",
        label: "S3-compatible storage",
        fields: &[
            field("baseUrl", "S3 endpoint URL", false, true),
            field("bucket", "Bucket", false, true),
            field("region", "Region", false, true),
            field("accessKeyId", "Access key ID", true, true),
            field("secretAccessKey", "Secret access key", true, true),
            field("sessionToken", "Session token", true, false),
        ],
    },
    CredentialType {
        id: "sftp",
        label: "SFTP",
        fields: &[
            HOST,
            PORT,
            USERNAME,
            PASSWORD,
            field(
                "fingerprint",
                "SSH host key SHA256 fingerprint",
                false,
                false,
            ),
        ],
    },
    CredentialType {
        id: "imap",
        label: "IMAP",
        fields: &[HOST, PORT, USERNAME, PASSWORD],
    },
    CredentialType {
        id: "kafka",
        label: "Kafka",
        fields: &[
            HOST,
            PORT,
            field("username", "Username", false, false),
            field("password", "Password", true, false),
            field("tls", "TLS (verify-full or disable)", false, false),
        ],
    },
    CredentialType {
        id: "mqtt",
        label: "MQTT",
        fields: &[
            HOST,
            PORT,
            field(MQTT_PROTOCOL_VERSION, "Protocol version", false, false),
            field("username", "Username", false, false),
            field("password", "Password", true, false),
            field("tls", "TLS (verify-full or disable)", false, false),
        ],
    },
];

pub fn by_id(id: &str) -> Option<&'static CredentialType> {
    TYPES.iter().find(|ty| ty.id == id)
}

impl CredentialType {
    pub fn inbound_secret(&self) -> Option<&'static str> {
        match self.id {
            "webhookBearer" => Some("token"),
            "webhookBasic" => Some("password"),
            "webhookHeader" => Some("value"),
            _ => None,
        }
    }

    pub fn allows_external_fields(&self) -> bool {
        self.inbound_secret().is_none()
    }

    pub fn testable(&self) -> bool {
        self.id.starts_with("http")
            || self.id.starts_with("oauth2")
            || matches!(
                self.id,
                "smtp"
                    | "postgres"
                    | "mysql"
                    | "redis"
                    | "telegramBot"
                    | "s3"
                    | "sftp"
                    | "imap"
                    | "kafka"
                    | "mqtt"
            )
    }

    /// Validate and separate the public metadata from material to seal. Secret
    /// values are never included in an error or echoed by this boundary.
    pub fn split(
        &self,
        fields: BTreeMap<String, String>,
        creating: bool,
    ) -> Result<(BTreeMap<String, String>, SecretFields), Error> {
        self.split_with_external(fields, creating, &ExternalFields::new())
    }

    pub fn split_with_external(
        &self,
        fields: BTreeMap<String, String>,
        creating: bool,
        external: &ExternalFields,
    ) -> Result<(BTreeMap<String, String>, SecretFields), Error> {
        if !external.is_empty() && !self.allows_external_fields() {
            return Err(Error::InvalidExternalField);
        }
        for (name, alias) in external {
            if !self
                .fields
                .iter()
                .any(|field| field.secret && field.name == name)
                || alias.is_empty()
                || alias.len() > 100
                || !alias
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            {
                return Err(Error::InvalidExternalField);
            }
        }
        let mut public = BTreeMap::new();
        let mut secrets = SecretFields::default();
        let fields: Vec<_> = fields
            .into_iter()
            .map(|(name, value)| (name, zeroize::Zeroizing::new(value)))
            .collect();
        for (name, value) in fields {
            let field = self
                .fields
                .iter()
                .find(|field| field.name == name)
                .ok_or(Error::UnknownField)?;
            if value.len() > 16 * 1024 {
                return Err(Error::FieldTooLong(field.name));
            }
            if field.secret {
                if !value.is_empty() {
                    if external.contains_key(field.name) {
                        return Err(Error::DuplicateSecretSource(field.name));
                    }
                    secrets.insert(name, value.as_str());
                }
            } else if field.required && value.trim().is_empty() {
                return Err(Error::RequiredField(field.name));
            } else {
                let value = value.trim();
                if field.name == MQTT_PROTOCOL_VERSION {
                    MqttVersion::parse(Some(value))?;
                }
                if !value.is_empty() {
                    match field.name {
                        "origin" | "baseUrl" | "authorizationUrl" | "tokenUrl" => {
                            validate_url(field.name, value)?;
                        }
                        "testPath" => validate_test_path(value)?,
                        _ => {}
                    }
                }
                public.insert(name, value.to_owned());
            }
        }
        if creating {
            for field in self.fields.iter().filter(|field| field.required) {
                if !public.contains_key(field.name)
                    && secrets.get(field.name).is_none()
                    && !external.contains_key(field.name)
                {
                    return Err(Error::RequiredField(field.name));
                }
            }
        }
        Ok((public, secrets))
    }
}

pub fn validate_test_path(path: &str) -> Result<(), Error> {
    if !path.starts_with('/')
        || path.starts_with("//")
        || path.contains(['\\', '?', '#'])
        || path.chars().any(char::is_control)
    {
        return Err(Error::InvalidTestPath);
    }
    Ok(())
}

fn validate_url(field: &'static str, text: &str) -> Result<(), Error> {
    let url = url::Url::parse(text).map_err(|_| Error::InvalidUrl(field))?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(Error::InvalidUrl(field));
    }
    if field == "origin" && (url.path() != "/" || url.query().is_some() || url.fragment().is_some())
    {
        return Err(Error::InvalidOrigin);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mqtt_protocol_version_is_optional_public_metadata_with_closed_values() {
        let kind = by_id("mqtt").unwrap();
        let (public, _) = kind.split(BTreeMap::new(), false).unwrap();
        assert!(
            MqttVersion::parse(public.get(MQTT_PROTOCOL_VERSION).map(String::as_str))
                .is_ok_and(|version| version == MqttVersion::V311)
        );
        for version in ["3.1", "3.1.1", "5.0"] {
            let (public, secrets) = kind
                .split(
                    BTreeMap::from([(MQTT_PROTOCOL_VERSION.into(), version.into())]),
                    false,
                )
                .unwrap();
            assert_eq!(public[MQTT_PROTOCOL_VERSION], version);
            assert!(secrets.get(MQTT_PROTOCOL_VERSION).is_none());
        }
        for version in ["", "3.11", "5", "auto"] {
            assert!(matches!(
                kind.split(
                    BTreeMap::from([(MQTT_PROTOCOL_VERSION.into(), version.into())]),
                    false
                ),
                Err(Error::InvalidMqttVersion)
            ));
        }
    }

    #[test]
    fn http_test_path_must_be_a_path_on_the_credential_origin() {
        let kind = by_id("httpBearer").unwrap();
        for path in [
            "https://other.invalid/me",
            "//other.invalid/me",
            "/\\other.invalid",
            "/me?secret=value",
            "/me#fragment",
        ] {
            assert!(matches!(
                kind.split(BTreeMap::from([("testPath".into(), path.into())]), false),
                Err(Error::InvalidTestPath)
            ));
        }
        let (public, _) = kind
            .split(
                BTreeMap::from([("testPath".into(), "/api/v1/me".into())]),
                false,
            )
            .unwrap();
        assert_eq!(public["testPath"], "/api/v1/me");
    }
}
