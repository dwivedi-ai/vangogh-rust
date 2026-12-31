//! Payloads owned by session history live beside the logs, separate from the
//! canvas blob collector. A parent and every fork share this directory.
//! Keep valid text blocks in the log for readers without payload support.
use super::ConversationLine;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Read},
    path::Path,
};
use vangogh_ai::{
    Attachment,
    history::{SNAPSHOT_NOTE, replay_size},
    messages::Role,
};
use vangogh_store::sha256_hex;

mod results;
pub(super) use results::ResultRef;

const MIN_BASE64: usize = 8192;
const MISSING: &str = "[Prior image attachment unavailable. Ask for it again if needed.]";
// Count actual serialized bytes separately from the model's visual-token estimate.
// Keep at most one full input's worth of earlier attachments, trimming by whole run.
const MAX_BASE64: usize = Attachment::MAX_BYTES.div_ceil(3) * 4;
pub(super) const REPLAY_IMAGE_CHARS: usize = crate::ai::MAX_IMAGES * MAX_BASE64;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct ImageRef {
    block: usize,
    part: Option<usize>,
    hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    chars: Option<usize>,
    // Preserve all original image metadata. The binary lives in payloads/<hash>.
    image: Value,
}

fn read(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    crate::jsonl::check_directory(path.parent().expect("session payload directory"))?;
    let file = crate::jsonl::open_log(path)?;
    let too_large = || io::Error::new(io::ErrorKind::InvalidData, "Oversized session payload");
    if file.metadata()?.len() > limit as u64 {
        return Err(too_large());
    }
    let mut bytes = vec![];
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(too_large());
    }
    Ok(bytes)
}

fn store(dir: &Path, data: &[u8]) -> io::Result<String> {
    crate::jsonl::check_directory(dir)?;
    if dir.is_symlink() {
        return Err(io::Error::other("invalid session payload directory"));
    }
    let hash = sha256_hex(data);
    let file = dir.join(&hash);
    match fs::symlink_metadata(&file) {
        Ok(m) if m.is_file() && m.len() == data.len() as u64 && read(&file, data.len())? == data => (),
        Ok(_) => return Err(io::Error::other("invalid existing session payload")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if !dir.try_exists()? {
                fs::create_dir(dir)?;
                #[cfg(unix)]
                fs::File::open(dir.parent().expect("sessions directory"))?.sync_all()?;
            }
            vangogh_io::stage_existing(&file, data).and_then(|s| s.commit_new(&file)).map_err(io::Error::other)?;
        }
        Err(e) => return Err(e),
    }
    Ok(hash)
}

impl ConversationLine {
    pub(super) fn pack_images(&mut self, dir: &Path) {
        // Never modify assistant, thinking or tool-call blocks.
        if self.message.role != Role::User {
            return;
        }
        let mut save = |block, part: Option<usize>, image: &mut Value| {
            if image["type"] != "image" || image["source"]["type"] != "base64" {
                return;
            }
            let Some(text) = image["source"]["data"].as_str().filter(|s| s.len() >= MIN_BASE64) else { return };
            let chars = part.is_none().then_some(text.len());
            let Ok(bytes) = STANDARD.decode(text) else { return };
            let hash = match store(dir, &bytes) {
                Ok(hash) => hash,
                Err(e) => {
                    tracing::warn!("keeping session image inline: {e}");
                    return;
                }
            };
            let text = if part.is_some() { SNAPSHOT_NOTE } else { MISSING };
            let mut template = std::mem::replace(image, json!({"type":"text", "text":text}));
            template["source"]["data"] = Value::Null;
            self.images.push(ImageRef { block, part, hash, chars, image: template });
        };
        for (i, block) in self.message.content.iter_mut().enumerate() {
            if block["type"] == "tool_result" {
                if let Some(parts) = block["content"].as_array_mut() {
                    for (j, item) in parts.iter_mut().enumerate() {
                        save(i, Some(j), item);
                    }
                }
            } else {
                save(i, None, block);
            }
        }
    }

    /// Older references lack a length. Charge their maximum without opening
    /// historical images just to rebuild a disposable index.
    pub(super) fn attachment_chars(&self) -> usize {
        let inline = self
            .message
            .content
            .iter()
            .filter(|b| b["type"] == "image")
            .filter_map(|b| b["source"]["data"].as_str().map(str::len));
        let packed = self.images.iter().filter(|r| r.part.is_none()).map(|r| r.chars.unwrap_or(MAX_BASE64));
        inline.chain(packed).fold(0usize, usize::saturating_add)
    }

    /// Strip legacy inline tool images immediately. Only their note belongs
    /// in memory between model calls, even when the original log was large.
    pub(super) fn replay_cost(&mut self) -> usize {
        vangogh_ai::history::strip_snapshots(&mut self.message);
        let extra = self.results.iter().map(ResultRef::extra_cost).fold(0usize, usize::saturating_add);
        if self.images.is_empty() {
            return replay_size(&self.message).saturating_add(extra);
        }
        let mut message = self.message.clone();
        for reference in &self.images {
            if reference.part.is_none()
                && let Some(slot) = message.content.get_mut(reference.block)
            {
                *slot = json!({"type":"image"});
            }
        }
        replay_size(&message).saturating_add(extra)
    }

    /// The provider already replaces earlier tool snapshots with SNAPSHOT_NOTE.
    /// Read only the person's selected attachments. Never send unchecked bytes.
    pub(super) fn load_attachments(&mut self, dir: &Path) -> u64 {
        if self.message.role != Role::User || self.images.is_empty() || dir.is_symlink() {
            return 0;
        }
        let mut bytes = 0;
        for mut reference in self.images.drain(..).filter(|r| r.part.is_none()) {
            let Some(slot) = self.message.content.get_mut(reference.block) else { continue };
            if slot["text"] != MISSING
                || !vangogh_schema::is_blob_hash(&reference.hash)
                || reference.image["type"] != "image"
                || reference.image["source"]["type"] != "base64"
            {
                continue;
            }
            let file = dir.join(&reference.hash);
            if let Ok(data) = read(&file, Attachment::MAX_BYTES)
                && reference.chars.is_none_or(|n| n == data.len().div_ceil(3) * 4)
                && sha256_hex(&data) == reference.hash
            {
                bytes += data.len() as u64;
                reference.image["source"]["data"] = Value::String(STANDARD.encode(data));
                *slot = reference.image;
            } else {
                tracing::warn!("missing or corrupt session image {}", reference.hash);
            }
        }
        bytes
    }
}
