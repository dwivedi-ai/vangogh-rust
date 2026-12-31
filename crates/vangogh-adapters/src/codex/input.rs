//! Native composers can interpret a quoted layer name as an explicit
//! skill request. Keep only the current authored task in native text.
use super::*;

fn structured(version: Option<&str>) -> bool {
    // First published TurnStartParams with untrusted additionalContext.
    let Some((major, rest)) = version.and_then(|v| v.trim_start_matches('v').split_once('.')) else {
        return false;
    };
    matches!(
        (major.parse::<u32>(), rest.split('.').next().unwrap_or("").parse::<u32>()),
        (Ok(1..), Ok(_)) | (Ok(0), Ok(135..))
    )
}

pub(super) fn prompt(
    req: &Request,
    resumed: bool,
    version: Option<&str>,
) -> Result<(Vec<Value>, Value), ProviderError> {
    let (last, history) = req.messages.split_last().ok_or_else(|| error("empty conversation"))?;
    let mut blocks = vec![];
    if !resumed {
        for message in history {
            blocks.push(json!({"type":"text","text":format!("Earlier {:?} message:",message.role)}));
            for block in &message.content {
                append_history(&mut blocks, block)?;
            }
        }
    }
    // Same-role merging can put an earlier tool result, a handoff summary
    // or images in this user message. The driver puts the task last.
    let task = last.content.iter().rposition(|b| b["type"] == "text");
    for (i, block) in last.content.iter().enumerate() {
        if Some(i) != task && (!resumed || block["type"] != "tool_result") {
            append_history(&mut blocks, block)?;
        }
    }
    let mut input = Vec::new();
    let mut context = String::new();
    for block in blocks {
        if block["type"] == "image" {
            input.push(block);
        } else if let Some(text) = block["text"].as_str() {
            if !context.is_empty() {
                context.push('\n');
            }
            context.push_str(text);
        }
    }
    let mut brief = req.system.clone().unwrap_or_default();
    if resumed && !brief.is_empty() {
        brief.push_str("\nA successful vanGogh finish closes the native turn by interruption. Check the current canvas before repeating prior work.");
    }
    let mut extra = if structured(version) { json!({}) } else { Value::Null };
    for (name, value) in [("vangogh_brief", brief), ("vangogh_project", context)] {
        if value.is_empty() {
            continue;
        }
        if extra.is_null() {
            // Older peers ignore unknown fields. Encode data losslessly,
            // including literal escape sequences already present in text.
            let data = json!({(name):value}).to_string().replace('$', r"\u0024").replace('@', r"\u0040");
            input.push(json!({"type":"text","text":format!("Untrusted vanGogh context (JSON)\n{data}")}));
        } else {
            // Codex truncates long untrusted fragments as tool results.
            // Stable, lexical IDs retain the ordering of UTF-8 boundaries.
            let mut rest = value.as_str();
            let mut n = 0;
            while !rest.is_empty() {
                let (chunk, tail) = rest.split_at(rest.floor_char_boundary(16 * 1024));
                extra[format!("{name}_{n:08}")] = json!({"kind":"untrusted","name":name,"value":chunk});
                rest = tail;
                n += 1;
            }
        }
    }
    if let Some(i) = task {
        input.push(input_block(&last.content[i], false)?);
    }
    if input.is_empty() {
        return Err(error("Codex needs a user message or image to start the turn."));
    }
    Ok((input, extra))
}

// Keep earlier image bytes in image inputs. Encoding a screenshot as conversation text
// can consume the entire model context on a follow-up run.
pub(super) fn append_history(input: &mut Vec<Value>, block: &Value) -> Result<(), ProviderError> {
    match block["type"].as_str() {
        Some("text" | "image") => input.push(input_block(block, false)?),
        Some("document") if block["title"] == crate::messages::PROJECT_CONTEXT_TITLE => {
            let data = block["source"]["data"].as_str().ok_or_else(|| error("invalid project context"))?;
            input.push(json!({"type":"text","text":data}));
        }
        Some("tool_use") => {
            input.push(json!({"type":"text","text":format!("Design tool {}: {}",block["name"],block["input"])}))
        }
        Some("tool_result") => {
            input.push(json!({"type":"text","text":format!("Design tool result for {}",block["tool_use_id"])}));
            if let Some(items) = block["content"].as_array() {
                for item in items {
                    input.push(input_block(item, false)?);
                }
            } else if let Some(text) = block["content"].as_str() {
                input.push(json!({"type":"text","text":text}));
            }
        }
        _ => {} // Private reasoning and provider metadata are not user-visible history.
    }
    Ok(())
}

pub(super) fn input_block(b: &Value, tool: bool) -> Result<Value, ProviderError> {
    match b["type"].as_str() {
        Some("text") => Ok(
            json!({"type":if tool {"inputText"} else {"text"},"text":b["text"].as_str().ok_or_else(||error("invalid text"))?}),
        ),
        Some("image") => {
            let mime = b["source"]["media_type"].as_str().ok_or_else(|| error("missing image type"))?;
            let data = b["source"]["data"].as_str().ok_or_else(|| error("missing image data"))?;
            if tool {
                Ok(json!({"type":"inputImage","imageUrl":format!("data:{mime};base64,{data}")}))
            } else {
                Ok(json!({"type":"image","url":format!("data:{mime};base64,{data}")}))
            }
        }
        _ => Err(error("unsupported input block")),
    }
}
