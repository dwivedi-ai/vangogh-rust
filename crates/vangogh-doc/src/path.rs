//! Dotted property paths over JSON values (`"size.w"`, `"text.characters"`, `"fills"`). Ops
//! address properties by name ([`get`], [`set`]); variable bindings also reach into lists by index
//! (`fills.0.color`: [`lookup`], [`op_path`]).

use serde_json::{Map, Value};

pub fn get(root: &Value, path: &str) -> Value {
    let mut cur = root;
    for seg in path.split('.') {
        match cur.get(seg) {
            Some(v) => cur = v,
            None => return Value::Null,
        }
    }
    cur.clone()
}

/// The shortest proper prefix of `path` that is absent or null in `root` (setting `path` would
/// create it), if any: `"constraints"` for `"constraints.horizontal"` when there are none.
pub fn shallowest_absent<'a>(root: &Value, path: &'a str) -> Option<&'a str> {
    let mut cur = root;
    let mut end = 0;
    let segs: Vec<&str> = path.split('.').collect();
    for (i, seg) in segs.iter().enumerate() {
        if i == segs.len() - 1 {
            return None;
        }
        end += seg.len() + usize::from(i > 0);
        match cur.get(seg) {
            Some(v) if !v.is_null() => cur = v,
            _ => return Some(&path[..end]),
        }
    }
    None
}

/// Set `value` at `path`, creating intermediate objects where the path passes through `null`.
pub fn set(root: &mut Value, path: &str, value: Value) -> Result<(), String> {
    let segs: Vec<&str> = path.split('.').collect();
    if segs.iter().any(|s| s.is_empty()) {
        return Err(format!("invalid property path {path:?}"));
    }
    let mut cur = root;
    for (i, seg) in segs.iter().enumerate() {
        if cur.is_null() {
            *cur = Value::Object(Map::new());
        }
        let obj = cur
            .as_object_mut()
            .ok_or_else(|| format!("cannot set {path:?}: {:?} is not an object", segs[..i].join(".")))?;
        if i == segs.len() - 1 {
            obj.insert((*seg).to_string(), value);
            return Ok(());
        }
        cur = obj.entry((*seg).to_string()).or_insert(Value::Null);
    }
    unreachable!("path has at least one segment")
}

/// The part of a binding path an op sets: up to the first list index (`fills` for
/// `fills.0.color`), since ops address properties by name.
pub fn op_path(path: &str) -> &str {
    let mut end = 0;
    for (i, seg) in path.split('.').enumerate() {
        if is_index(seg) {
            break;
        }
        end += seg.len() + usize::from(i > 0);
    }
    &path[..end]
}

pub fn is_index(seg: &str) -> bool {
    !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit())
}

/// The value at a binding path (through lists by index), if it is there.
pub fn lookup<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = root;
    for seg in path.split('.') {
        cur = match cur {
            Value::Array(items) if is_index(seg) => items.get(seg.parse::<usize>().ok()?)?,
            Value::Object(o) => o.get(seg)?,
            _ => return None,
        };
    }
    Some(cur)
}

/// Whether two JSON values are the same value (numbers compared as numbers: `4` = `4.0`).
pub fn same_value(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same_value(a, b)),
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same_value(v, w)))
        }
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn get_and_set_nested() {
        let mut v = json!({"size": {"w": 1, "h": 2}, "text": null});
        assert_eq!(get(&v, "size.w"), json!(1));
        assert_eq!(get(&v, "nope.x"), Value::Null);
        set(&mut v, "size.w", json!(10)).unwrap();
        set(&mut v, "text.characters", json!("hi")).unwrap();
        assert_eq!(v, json!({"size": {"w": 10, "h": 2}, "text": {"characters": "hi"}}));
        assert!(set(&mut v, "size.w.deep", json!(1)).is_err());
        assert!(set(&mut v, "a..b", json!(1)).is_err());
    }

    #[test]
    fn shallowest_absent_prefix() {
        let v = json!({"size": {"w": 1}, "text": null, "layout": {"grid": null}});
        assert_eq!(shallowest_absent(&v, "size.w"), None);
        assert_eq!(shallowest_absent(&v, "opacity"), None);
        assert_eq!(shallowest_absent(&v, "constraints.horizontal"), Some("constraints"));
        assert_eq!(shallowest_absent(&v, "text.characters"), Some("text"));
        assert_eq!(shallowest_absent(&v, "layout.grid.columns"), Some("layout.grid"));
        assert_eq!(shallowest_absent(&v, "a.b.c"), Some("a"));
    }
}
