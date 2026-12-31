//! Fingerprint only what an inverse could overwrite. A later edit elsewhere
//! must not prevent Undo run. Deleting a created layer includes its descendants.
use crate::{Doc, Op};
use sha2::{Digest, Sha256};

/// Compute the stable digest shared by in-session review steps and durable run receipts.
pub fn undo_fingerprint(doc: &Doc, inverse: &[Op]) -> String {
    let mut hash = Sha256::new();
    let mut deleted = std::collections::BTreeSet::new();
    for op in inverse {
        let node = doc.get(op.target());
        match op {
            Op::Set { path, .. } => {
                let value = node.map(|n| crate::path::get(&serde_json::to_value(n).unwrap(), path));
                serde_json::to_writer(&mut hash, &value).unwrap();
            }
            Op::Move { .. } => {
                serde_json::to_writer(&mut hash, &node.map(|n| (n.parent, &n.index))).unwrap();
            }
            Op::Delete { id } if node.is_some() => {
                if !deleted.contains(id) {
                    for child in doc.subtree(*id) {
                        if deleted.insert(child) {
                            serde_json::to_writer(&mut hash, &doc.get(child)).unwrap();
                        }
                    }
                }
            }
            _ => hash.update([u8::from(node.is_some())]),
        }
        hash.update([0]);
    }
    format!("{:x}", hash.finalize())
}
