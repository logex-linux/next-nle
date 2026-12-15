//! RFC 6902 operations, including array insertion, escaped pointers and atomic failure.
use crate::{EditError, Result};
use serde_json::Value;

pub(crate) fn tokens(path: &str) -> Result<Vec<String>> {
    if path.is_empty() {
        return Ok(Vec::new());
    }
    if !path.starts_with('/') {
        return Err(error(path, "invalid JSON pointer"));
    }
    path[1..]
        .split('/')
        .map(|part| {
            let mut out = String::new();
            let mut chars = part.chars();
            while let Some(c) = chars.next() {
                if c != '~' {
                    out.push(c);
                    continue;
                }
                match chars.next() {
                    Some('0') => out.push('~'),
                    Some('1') => out.push('/'),
                    _ => return Err(error(path, "invalid pointer escape")),
                }
            }
            Ok(out)
        })
        .collect()
}
fn error(path: &str, message: &str) -> EditError {
    EditError::new("VALIDATION_FAILED", message, path)
}
fn index(token: &str, len: usize, append: bool, path: &str) -> Result<usize> {
    if append && token == "-" {
        return Ok(len);
    }
    if token.is_empty()
        || (token.len() > 1 && token.starts_with('0'))
        || !token.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(error(path, "invalid array index"));
    }
    let i: usize = token
        .parse()
        .map_err(|_| error(path, "array index overflow"))?;
    if i > len || (!append && i == len) {
        return Err(error(path, "array index out of bounds"));
    }
    Ok(i)
}
/// Read-only array index used by stable-identity resolution: no append form.
pub(crate) fn index_of(token: &str, len: usize) -> Result<usize> {
    index(token, len, false, "")
}
fn parent<'a>(value: &'a mut Value, parts: &[String], path: &str) -> Result<&'a mut Value> {
    let mut cursor = value;
    for key in parts {
        cursor = match cursor {
            Value::Object(m) => m
                .get_mut(key)
                .ok_or_else(|| error(path, "pointer not found"))?,
            Value::Array(a) => {
                let i = index(key, a.len(), false, path)?;
                &mut a[i]
            }
            _ => return Err(error(path, "pointer traverses a scalar")),
        };
    }
    Ok(cursor)
}
pub fn read<'a>(value: &'a Value, path: &str) -> Result<&'a Value> {
    let parts = tokens(path)?;
    let mut cursor = value;
    for key in parts {
        cursor = match cursor {
            Value::Object(m) => m
                .get(&key)
                .ok_or_else(|| error(path, "pointer not found"))?,
            Value::Array(a) => &a[index(&key, a.len(), false, path)?],
            _ => return Err(error(path, "pointer traverses a scalar")),
        };
    }
    Ok(cursor)
}
fn write(value: &mut Value, path: &str, new: Option<Value>, add: bool) -> Result<Value> {
    let mut parts = tokens(path)?;
    let Some(key) = parts.pop() else {
        return Ok(std::mem::replace(value, new.unwrap_or(Value::Null)));
    };
    match parent(value, &parts, path)? {
        Value::Object(m) => {
            if !add && !m.contains_key(&key) {
                return Err(error(path, "target not found"));
            }
            Ok(match new {
                Some(v) => m.insert(key, v),
                None => m.remove(&key),
            }
            .unwrap_or(Value::Null))
        }
        Value::Array(a) => {
            let i = index(&key, a.len(), add, path)?;
            match new {
                Some(v) if add => {
                    a.insert(i, v);
                    Ok(Value::Null)
                }
                Some(v) => Ok(std::mem::replace(&mut a[i], v)),
                None => Ok(a.remove(i)),
            }
        }
        _ => Err(error(path, "target parent is a scalar")),
    }
}
pub fn apply(value: &mut Value, operations: &[Value]) -> Result<()> {
    let mut candidate = value.clone();
    for (i, operation) in operations.iter().enumerate() {
        apply_one(&mut candidate, operation).map_err(|mut e| {
            e.data["operationIndex"] = i.into();
            e
        })?;
    }
    *value = candidate;
    Ok(())
}
pub fn apply_one(value: &mut Value, operation: &Value) -> Result<()> {
    let path = operation["path"]
        .as_str()
        .ok_or_else(|| error("", "patch path required"))?;
    let payload = || {
        operation
            .get("value")
            .cloned()
            .ok_or_else(|| error(path, "patch value required"))
    };
    match operation["op"].as_str() {
        Some("add") => {
            write(value, path, Some(payload()?), true)?;
        }
        Some("replace") => {
            write(value, path, Some(payload()?), false)?;
        }
        Some("remove") => {
            write(value, path, None, false)?;
        }
        Some("test") => {
            if read(value, path)? != &payload()? {
                return Err(EditError::new(
                    "TRANSACTION_CONFLICT",
                    "JSON Patch test failed",
                    path,
                ));
            }
        }
        Some(op @ ("move" | "copy")) => {
            let from = operation["from"]
                .as_str()
                .ok_or_else(|| error(path, "from required"))?;
            let source = tokens(from)?;
            let dest = tokens(path)?;
            if op == "move" && dest.len() > source.len() && dest.starts_with(&source) {
                return Err(error(path, "cannot move parent into descendant"));
            }
            let v = read(value, from)?.clone();
            if op == "move" {
                write(value, from, None, false)?;
            }
            write(value, path, Some(v), true)?;
        }
        _ => return Err(error(path, "unsupported patch op")),
    }
    Ok(())
}
