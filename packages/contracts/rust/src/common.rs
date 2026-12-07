use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fmt;
use std::str::FromStr;

pub type Uuid = String;
pub type JsonObject = Map<String, Value>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseI64MicrosError;

impl fmt::Display for ParseI64MicrosError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid canonical signed i64 microsecond value")
    }
}

impl std::error::Error for ParseI64MicrosError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct I64Micros(String);

impl<'de> Deserialize<'de> for I64Micros {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        value.parse().map_err(serde::de::Error::custom)
    }
}

impl I64Micros {
    pub fn as_i64(&self) -> i64 {
        self.0
            .parse()
            .expect("I64Micros is validated at construction")
    }

    pub fn from_i64(value: i64) -> Self {
        Self(value.to_string())
    }
}

impl FromStr for I64Micros {
    type Err = ParseI64MicrosError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let parsed: i64 = value.parse().map_err(|_| ParseI64MicrosError)?;
        if parsed.to_string() != value {
            return Err(ParseI64MicrosError);
        }
        Ok(Self(value.to_string()))
    }
}

impl fmt::Display for I64Micros {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rational {
    pub numerator: i64,
    pub denominator: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AspectRatio {
    #[serde(rename = "16:9")]
    Landscape,
    #[serde(rename = "9:16")]
    Portrait,
    #[serde(rename = "1:1")]
    Square,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonSchema {
    #[serde(rename = "type")]
    pub schema_type: String,
    #[serde(flatten)]
    pub extra: JsonObject,
}
