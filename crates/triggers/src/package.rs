use serde::{Deserialize, Serialize};

pub const CALL_KIND: &str = "core.callPackageEntry";

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub package: String,
    pub version: String,
    pub digest: String,
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub release: Release,
    pub entry: String,
}

impl Reference {
    pub fn from_config(config: &serde_json::Value) -> Result<Self, serde_json::Error> {
        serde_json::from_value(config["target"].clone())
    }
}
