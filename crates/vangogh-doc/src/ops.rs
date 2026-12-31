use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::sync::Arc;
use ts_rs::TS;
use vangogh_schema::{FractionalIndex, Node, NodeId};

/// A property path (`"fills"`, `"size.w"`): mostly a property's own name, which costs nothing to
/// hold — derived ops set thousands of them per edit.
pub type PropPath = Cow<'static, str>;

/// The smallest serializable change to a document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "op", rename_all = "camelCase")]
#[ts(export)]
pub enum Op {
    /// Insert a node. Its `parent` and `index` place it in the tree. The node is shared with the
    /// document it is applied to (and a delete's inverse holds the node it removed): no copies.
    Create { node: Arc<Node> },
    /// Remove a node and its whole subtree.
    Delete { id: NodeId },
    /// Replace the value at a property path, e.g. `"fills"`, `"size.w"`, `"text.characters"`.
    /// The value is shared, like a create's node: a main's new fill set on its 5k instances (and
    /// their inverses) is one value, not 10k copies of it.
    Set {
        id: NodeId,
        path: PropPath,
        #[ts(type = "unknown")]
        value: Arc<serde_json::Value>,
        // For a frame size edit, solve child constraints from the original box.
        // Only staged inputs carry the request. Committed edits store the result.
        #[serde(default, rename = "resizeChildren", skip_serializing_if = "std::ops::Not::not")]
        #[ts(as = "Option<bool>", optional, rename = "resizeChildren")]
        resize_children: bool,
    },
    /// Reparent and/or reorder a node.
    Move { id: NodeId, parent: NodeId, index: FractionalIndex },
}

impl Op {
    pub fn create(node: Node) -> Op {
        Op::Create { node: Arc::new(node) }
    }

    pub fn set(id: NodeId, path: impl Into<PropPath>, value: impl Serialize) -> Op {
        Op::set_json(id, path, serde_json::to_value(value).expect("serializable value"))
    }

    /// A `Set` of a JSON value.
    pub fn set_json(id: NodeId, path: impl Into<PropPath>, value: serde_json::Value) -> Op {
        Op::set_shared(id, path, Arc::new(value))
    }

    pub fn set_shared(id: NodeId, path: impl Into<PropPath>, value: Arc<serde_json::Value>) -> Op {
        Op::Set { id, path: path.into(), value, resize_children: false }
    }

    /// Set a frame's dimensions, resolving its children after all edits in
    /// the transaction. A plain size set leaves their positions unchanged.
    pub fn resize(id: NodeId, path: &'static str, value: impl Serialize) -> Op {
        let mut op = Op::set(id, path, value);
        if let Op::Set { resize_children, .. } = &mut op {
            *resize_children = true;
        }
        op
    }

    pub fn target(&self) -> NodeId {
        match self {
            Op::Create { node } => node.id,
            Op::Delete { id } | Op::Set { id, .. } | Op::Move { id, .. } => *id,
        }
    }
}

/// Who made a change. Every transaction is attributed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export)]
pub enum Actor {
    User {
        id: String,
    },
    #[serde(rename_all = "camelCase")]
    Agent {
        run_id: String,
    },
    Plugin {
        id: String,
    },
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Origin {
    Local,
    Remote,
    Undo,
    Redo,
    Migration,
}

/// An atomic group of ops: the unit of undo, sync and attribution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Transaction {
    pub id: String,
    pub ops: Vec<Op>,
    pub actor: Actor,
    /// Human-readable label shown in history, e.g. "Align left".
    pub label: String,
    pub origin: Origin,
    /// Unix epoch milliseconds.
    #[ts(type = "number")]
    pub timestamp: i64,
    /// One-shot postcondition for an inferred layout. Validate against the
    /// actual solve. History, replay and wire transactions carry only edits.
    #[serde(skip)]
    #[ts(skip)]
    pub preserve_geometry: Option<NodeId>,
    /// Conditional spacing edits carry their measurements only into draft
    /// evidence. Undo and sync receive ordinary geometry or binding edits.
    #[serde(skip)]
    #[ts(skip)]
    pub spacing: Option<crate::layout::SpacingCheck>,
    #[serde(skip)]
    #[ts(skip)]
    pub placements: std::collections::BTreeMap<NodeId, crate::Placement>,
    /// The planner's direct input count and changed override units per layer.
    /// Concrete ownership writes remain in the transaction for normal replay.
    #[serde(skip)]
    #[ts(skip)]
    pub recorded_overrides: Option<(usize, std::collections::BTreeMap<NodeId, Vec<String>>)>,
}

impl Transaction {
    pub fn new(ops: Vec<Op>, actor: Actor, label: impl Into<String>) -> Transaction {
        Transaction {
            id: ulid::Ulid::generate().to_string(),
            ops,
            actor,
            label: label.into(),
            origin: Origin::Local,
            timestamp: now_ms(),
            preserve_geometry: None,
            spacing: None,
            placements: Default::default(),
            recorded_overrides: None,
        }
    }

    pub fn with_origin(mut self, origin: Origin) -> Transaction {
        self.origin = origin;
        self
    }
}

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}
