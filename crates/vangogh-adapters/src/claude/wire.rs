use crate::messages::*;
use serde_json::Value;
#[cfg(test)]
use serde_json::json;
/// Builds a [`Turn`] from Messages API stream events.
#[derive(Debug, Default)]
pub struct Accumulator {
    blocks: Vec<Value>,
    partial_json: Vec<String>,
    turn: Turn,
}

impl Accumulator {
    /// Feed one SSE `data` payload. Returns a progress event when there is one to show.
    pub fn push(&mut self, event: &Value) -> Result<Option<StreamEvent>, String> {
        let kind = event["type"].as_str().unwrap_or_default();
        match kind {
            "message_start" => {
                if let Ok(u) = serde_json::from_value::<Usage>(event["message"]["usage"].clone()) {
                    self.turn.usage.add(&u);
                }
                if let Some(m) = event["message"]["model"].as_str().filter(|m| !m.is_empty()) {
                    self.turn.model = Some(m.to_string());
                }
            }
            "content_block_start" => {
                let block = event["content_block"].clone();
                let ev = match block["type"].as_str() {
                    Some(kind @ ("tool_use" | "server_tool_use")) => Some(StreamEvent::ToolUseStarted {
                        id: block["id"].as_str().unwrap_or_default().into(),
                        name: block["name"].as_str().unwrap_or_default().into(),
                        // The API runs its own web tools.
                        native: (kind == "server_tool_use").then(|| NativeAction::new(NativeEffect::Web, "Web")),
                    }),
                    Some("thinking") | Some("redacted_thinking") => Some(StreamEvent::Thinking),
                    _ => None,
                };
                self.blocks.push(block);
                self.partial_json.push(String::new());
                return Ok(ev);
            }
            "content_block_delta" => {
                let i = event["index"].as_u64().unwrap_or(self.blocks.len().saturating_sub(1) as u64) as usize;
                let delta = &event["delta"];
                let block = self.blocks.get_mut(i).ok_or("delta for unknown content block")?;
                match delta["type"].as_str() {
                    Some("text_delta") => {
                        let t = delta["text"].as_str().unwrap_or_default();
                        append(&mut block["text"], t);
                        return Ok(Some(StreamEvent::TextDelta(t.to_string())));
                    }
                    Some("input_json_delta") => {
                        self.partial_json[i].push_str(delta["partial_json"].as_str().unwrap_or_default())
                    }
                    Some("thinking_delta") => {
                        append(&mut block["thinking"], delta["thinking"].as_str().unwrap_or_default());
                    }
                    Some("signature_delta") => {
                        let cur = block["signature"].as_str().unwrap_or_default().to_string();
                        block["signature"] = Value::String(cur + delta["signature"].as_str().unwrap_or_default());
                    }
                    _ => {}
                }
            }
            "content_block_stop" => {
                let i = event["index"].as_u64().unwrap_or(self.blocks.len().saturating_sub(1) as u64) as usize;
                if let (Some(block), Some(json)) = (self.blocks.get_mut(i), self.partial_json.get(i))
                    && (block["type"] == "tool_use" || block["type"] == "server_tool_use")
                    && !json.is_empty()
                {
                    // With fine-grained tool streaming the model's JSON can be invalid: keep it
                    // (the API's convention) so the tool call fails and the model tries again,
                    // rather than losing the whole turn.
                    block["input"] = serde_json::from_str(json)
                        .unwrap_or_else(|_| serde_json::json!({ INVALID_JSON: json.as_str() }));
                }
                return Ok(self.blocks.get(i).and_then(super::web::server_result));
            }
            "message_delta" => {
                if let Some(r) = event["delta"]["stop_reason"].as_str() {
                    self.turn.kind = match r {
                        "tool_use" => TurnKind::Tools,
                        "max_tokens" => TurnKind::Truncated,
                        "" => TurnKind::Missing,
                        _ => TurnKind::Answer,
                    };
                }
                if let Ok(u) = serde_json::from_value::<Usage>(event["usage"].clone()) {
                    // message_delta usage is cumulative; take the max to avoid double counting. (Its
                    // input counts only grow past message_start's when server tools ran: claude-adapter's
                    // web rounds report the sum of the CLI's model calls there.)
                    let t = &mut self.turn.usage;
                    t.output_tokens = t.output_tokens.max(u.output_tokens);
                    t.input_tokens = t.input_tokens.max(u.input_tokens);
                    t.cache_read_input_tokens = t.cache_read_input_tokens.max(u.cache_read_input_tokens);
                    t.cache_creation_input_tokens = t.cache_creation_input_tokens.max(u.cache_creation_input_tokens);
                }
            }
            "error" => return Err(event["error"]["message"].as_str().unwrap_or("stream error").to_string()),
            _ => {} // message_stop, ping
        }
        Ok(None)
    }

    pub fn finish(mut self) -> Turn {
        self.turn.content = self.blocks;
        self.turn
    }
}

/// Split an SSE byte buffer into complete events' `data` payloads, keeping the incomplete tail.
/// Like [`drain_sse`], over raw bytes: a multi-byte character split across network chunks stays
/// whole, because only complete events (ending in a blank line) are decoded (H1 S8: it became
/// U+FFFD inside text and tool inputs).
/// Add a streamed piece to a block's text in place (copying the whole block on every piece made
/// long replies quadratic). A missing or non-string field starts as the piece.
fn append(field: &mut Value, piece: &str) {
    match field {
        Value::String(s) => s.push_str(piece),
        other => *other = Value::String(piece.to_string()),
    }
}

pub fn drain_sse_bytes(buf: &mut Vec<u8>) -> Vec<String> {
    let mut out = vec![];
    while let Some(end) = buf.windows(2).position(|w| w == b"\n\n") {
        let raw: Vec<u8> = buf.drain(..end + 2).collect();
        let mut text = String::from_utf8_lossy(&raw).into_owned();
        out.extend(drain_sse(&mut text));
    }
    out
}

pub fn drain_sse(buf: &mut String) -> Vec<String> {
    let mut out = vec![];
    while let Some(end) = buf.find("\n\n") {
        let raw: String = buf.drain(..end + 2).collect();
        let data: Vec<&str> = raw.lines().filter_map(|l| l.strip_prefix("data:")).map(str::trim_start).collect();
        if !data.is_empty() {
            out.push(data.join("\n"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_split_across_chunks_stays_whole() {
        let event = "data: {\"text\":\"Café 日本\"}\n\n".as_bytes();
        let cut = event.iter().position(|b| *b == 0xC3).unwrap() + 1; // inside "é"
        let mut buf = event[..cut].to_vec();
        assert!(drain_sse_bytes(&mut buf).is_empty());
        buf.extend_from_slice(&event[cut..]);
        assert_eq!(drain_sse_bytes(&mut buf), vec!["{\"text\":\"Café 日本\"}".to_string()]);
        assert!(buf.is_empty());
    }

    #[test]
    fn accumulates_text_and_tool_use_from_stream() {
        let mut buf = String::new();
        buf.push_str("event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":10}}}\n\n");
        buf.push_str("data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n");
        buf.push_str("data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hi \"}}\n\n");
        buf.push_str("data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"there\"}}\n\n");
        buf.push_str("data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"tool_use\",\"id\":\"t1\",\"name\":\"frame_create\",\"input\":{}}}\n\n");
        buf.push_str("data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"device\\\":\"}}\n\n");
        buf.push_str("data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"\\\"phone\\\"}\"}}\n\n");
        buf.push_str("data: {\"type\":\"content_block_stop\",\"index\":1}\n\n");
        buf.push_str("data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"},\"usage\":{\"output_tokens\":7}}\n\ndata: {\"type\":\"mess");
        let mut acc = Accumulator::default();
        let mut events = vec![];
        for d in drain_sse(&mut buf) {
            if let Some(e) = acc.push(&serde_json::from_str(&d).unwrap()).unwrap() {
                events.push(e);
            }
        }
        assert_eq!(buf, "data: {\"type\":\"mess", "incomplete tail kept");
        let turn = acc.finish();
        assert_eq!(turn.text(), "Hi there");
        assert_eq!(turn.kind, crate::messages::TurnKind::Tools);
        assert_eq!((turn.usage.input_tokens, turn.usage.output_tokens), (10, 7));
        assert_eq!(
            turn.tool_uses(),
            vec![ToolUse { id: "t1".into(), name: "frame_create".into(), input: json!({"device": "phone"}) }]
        );
        assert!(events.contains(&StreamEvent::ToolUseStarted {
            id: "t1".into(),
            name: "frame_create".into(),
            native: None
        }));
    }

    #[test]
    fn invalid_tool_input_json_is_kept_for_the_tool_to_refuse() {
        let mut acc = Accumulator::default();
        for e in [
            serde_json::json!({"type": "message_start", "message": {"usage": {"input_tokens": 1}}}),
            serde_json::json!({"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "id": "t", "name": "f", "input": {}}}),
            serde_json::json!({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": "{\"x\": "}}),
            serde_json::json!({"type": "content_block_stop", "index": 0}),
        ] {
            acc.push(&e).unwrap();
        }
        assert_eq!(acc.blocks[0]["input"], serde_json::json!({ INVALID_JSON: "{\"x\": " }));
    }
}
