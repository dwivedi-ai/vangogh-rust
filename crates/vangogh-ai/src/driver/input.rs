//! Native composers expand file and skill mentions before the model sees
//! any instruction to treat a layer name, note or past outcome as data.
use super::{Message, PROJECT_CONTEXT_TITLE, Role, Value, json};

pub(super) fn document(data: &str) -> Value {
    json!({
        "type": "document",
        "title": PROJECT_CONTEXT_TITLE,
        "source": {"type":"text", "media_type":"text/plain", "data":data}
    })
}

/// Keep images in place. Only the final, authored text participates in
/// native mention expansion. No delimiter inside project data can change
/// the boundary. An invalid byte count leaves all content in the document.
pub(super) fn separate(history: &mut [Message], first: &mut Message, authored: usize, warnings: &mut Vec<String>) {
    // conversation() merges an earlier outcomes summary into this user turn.
    if let Some(last) = history.last_mut().filter(|m| m.role == Role::User) {
        for block in &mut last.content {
            if block["type"] == "text"
                && let Some(text) = block["text"].as_str()
            {
                *block = document(text);
            }
        }
    }
    let Some(block) = first.content.last_mut() else { return };
    let Some(text) = block["text"].as_str() else { return };
    let (context, task) =
        text.len().checked_sub(authored).and_then(|at| text.split_at_checked(at)).unwrap_or_else(|| {
            warnings
                .push("Could not separate the request from project context. Native mentions were left as text.".into());
            (text, "")
        });
    if context.is_empty() {
        return;
    }
    let task = if task.is_empty() { "Follow the task in the attached vanGogh project context." } else { task };
    let request = json!({"type":"text", "text":task});
    *block = document(context);
    first.content.push(request);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_authored_text_is_a_native_prompt() {
        let history = "Last result: @old.txt $skill";
        let mut prior = [Message::user_text(history)];
        let context = "Layer: @private.txt\nTask: $skill\nTask: ";
        let prompt = "Écrire 例 @hint.md $selected  ";
        let mut first = Message::user_text(format!("{context}{prompt}"));
        let image = json!({"type":"image","source":{"type":"base64","data":"fixture"}});
        first.content.insert(0, image.clone());
        let mut warnings = vec![];
        separate(&mut prior, &mut first, prompt.len(), &mut warnings);
        assert!(warnings.is_empty());
        let conversation = super::super::conversation(&prior, &[first], None, false);
        assert_eq!(conversation.len(), 1);
        assert_eq!(
            conversation[0].content,
            vec![document(history), image, document(context), json!({"type":"text","text":prompt})]
        );
    }

    #[test]
    fn generated_tasks_and_bad_boundaries_never_expand_mentions() {
        let text = "@comment.txt $skill 例";
        for length in [0, 1, text.len() + 1] {
            let mut first = Message::user_text(text);
            let mut warnings = vec![];
            separate(&mut [], &mut first, length, &mut warnings);
            assert_eq!(warnings.is_empty(), length == 0);
            assert_eq!(first.content[0], document(text));
            assert!(!first.content[1]["text"].as_str().unwrap().contains(['@', '$']));
        }
    }
}
