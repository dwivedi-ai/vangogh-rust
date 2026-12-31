//! Canonical, line-oriented JSON for design files.
//!
//! The same document always serializes to the same bytes (object keys sorted by their UTF-8
//! bytes, numbers as serde_json prints them, no insignificant whitespace inside a line), and the
//! bytes are laid out so a small edit changes few lines:
//!
//! ```text
//! {
//!   "derived": 3,
//!   "format": "vangogh/0",
//!   "nodes": {
//!     "0:0": {"children":[],"id":"0:0","kind":"document",…},
//!     "0:1": {…}
//!   }
//! }
//! ```
//!
//! The top-level object has one member per line; a member whose value is a non-empty object or
//! array has one entry per line (for a `.vangogh` file: **one node per line**); everything deeper is
//! compact. [`crate::chunk`] then splits the text into content-defined chunks at line boundaries,
//! so unchanged nodes are stored once across all versions.

use serde_json::Value;

use crate::Error;

/// Canonical bytes of a JSON text (any valid JSON; a design file is an object).
///
/// `parse(canonical(x)) == parse(x)` and `canonical(canonical(x)) == canonical(x)`.
pub fn canonical_json(json: &[u8]) -> Result<Vec<u8>, Error> {
    let value: Value = serde_json::from_slice(json).map_err(|e| Error::InvalidJson(e.to_string()))?;
    Ok(canonical_value(&value))
}

/// Canonical bytes of an already-parsed JSON value (see [`canonical_json`]).
pub fn canonical_value(value: &Value) -> Vec<u8> {
    let mut out = Vec::with_capacity(4096);
    match value {
        Value::Object(map) if !map.is_empty() => {
            out.extend_from_slice(b"{\n");
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
            for (i, (k, v)) in entries.iter().enumerate() {
                out.extend_from_slice(b"  ");
                write_string(&mut out, k);
                out.extend_from_slice(b": ");
                write_expanded(&mut out, v);
                out.extend_from_slice(if i + 1 < entries.len() { b",\n" } else { b"\n" });
            }
            out.extend_from_slice(b"}\n");
        }
        other => {
            write_compact(&mut out, other);
            out.push(b'\n');
        }
    }
    out
}

/// Canonical bytes of an object whose `key` member is a large map, written one entry at a time.
///
/// `top` holds every other member. `entries` yields the big map's entries in any order, each value
/// built only as it is written, so the whole object never exists as one [`Value`]: for a design
/// file that is the difference between one output buffer and a parsed copy several times the
/// file's size. Gives the same bytes as [`canonical_value`] of the assembled object. Entry keys
/// must be unique.
pub fn canonical_streamed<'a>(
    top: &serde_json::Map<String, Value>,
    key: &str,
    entries: impl IntoIterator<Item = (String, &'a dyn erased::ToValue)>,
    capacity: usize,
) -> Vec<u8> {
    let mut entries: Vec<(String, &dyn erased::ToValue)> = entries.into_iter().collect();
    entries.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let mut members: Vec<(&str, Option<&Value>)> =
        top.iter().filter(|(k, _)| k.as_str() != key).map(|(k, v)| (k.as_str(), Some(v))).collect();
    members.push((key, None));
    members.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    let mut out = Vec::with_capacity(capacity.max(4096));
    out.extend_from_slice(b"{\n");
    for (i, (name, value)) in members.iter().enumerate() {
        out.extend_from_slice(b"  ");
        write_string(&mut out, name);
        out.extend_from_slice(b": ");
        match value {
            Some(v) => write_expanded(&mut out, v),
            None if entries.is_empty() => out.extend_from_slice(b"{}"),
            None => {
                out.extend_from_slice(b"{\n");
                for (j, (k, v)) in entries.iter().enumerate() {
                    out.extend_from_slice(b"    ");
                    write_string(&mut out, k);
                    out.extend_from_slice(b": ");
                    write_compact(&mut out, &v.to_value());
                    out.extend_from_slice(if j + 1 < entries.len() { b",\n" } else { b"\n" });
                }
                out.extend_from_slice(b"  }");
            }
        }
        out.extend_from_slice(if i + 1 < members.len() { b",\n" } else { b"\n" });
    }
    out.extend_from_slice(b"}\n");
    out
}

/// A value [`canonical_streamed`] turns into JSON only when it writes it.
pub mod erased {
    use serde_json::Value;

    pub trait ToValue {
        fn to_value(&self) -> Value;
    }

    impl<T: serde::Serialize> ToValue for T {
        /// Through text, as [`super::canonical_json`] sees a saved file: `serde_json::to_value`
        /// widens an `f32` to `f64` (0.11764706 becomes 0.11764705926179886), text keeps it short.
        fn to_value(&self) -> Value {
            let text = serde_json::to_vec(self).expect("design values serialize");
            serde_json::from_slice(&text).expect("serialized JSON parses")
        }
    }
}

/// A top-level member's value: one entry per line if it is a non-empty container.
fn write_expanded(out: &mut Vec<u8>, v: &Value) {
    match v {
        Value::Object(map) if !map.is_empty() => {
            out.extend_from_slice(b"{\n");
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
            for (i, (k, v)) in entries.iter().enumerate() {
                out.extend_from_slice(b"    ");
                write_string(out, k);
                out.extend_from_slice(b": ");
                write_compact(out, v);
                out.extend_from_slice(if i + 1 < entries.len() { b",\n" } else { b"\n" });
            }
            out.extend_from_slice(b"  }");
        }
        Value::Array(items) if !items.is_empty() => {
            out.extend_from_slice(b"[\n");
            for (i, v) in items.iter().enumerate() {
                out.extend_from_slice(b"    ");
                write_compact(out, v);
                out.extend_from_slice(if i + 1 < items.len() { b",\n" } else { b"\n" });
            }
            out.extend_from_slice(b"  ]");
        }
        other => write_compact(out, other),
    }
}

fn write_compact(out: &mut Vec<u8>, v: &Value) {
    match v {
        Value::Null => out.extend_from_slice(b"null"),
        Value::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
        Value::Number(n) => out.extend_from_slice(n.to_string().as_bytes()),
        Value::String(s) => write_string(out, s),
        Value::Array(items) => {
            out.push(b'[');
            for (i, v) in items.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write_compact(out, v);
            }
            out.push(b']');
        }
        Value::Object(map) => {
            out.push(b'{');
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
            for (i, (k, v)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                write_string(out, k);
                out.push(b':');
                write_compact(out, v);
            }
            out.push(b'}');
        }
    }
}

fn write_string(out: &mut Vec<u8>, s: &str) {
    // serde_json escapes control characters, quotes and backslashes (and nothing else), so the
    // result never contains a raw newline: one entry stays one line.
    serde_json::to_writer(&mut *out, s).expect("writing to a Vec never fails");
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn sorts_keys_and_puts_one_node_per_line() {
        let src = br#"{"nodes":{"0:2":{"z":1,"a":[1,2]},"0:1":{"name":"a\nb"}},"format":"vangogh/0"}"#;
        let out = String::from_utf8(canonical_json(src).unwrap()).unwrap();
        assert_eq!(
            out,
            "{\n  \"format\": \"vangogh/0\",\n  \"nodes\": {\n    \"0:1\": {\"name\":\"a\\nb\"},\n    \"0:2\": {\"a\":[1,2],\"z\":1}\n  }\n}\n"
        );
    }

    #[test]
    fn scalars_and_empty_containers() {
        assert_eq!(canonical_json(b" 1.5 ").unwrap(), b"1.5\n");
        assert_eq!(canonical_json(b"{}").unwrap(), b"{}\n");
        assert_eq!(canonical_json(br#"{"a":{},"b":[]}"#).unwrap(), b"{\n  \"a\": {},\n  \"b\": []\n}\n");
        assert!(matches!(canonical_json(b"{nope"), Err(Error::InvalidJson(_))));
    }

    fn arb_json() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::Bool),
            any::<i64>().prop_map(Value::from),
            (-1e9f64..1e9).prop_map(Value::from),
            ".{0,12}".prop_map(Value::String),
        ];
        leaf.prop_recursive(4, 64, 8, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..6).prop_map(Value::Array),
                prop::collection::btree_map(".{0,6}", inner, 0..6).prop_map(|m| Value::Object(m.into_iter().collect())),
            ]
        })
    }

    proptest! {
        #[test]
        fn streamed_matches_canonical_value(
            top in prop::collection::btree_map("[a-z]{1,4}", arb_json(), 0..4),
            big in prop::collection::btree_map(".{0,6}", arb_json(), 0..8),
        ) {
            let top: serde_json::Map<String, Value> = top.into_iter().collect();
            let mut whole = top.clone();
            whole.insert("nodes".into(), Value::Object(big.clone().into_iter().collect()));
            // Entries arrive unsorted: the writer sorts them.
            let entries: Vec<(String, &dyn erased::ToValue)> =
                big.iter().rev().map(|(k, v)| (k.clone(), v as &dyn erased::ToValue)).collect();
            prop_assert_eq!(canonical_streamed(&top, "nodes", entries, 0), canonical_value(&Value::Object(whole)));
        }
    }

    proptest! {
        #[test]
        fn round_trips_and_is_idempotent(v in arb_json()) {
            let text = serde_json::to_vec_pretty(&v).unwrap();
            let c = canonical_json(&text).unwrap();
            let back: Value = serde_json::from_slice(&c).unwrap();
            prop_assert_eq!(&back, &v);
            prop_assert_eq!(canonical_json(&c).unwrap(), c);
        }
    }
}
