use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use std::fmt;
use std::str::FromStr;

pub type Uuid = String;
pub type JsonObject = Map<String, Value>;

/// Deserialize an optional field that must be absent rather than explicitly `null`.
///
/// Absence is the only spelling of "no value" for typed contract optionals, so an explicit
/// `null` fails instead of silently becoming `None`.
pub fn deserialize_present<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

/// Raised when a numeric contract value violates its shared boundary rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContractValueError {
    reason: &'static str,
}

impl ContractValueError {
    pub fn new(reason: &'static str) -> Self {
        Self { reason }
    }

    pub fn reason(&self) -> &'static str {
        self.reason
    }
}

impl fmt::Display for ContractValueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.reason)
    }
}

impl std::error::Error for ContractValueError {}

/// True when `value` is a finite number inside the closed unit interval `[0, 1]`.
pub fn is_unit_interval_number(value: f64) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

/// True when `value` is a valid contract confidence: a finite number in `[0, 1]`.
pub fn is_confidence(value: f64) -> bool {
    is_unit_interval_number(value)
}

/// Return `value` when it is a valid confidence, otherwise a typed boundary error.
pub fn assert_confidence(value: f64) -> Result<f64, ContractValueError> {
    if is_confidence(value) {
        Ok(value)
    } else {
        Err(ContractValueError::new(
            "expected a finite number in [0, 1]",
        ))
    }
}

/// Return `value` when it is a finite number in `[0, 1]`, otherwise a typed boundary error.
pub fn assert_unit_interval_number(value: f64) -> Result<f64, ContractValueError> {
    if is_unit_interval_number(value) {
        Ok(value)
    } else {
        Err(ContractValueError::new(
            "expected a finite number in [0, 1]",
        ))
    }
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JsonSchemaType {
    Object,
    Array,
    String,
    Number,
    Integer,
    Boolean,
    Null,
}

/// A tool input/output schema.
///
/// A schema is either a primitive type declaration or a local reference to a typed contract
/// definition (`#/definitions/<Name>`), so a catalog never has to degrade a typed request or
/// result into an anonymous object. Remote and network references are rejected.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonSchema {
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub schema_type: Option<JsonSchemaType>,
    #[serde(rename = "$ref", default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(flatten)]
    pub extra: JsonObject,
}

impl JsonSchema {
    /// Schema for a local contract definition reference.
    pub fn local_reference(definition: &str) -> Result<Self, ContractValueError> {
        let schema = Self {
            schema_type: None,
            reference: Some(format!("#/definitions/{definition}")),
            description: None,
            extra: JsonObject::new(),
        };
        schema.validate()?;
        Ok(schema)
    }

    /// Schema for a bare primitive type.
    pub fn of_type(schema_type: JsonSchemaType) -> Self {
        Self {
            schema_type: Some(schema_type),
            reference: None,
            description: None,
            extra: JsonObject::new(),
        }
    }

    /// Require a declared type or a local definition reference and reject remote references.
    pub fn validate(&self) -> Result<(), ContractValueError> {
        if let Some(reference) = &self.reference {
            let name = reference.strip_prefix("#/definitions/").ok_or_else(|| {
                ContractValueError::new("only local definition references are allowed")
            })?;
            let mut chars = name.chars();
            let valid = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
            if !valid {
                return Err(ContractValueError::new("invalid definition reference name"));
            }
            return Ok(());
        }
        if self.schema_type.is_some() {
            return Ok(());
        }
        Err(ContractValueError::new(
            "a schema requires a type or a local definition reference",
        ))
    }
}
