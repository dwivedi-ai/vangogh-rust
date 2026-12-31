use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::str::FromStr;
use ts_rs::TS;

/// Globally unique node id: `"<session>:<counter>"`.
///
/// Every editing session (a browser tab, the AI runtime, a CLI run) is handed a unique
/// `session` number by the document host, so it can mint ids locally without coordination.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, TS)]
#[ts(export, type = "string")]
pub struct NodeId {
    pub session: u32,
    pub counter: u32,
}

/// The document root. Pages are its children.
pub const ROOT_ID: NodeId = NodeId { session: 0, counter: 0 };

impl NodeId {
    pub const fn new(session: u32, counter: u32) -> Self {
        Self { session, counter }
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.session, self.counter)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid node id {0:?}: expected \"<session>:<counter>\"")]
pub struct ParseNodeIdError(pub String);

impl FromStr for NodeId {
    type Err = ParseNodeIdError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || ParseNodeIdError(s.to_string());
        let (a, b) = s.split_once(':').ok_or_else(err)?;
        Ok(NodeId { session: a.parse().map_err(|_| err())?, counter: b.parse().map_err(|_| err())? })
    }
}

impl Serialize for NodeId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for NodeId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

impl JsonSchema for NodeId {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "NodeId".into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "pattern": "^[0-9]+:[0-9]+$",
            "description": "Node id in the form \"<session>:<counter>\", e.g. \"3:17\"."
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_string_and_json() {
        let id = NodeId::new(12, 345);
        assert_eq!(id.to_string(), "12:345");
        assert_eq!("12:345".parse::<NodeId>().unwrap(), id);
        assert_eq!(serde_json::to_string(&id).unwrap(), "\"12:345\"");
        assert_eq!(serde_json::from_str::<NodeId>("\"12:345\"").unwrap(), id);
    }

    #[test]
    fn rejects_garbage() {
        for bad in ["", "1", "a:b", "1:2:3", ":1", "-1:2"] {
            assert!(bad.parse::<NodeId>().is_err(), "{bad} should not parse");
        }
    }
}
