//! Long outlines and similar repeated reads are immutable text. Store their
//! JSON strings once. Asset collection still scans this text directory for
//! blob references, unlike binary screenshot storage.
use super::*;
use vangogh_ai::history::REPLAY_BUDGET;

const MIN_BYTES: usize = 8192;
const PLACEHOLDER: &str = "[Stored tool result. Repeat the read if needed.]";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(in crate::sessions) struct ResultRef {
    block: usize,
    part: Option<usize>,
    hash: String,
    bytes: usize,
}

impl ResultRef {
    // The compact JSON string includes the two quotes. The marker has no escapes.
    pub(super) fn extra_cost(&self) -> usize {
        self.bytes.saturating_sub(PLACEHOLDER.len() + 2)
    }

    fn slot<'a>(&self, message: &'a mut vangogh_ai::messages::Message) -> Option<&'a mut Value> {
        let result = message.content.get_mut(self.block)?;
        if message.role != Role::User || result["type"] != "tool_result" {
            return None;
        }
        let content = result.get_mut("content")?;
        let slot = match self.part {
            None => content,
            Some(index) => {
                let part = content.get_mut(index)?;
                if part["type"] != "text" {
                    return None;
                }
                part.get_mut("text")?
            }
        };
        (*slot == PLACEHOLDER).then_some(slot)
    }
}

impl ConversationLine {
    pub(in crate::sessions) fn pack_results(&mut self, dir: &Path) {
        if self.message.role != Role::User {
            return;
        }
        let mut pack = |block, part, slot: &mut Value| {
            let Some(text) = slot.as_str().filter(|s| (MIN_BYTES..=REPLAY_BUDGET).contains(&s.len())) else {
                return;
            };
            let encoded = serde_json::to_vec(text).expect("tool result strings are JSON");
            if encoded.len() > REPLAY_BUDGET {
                return;
            }
            match store(dir, &encoded) {
                Ok(hash) => {
                    self.results.push(ResultRef { block, part, hash, bytes: encoded.len() });
                    *slot = Value::String(PLACEHOLDER.into());
                }
                Err(e) => tracing::warn!("keeping tool result inline: {e}"),
            }
        };
        for (i, result) in self.message.content.iter_mut().enumerate() {
            if result["type"] != "tool_result" {
                continue;
            }
            let Some(content) = result.get_mut("content") else { continue };
            if let Some(parts) = content.as_array_mut() {
                for (j, item) in parts.iter_mut().enumerate() {
                    if item["type"] == "text"
                        && let Some(slot) = item.get_mut("text")
                    {
                        pack(i, Some(j), slot);
                    }
                }
            } else {
                pack(i, None, content);
            }
        }
    }

    /// Unavailable text breaks the run. Never send a partial tool answer.
    pub(in crate::sessions) fn load_results(&mut self, dir: &Path) -> Option<u64> {
        let mut loaded = 0;
        for reference in self.results.drain(..) {
            if !(MIN_BYTES..=REPLAY_BUDGET).contains(&reference.bytes) || !vangogh_schema::is_blob_hash(&reference.hash)
            {
                return None;
            }
            let slot = reference.slot(&mut self.message)?;
            let data = read(&dir.join(&reference.hash), reference.bytes).ok()?;
            if data.len() != reference.bytes || sha256_hex(&data) != reference.hash {
                return None;
            }
            *slot = Value::String(serde_json::from_slice(&data).ok()?);
            loaded += data.len() as u64;
        }
        Some(loaded)
    }
}
