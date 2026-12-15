//! Validator for the approved draft-07 vocabulary. No network or remote references.
use crate::{EditError, Result};
use regex::Regex;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::OnceLock;

pub struct Validator {
    root: Value,
    patterns: BTreeMap<String, Regex>,
}

#[derive(Clone, Copy)]
pub enum Contract {
    Project,
    Command,
    Rpc,
    Shot,
    Audit,
}
pub fn contract(kind: Contract) -> &'static Validator {
    static P: OnceLock<Validator> = OnceLock::new();
    static C: OnceLock<Validator> = OnceLock::new();
    static R: OnceLock<Validator> = OnceLock::new();
    static S: OnceLock<Validator> = OnceLock::new();
    static A: OnceLock<Validator> = OnceLock::new();
    let (slot, text) = match kind {
        Contract::Project => (
            &P,
            include_str!("../../../packages/contracts/schemas/project.schema.json"),
        ),
        Contract::Command => (
            &C,
            include_str!("../../../packages/contracts/schemas/command.schema.json"),
        ),
        Contract::Rpc => (
            &R,
            include_str!("../../../packages/contracts/schemas/rpc-mcp.schema.json"),
        ),
        Contract::Shot => (
            &S,
            include_str!("../../../packages/contracts/schemas/shot-library.schema.json"),
        ),
        Contract::Audit => (
            &A,
            include_str!("../../../packages/contracts/schemas/quality-audit.schema.json"),
        ),
    };
    slot.get_or_init(|| {
        Validator::new(serde_json::from_str(text).expect("compiled contract JSON"))
            .expect("approved schema patterns")
    })
}
fn is_uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}
fn is_datetime(s: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    let r = R.get_or_init(|| Regex::new(r"^(\d{4})-(\d{2})-(\d{2})[Tt](\d{2}):(\d{2}):(\d{2})(?:\.\d+)?(?:[Zz]|[+-](\d{2}):(\d{2}))$").unwrap());
    let Some(c) = r.captures(s) else {
        return false;
    };
    let n = |i| {
        c.get(i)
            .and_then(|m| m.as_str().parse::<u32>().ok())
            .unwrap_or(0)
    };
    let (y, m, d) = (n(1), n(2), n(3));
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) {
                29
            } else {
                28
            }
        }
        _ => 0,
    };
    d >= 1 && d <= days && n(4) < 24 && n(5) < 60 && n(6) <= 60 && n(7) < 24 && n(8) < 60
}

impl Validator {
    pub fn new(root: Value) -> Result<Self> {
        fn collect(v: &Value, patterns: &mut BTreeMap<String, Regex>) -> Result<()> {
            match v {
                Value::Object(map) => {
                    if let Some(p) = map.get("pattern").and_then(Value::as_str) {
                        if !p.starts_with("^(?!/") {
                            patterns.insert(
                                p.into(),
                                Regex::new(p).map_err(|e| {
                                    EditError::new("UNSUPPORTED", e.to_string(), "/pattern")
                                })?,
                            );
                        }
                    }
                    for child in map.values() {
                        collect(child, patterns)?;
                    }
                }
                Value::Array(items) => {
                    for child in items {
                        collect(child, patterns)?;
                    }
                }
                _ => {}
            }
            Ok(())
        }
        let mut patterns = BTreeMap::new();
        collect(&root, &mut patterns)?;
        Ok(Self { root, patterns })
    }
    pub fn validate(&self, value: &Value) -> Result<()> {
        self.check(&self.root, value, "", 0)
    }
    pub fn definition(&self, name: &str, value: &Value) -> Result<()> {
        let s = self
            .root
            .pointer(&format!("/definitions/{name}"))
            .ok_or_else(|| EditError::new("INTERNAL", "missing approved definition", name))?;
        self.check(s, value, "", 0)
    }
    fn check(&self, s: &Value, v: &Value, path: &str, depth: usize) -> Result<()> {
        let bad = |m: &str| EditError::new("VALIDATION_FAILED", m, path);
        if depth > 128 {
            return Err(bad("schema nesting limit"));
        }
        if s == &Value::Bool(true) {
            return Ok(());
        }
        if s == &Value::Bool(false) {
            return Err(bad("disallowed value"));
        }
        if let Some(r) = s["$ref"].as_str() {
            let target = r
                .strip_prefix('#')
                .and_then(|p| self.root.pointer(p))
                .ok_or_else(|| bad("only local schema references are supported"))?;
            return self.check(target, v, path, depth + 1);
        }
        for (key, exactly_one) in [("oneOf", true), ("anyOf", false)] {
            if let Some(items) = s[key].as_array() {
                let hits = items
                    .iter()
                    .filter(|child| self.check(child, v, path, depth + 1).is_ok())
                    .count();
                if hits == 0 || (exactly_one && hits != 1) {
                    return Err(bad("schema alternatives do not match uniquely"));
                }
            }
        }
        if let Some(items) = s["allOf"].as_array() {
            for child in items {
                self.check(child, v, path, depth + 1)?;
            }
        }
        // `not` and `if`/`then`/`else` are applicators: they never change the reported
        // path, and a failed branch reports the original path of the tested value.
        if let Some(spec) = s.get("not") {
            if self.check(spec, v, path, depth + 1).is_ok() {
                return Err(bad("not schema matched"));
            }
        }
        if let Some(cond) = s.get("if") {
            // Short circuit: only the selected branch runs, so an optional `then` carrying
            // `required` cannot reject the values its `if` did not select.
            let branch = if self.check(cond, v, path, depth + 1).is_ok() {
                "then"
            } else {
                "else"
            };
            if let Some(spec) = s.get(branch) {
                self.check(spec, v, path, depth + 1)?;
            }
        }
        if let Some(c) = s.get("const") {
            if v != c {
                return Err(bad("const mismatch"));
            }
        }
        if let Some(values) = s["enum"].as_array() {
            if !values.contains(v) {
                return Err(bad("enum mismatch"));
            }
        }
        if let Some(t) = s["type"].as_str() {
            let valid = match t {
                "object" => v.is_object(),
                "array" => v.is_array(),
                "string" => v.is_string(),
                "integer" => v.as_i64().is_some() || v.as_u64().is_some(),
                "number" => v.is_number(),
                "boolean" => v.is_boolean(),
                "null" => v.is_null(),
                _ => false,
            };
            if !valid {
                return Err(bad("type mismatch"));
            }
        }
        if let Some(n) = v.as_f64() {
            for (key, valid) in [
                ("minimum", s["minimum"].as_f64().map_or(true, |x| n >= x)),
                ("maximum", s["maximum"].as_f64().map_or(true, |x| n <= x)),
                (
                    "exclusiveMinimum",
                    s["exclusiveMinimum"].as_f64().map_or(true, |x| n > x),
                ),
            ] {
                if !valid {
                    return Err(bad(key));
                }
            }
        }
        if let Some(text) = v.as_str() {
            let len = text.chars().count() as u64;
            if s["minLength"].as_u64().is_some_and(|n| len < n)
                || s["maxLength"].as_u64().is_some_and(|n| len > n)
            {
                return Err(bad("string length"));
            }
            if let Some(p) = s["pattern"].as_str() {
                if p.starts_with("^(?!/") {
                    crate::normalize_locator(text)?;
                } else if !self.patterns.get(p).is_some_and(|r| r.is_match(text)) {
                    return Err(bad("pattern mismatch"));
                }
                if p.contains("(0|[1-9][0-9]*)")
                    && text
                        .parse::<next_nle_contracts::common::I64Micros>()
                        .is_err()
                {
                    return Err(bad("non-canonical or overflowing i64"));
                }
            }
            match s["format"].as_str() {
                Some("uuid") if !is_uuid(text) => return Err(bad("invalid UUID")),
                Some("date-time") if !is_datetime(text) => {
                    return Err(bad("invalid RFC3339 date-time"))
                }
                _ => {}
            }
        }
        if let Some(map) = v.as_object() {
            if let Some(required) = s["required"].as_array() {
                for key in required {
                    if let Some(k) = key.as_str() {
                        if !map.contains_key(k) {
                            return Err(EditError::new(
                                "VALIDATION_FAILED",
                                "required field missing",
                                &format!("{path}/{k}"),
                            ));
                        }
                    }
                }
            }
            for (k, child) in map {
                if let Some(prop) = s["properties"].get(k) {
                    self.check(
                        prop,
                        child,
                        &format!("{path}/{}", k.replace('~', "~0").replace('/', "~1")),
                        depth + 1,
                    )?;
                } else if s["additionalProperties"] == false {
                    return Err(bad("unknown property"));
                }
            }
        }
        if let Some(items) = v.as_array() {
            if s["minItems"]
                .as_u64()
                .is_some_and(|n| (items.len() as u64) < n)
                || s["maxItems"]
                    .as_u64()
                    .is_some_and(|n| items.len() as u64 > n)
            {
                return Err(bad("array length"));
            }
            for (i, child) in items.iter().enumerate() {
                if let Some(spec) = s.get("items") {
                    self.check(spec, child, &format!("{path}/{i}"), depth + 1)?;
                }
                if s["uniqueItems"] == true && items[..i].contains(child) {
                    return Err(bad("duplicate array item"));
                }
            }
        }
        Ok(())
    }
}
