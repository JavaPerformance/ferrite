//! A small JSON Schema validator for tool inputs.
//!
//! Covers what the tool schemas use: `type` (a name or a list of names),
//! `properties`, `required`, `additionalProperties: false`, `enum`,
//! `minimum`/`maximum`, `minLength`/`maxLength`, `items`,
//! `minItems`/`maxItems`. Tool input streamed with `eager_input_streaming`
//! is not validated by the API, so every input is checked here before a
//! tool runs (MCP clients get the same check).

use serde_json::Value;

/// Check `value` against `schema`. The error names the offending field.
pub fn validate(schema: &Value, value: &Value) -> Result<(), String> {
    check(schema, value, "input")
}

fn type_ok(name: &str, v: &Value) -> bool {
    match name {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        "integer" => v.is_i64() || v.is_u64() || v.as_f64().is_some_and(|f| f.fract() == 0.0 && f.is_finite()),
        "number" => v.is_number(),
        _ => false,
    }
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_f64() => "number",
        Value::Number(_) => "integer",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn check(schema: &Value, v: &Value, at: &str) -> Result<(), String> {
    let Some(s) = schema.as_object() else { return Ok(()) };
    if let Some(t) = s.get("type") {
        let ok = match t {
            Value::String(n) => type_ok(n, v),
            Value::Array(list) => list.iter().filter_map(Value::as_str).any(|n| type_ok(n, v)),
            _ => true,
        };
        if !ok {
            let want = match t {
                Value::String(n) => n.clone(),
                Value::Array(l) => l.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" or "),
                _ => String::new(),
            };
            return Err(format!("{at}: expected {want}, got {}", kind(v)));
        }
    }
    if let Some(Value::Array(options)) = s.get("enum")
        && !options.contains(v)
    {
        let list: Vec<String> = options.iter().map(|o| o.to_string()).collect();
        return Err(format!("{at}: must be one of {}", list.join(", ")));
    }
    if let Some(n) = v.as_f64() {
        if let Some(min) = s.get("minimum").and_then(Value::as_f64)
            && n < min
        {
            return Err(format!("{at}: {n} is below the minimum {min}"));
        }
        if let Some(max) = s.get("maximum").and_then(Value::as_f64)
            && n > max
        {
            return Err(format!("{at}: {n} is above the maximum {max}"));
        }
    }
    if let Some(text) = v.as_str() {
        let len = text.chars().count() as u64;
        if let Some(min) = s.get("minLength").and_then(Value::as_u64)
            && len < min
        {
            return Err(format!("{at}: shorter than {min} characters"));
        }
        if let Some(max) = s.get("maxLength").and_then(Value::as_u64)
            && len > max
        {
            return Err(format!("{at}: longer than {max} characters"));
        }
    }
    if let Some(items) = v.as_array() {
        if let Some(min) = s.get("minItems").and_then(Value::as_u64)
            && (items.len() as u64) < min
        {
            return Err(format!("{at}: needs at least {min} items"));
        }
        if let Some(max) = s.get("maxItems").and_then(Value::as_u64)
            && (items.len() as u64) > max
        {
            return Err(format!("{at}: at most {max} items"));
        }
        if let Some(item_schema) = s.get("items") {
            for (i, item) in items.iter().enumerate() {
                check(item_schema, item, &format!("{at}[{i}]"))?;
            }
        }
    }
    if let Some(obj) = v.as_object() {
        let props = s.get("properties").and_then(Value::as_object);
        if let Some(Value::Array(req)) = s.get("required") {
            for r in req.iter().filter_map(Value::as_str) {
                if !obj.contains_key(r) {
                    return Err(format!("{at}: missing required field '{r}'"));
                }
            }
        }
        for (k, val) in obj {
            match props.and_then(|p| p.get(k)) {
                Some(ps) => check(ps, val, &format!("{at}.{k}"))?,
                None => {
                    if s.get("additionalProperties") == Some(&Value::Bool(false)) {
                        let known: Vec<&str> = props.map(|p| p.keys().map(String::as_str).collect()).unwrap_or_default();
                        return Err(format!("{at}: unknown field '{k}' (fields: {})", known.join(", ")));
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn checks() {
        let s = json!({
            "type": "object",
            "properties": {
                "a": {"type": "integer", "minimum": 0, "maximum": 10},
                "b": {"type": ["integer", "string"]},
                "c": {"type": "array", "items": {"type": "string", "enum": ["x", "y"]}, "maxItems": 2},
                "d": {"type": "object", "properties": {"e": {"type": "boolean"}}, "required": ["e"], "additionalProperties": false}
            },
            "required": ["a"],
            "additionalProperties": false
        });
        assert!(validate(&s, &json!({"a": 3})).is_ok());
        assert!(validate(&s, &json!({"a": 3.0})).is_ok());
        assert!(validate(&s, &json!({"a": 3.5})).unwrap_err().contains("expected integer"));
        assert!(validate(&s, &json!({})).unwrap_err().contains("missing required field 'a'"));
        assert!(validate(&s, &json!({"a": 11})).unwrap_err().contains("above the maximum"));
        assert!(validate(&s, &json!({"a": 1, "b": "x"})).is_ok());
        assert!(validate(&s, &json!({"a": 1, "b": true})).is_err());
        assert!(validate(&s, &json!({"a": 1, "c": ["x", "z"]})).unwrap_err().contains("input.c[1]"));
        assert!(validate(&s, &json!({"a": 1, "c": ["x", "y", "x"]})).is_err());
        assert!(validate(&s, &json!({"a": 1, "zz": 1})).unwrap_err().contains("unknown field 'zz'"));
        assert!(validate(&s, &json!({"a": 1, "d": {}})).unwrap_err().contains("input.d: missing"));
        assert!(validate(&s, &json!({"a": 1, "d": {"e": true, "f": 1}})).is_err());
        assert!(validate(&s, &json!("x")).is_err());
    }
}
