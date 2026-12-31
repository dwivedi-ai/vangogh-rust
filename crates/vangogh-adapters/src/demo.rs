//! An offline stand-in for Claude, for development and end-to-end tests of the AI workflow
//! (`vangogh-server --ai-demo`). It makes no network calls and costs nothing.
//!
//! It is stateless: each response is derived from the request (how many assistant turns came
//! before, the scope note and the `<design>` outline in the first user message), so concurrent
//! runs and follow-ups behave predictably. A run:
//!
//! 1. reads the scope with `get_outline`;
//! 2. makes one small, visible change per target (frames get a note, text gets bolder, shapes get
//!    a new fill and rounder corners) — or only answers if the prompt is a question (ends in `?`);
//! 3. calls `finish` with a one-line summary.
//!
//! A code run (Interact, the code agent's tools): it searches the code for each comment's element
//! text, marks that text with " ✓" where it found it, replies to every comment and finishes.
//!
//! Prompts for end-to-end tests: "Delete …" suggests deleting the targets (a destructive,
//! gated suggestion); "Keep working …" reads the layers, then keeps working until it is stopped
//! (so a test can see and stop a running run without racing it).

use crate::messages::{Request, Role, StreamEvent, Turn, Usage};
use serde_json::{Value, json};
use std::time::Duration;

pub struct DemoProvider {
    /// Pause before each response, so live progress is visible in the UI.
    pub delay: Duration,
}

/// The offline demo for development and end-to-end tests: canned edits, no network.
pub fn install() -> vangogh_runtime::controls::Installation {
    let provider = crate::provider::Provider::new(DemoProvider::default());
    vangogh_runtime::controls::Installation::embedded(std::sync::Arc::new(provider), "Scripted replies for testing.")
}

impl Default for DemoProvider {
    fn default() -> Self {
        DemoProvider { delay: Duration::from_millis(700) }
    }
}

const ACCENT: &str = "#5298ED";
/// The note's text colour: readable on white (6.4:1), so the demo's own edit passes the
/// acceptance check at finish.
const NOTE: &str = "#1F5FAD";

/// The model the demo answers as, and the context window it reports for it.
pub const MODEL: &str = "vangogh-demo";
pub const CONTEXT_WINDOW: u64 = 200_000;

/// A layer named in the outline: (id, tag).
#[derive(Debug, Clone, PartialEq)]
struct Layer {
    id: String,
    tag: String,
}

impl DemoProvider {
    pub async fn next(&self, req: &Request, on_event: &mut (dyn FnMut(StreamEvent) + Send)) -> Turn {
        let delay = if keeps_working(req) { KEEP_WORKING } else { self.delay };
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        let turn = respond(req);
        let text = turn.text();
        if !text.is_empty() {
            on_event(StreamEvent::TextDelta(text));
        }
        for t in turn.tool_uses() {
            on_event(StreamEvent::ToolUseStarted { id: t.id, name: t.name, native: None });
        }
        turn
    }
}

/// How long a "Keep working …" run takes over each turn after its first: longer than any test.
const KEEP_WORKING: Duration = Duration::from_secs(600);

fn first_text(req: &Request) -> String {
    req.messages
        .first()
        .and_then(|m| m.content.iter().rev().find_map(|b| b["text"].as_str()))
        .unwrap_or_default()
        .to_string()
}

/// The person's current request: after the host's `Task: ` label, and after the host's "Current
/// request" line when a handoff quotes earlier requests above it (`vangogh-server/src/handoff.rs`).
/// A quoted request is background, never the task.
fn task(first: &str) -> String {
    let current = first.rsplit("\nCurrent request from the designer\n").next().unwrap_or_default();
    current.rsplit("Task: ").next().unwrap_or_default().trim().to_string()
}

/// A "Keep working …" run past its first turn (it has read the layers and is now busy).
fn keeps_working(req: &Request) -> bool {
    !req.tools.is_empty()
        && req.messages.iter().any(|m| m.role == Role::Assistant)
        && task(&first_text(req)).to_lowercase().starts_with("keep working")
}

fn respond(req: &Request) -> Turn {
    let first = first_text(req);
    // A request without tools asks for prose (a session handoff, S4.3): answer it in words.
    if req.tools.is_empty() {
        let lines = first.lines().filter(|l| l.starts_with("Person: ")).count();
        return Turn {
            content: vec![
                json!({ "type": "text", "text": format!("(Demo AI) Handoff: this session made {lines} requests; the facts below list what was decided. Connect claude-adapter for a real summary.") }),
            ],
            kind: crate::messages::TurnKind::Answer,
            ..base(1)
        };
    }
    let prior = req.messages.iter().filter(|m| m.role == Role::Assistant).count();
    // The driver returns the successful finish receipt once, including
    // after a research or Lens task. No further tools may be requested.
    if crate::messages::closes_a_run(req) {
        return Turn { content: vec![], kind: crate::messages::TurnKind::Answer, ..base(prior + 1) };
    }
    // Research sessions (S4.6c): a plan, then one note per question — offline, marked as the demo's.
    if req.tools.iter().any(|t| t.name == "propose_plan") {
        return research_plan(prior);
    }
    if req.tools.iter().any(|t| t.name == "save_note") {
        return research_notes(prior, &first);
    }
    if req.tools.iter().any(|t| t.name == "edit_file") {
        return code_run(req, prior, &first);
    }
    let prompt = task(&first);
    // A refused finish (the check listed problems the edits add): like a model that keeps its
    // choice, it finishes again and hands what it kept to a person.
    if let Some(summary) = refused_finish(req) {
        let remaining = ["Kept as made (a demo edit): what the check listed. A person decides."];
        return tool_turn(prior + 1, "", vec![("finish", json!({ "summary": summary, "remaining": remaining }))]);
    }
    let layers = outline_layers(&first);
    let targets = targets(&first, &layers);
    let question = prompt.ends_with('?');
    let n = prior + 1;
    match prior {
        0 => tool_turn(n, "Let me look at the layers first.", vec![("get_outline", json!({}))]),
        1 if question => Turn {
            content: vec![json!({ "type": "text", "text": answer(&prompt, &targets) })],
            kind: crate::messages::TurnKind::Answer,
            ..base(n)
        },
        1 => {
            let calls: Vec<(&str, Value)> = targets.iter().flat_map(|l| edits(l, &prompt)).collect();
            if calls.is_empty() {
                return tool_turn(n, "", vec![("finish", json!({ "summary": "Nothing in scope to change." }))]);
            }
            tool_turn(n, "", calls)
        }
        2 => tool_turn(n, "", vec![("finish", json!({ "summary": summary(&targets) }))]),
        _ => Turn {
            content: vec![json!({ "type": "text", "text": "Done." })],
            kind: crate::messages::TurnKind::Answer,
            ..base(n)
        },
    }
}

/// The comments of a code run's task: (id, the element's text, if given).
fn code_comments(first: &str) -> Vec<(String, Option<String>)> {
    first
        .split("<comment id=\"")
        .skip(1)
        .filter_map(|chunk| {
            let id = chunk.split('"').next()?.to_string();
            let body = chunk.split("</comment>").next().unwrap_or_default();
            let text = body.split("The element's text: “").nth(1).and_then(|t| t.split('”').next()).map(str::to_string);
            Some((id, text.filter(|t| !t.is_empty() && !t.contains('\n'))))
        })
        .collect()
}

/// The summary of the finish the last response's results refused, if they refused one.
fn refused_finish(req: &Request) -> Option<String> {
    let n = req.messages.len();
    let (asked, answered) = (req.messages.get(n.checked_sub(2)?)?, req.messages.last()?);
    let call = asked.content.iter().find(|b| b["type"] == "tool_use" && b["name"] == "finish")?;
    let refused = answered.content.iter().any(|b| b["tool_use_id"] == call["id"] && b["is_error"] == true);
    refused.then(|| call["input"]["summary"].as_str().unwrap_or("Done.").to_string())
}

/// A code run: search for each comment's element text, mark it where found, reply, finish.
fn code_run(req: &Request, prior: usize, first: &str) -> Turn {
    let n = prior + 1;
    let comments = code_comments(first);
    match prior {
        0 => {
            let calls: Vec<(&str, Value)> = comments
                .iter()
                .filter_map(|(_, text)| text.as_ref().map(|t| ("search_code", json!({ "pattern": t }))))
                .collect();
            if calls.is_empty() {
                return code_replies(n, &comments, &[]);
            }
            tool_turn(n, "Let me find these elements in the code.", calls)
        }
        1 => {
            // The searches' answers, in order: the first file each text was found in.
            let results: Vec<String> = req
                .messages
                .last()
                .map(|m| {
                    m.content
                        .iter()
                        .filter(|b| b["type"] == "tool_result")
                        .map(|b| b["content"][0]["text"].as_str().unwrap_or_default().to_string())
                        .collect()
                })
                .unwrap_or_default();
            let mut found = results.iter();
            let mut edits = vec![];
            for (id, text) in &comments {
                let Some(text) = text else { continue };
                let Some(hit) = found.next() else { break };
                let Some(path) =
                    hit.lines().next().and_then(|l| l.split(':').next()).filter(|p| !p.starts_with("no matches"))
                else {
                    continue;
                };
                edits.push((id.clone(), path.to_string(), text.clone()));
            }
            code_replies(n, &comments, &edits)
        }
        _ => Turn {
            content: vec![json!({ "type": "text", "text": "Done." })],
            kind: crate::messages::TurnKind::Answer,
            ..base(n)
        },
    }
}

/// Edits (comment, path, text), a reply to every comment, and finish, in one turn.
fn code_replies(n: usize, comments: &[(String, Option<String>)], edits: &[(String, String, String)]) -> Turn {
    let mut calls: Vec<(&str, Value)> = vec![];
    for (id, path, text) in edits {
        calls.push((
            "edit_file",
            json!({ "path": path, "old_text": text, "new_text": format!("{text} ✓"), "comment": id }),
        ));
    }
    for (id, _) in comments {
        let reply = match edits.iter().find(|(c, _, _)| c == id) {
            Some((_, path, _)) => {
                format!("(Demo AI) Marked the element in `{path}` with a ✓. Connect claude-adapter for real changes.")
            }
            None => "(Demo AI) I couldn't find this element's text in the code.".to_string(),
        };
        calls.push(("reply", json!({ "comment": id, "text": reply })));
    }
    calls.push(("finish", json!({ "summary": format!("(Demo AI) Worked through {} comment(s).", comments.len()) })));
    tool_turn(n, "", calls)
}

/// A research plan run: three generic questions (it read nothing), then finish.
fn research_plan(prior: usize) -> Turn {
    let n = prior + 1;
    match prior {
        0 => tool_turn(
            n,
            "Let me plan the research.",
            vec![(
                "propose_plan",
                json!({
                    "questions": [
                        "Who comes to this project first, and what do they come to do?",
                        "What do comparable projects do well here?",
                        "Which readability and accessibility findings apply to its pages?",
                    ],
                    "perspectives": ["first-time visitor", "accessibility"]
                }),
            )],
        ),
        _ => tool_turn(
            n,
            "",
            vec![("finish", json!({ "summary": "(Demo AI) Proposed a plan of 3 questions. Edit them, then Start." }))],
        ),
    }
}

/// A research run: one note per planned question (`R1. …` lines), then finish. No web.
fn research_notes(prior: usize, first: &str) -> Turn {
    let n = prior + 1;
    let questions: Vec<&str> = first
        .lines()
        .filter_map(|l| {
            let (num, q) = l.split_once(". ")?;
            (num.len() >= 2 && num.starts_with('R') && num[1..].chars().all(|c| c.is_ascii_digit())).then_some(q)
        })
        .collect();
    match prior {
        0 if !questions.is_empty() => tool_turn(
            n,
            "",
            questions
                .iter()
                .map(|q| {
                    (
                        "save_note",
                        json!({
                            "title": format!("Demo: {}", q.trim_end_matches('?')),
                            "question": q,
                            "answer": "(Demo AI) No research was done: connect claude-adapter for real notes.",
                            "findings": [{ "finding": "The demo AI searches nothing.", "grade": "J", "source": "VanGogh demo AI", "soWhat": "Treat this note as a placeholder." }],
                            "confidence": "very low"
                        }),
                    )
                })
                .collect(),
        ),
        _ => tool_turn(n, "", vec![("finish", json!({ "summary": format!("(Demo AI) Saved {} placeholder notes.", questions.len()) }))]),
    }
}

fn base(n: usize) -> Turn {
    Turn {
        // Shaped like Claude's: most of the prompt comes from the cache after the first turn.
        usage: Usage {
            input_tokens: 900 + 120 * n as u64,
            cache_read_input_tokens: 11_000 * (n as u64 - 1),
            output_tokens: 60 + 15 * n as u64,
            ..Default::default()
        },
        model: Some(MODEL.into()),
        session_id: Some(format!("demo-{}", ulid::Ulid::generate())),
        ..Default::default()
    }
}

fn tool_turn(n: usize, text: &str, calls: Vec<(&str, Value)>) -> Turn {
    let mut content = vec![];
    if !text.is_empty() {
        content.push(json!({ "type": "text", "text": text }));
    }
    for (i, (name, input)) in calls.into_iter().enumerate() {
        content.push(json!({ "type": "tool_use", "id": format!("demo-{n}-{i}"), "name": name, "input": input }));
    }
    Turn { content, kind: crate::messages::TurnKind::Tools, ..base(n) }
}

/// Every `<Tag id="…"` in the `<design>` outline, in document order.
fn outline_layers(first: &str) -> Vec<Layer> {
    let design = first.split("<design>").nth(1).and_then(|s| s.split("</design>").next()).unwrap_or_default();
    design
        .lines()
        .filter_map(|line| {
            let line = line.trim_start().strip_prefix('<')?;
            let (tag, rest) = line.split_once(' ')?;
            let id = rest.strip_prefix("id=\"")?.split('"').next()?;
            Some(Layer { id: id.to_string(), tag: tag.to_string() })
        })
        .collect()
}

/// The scope's layers, or (whole-file runs) the first screen.
fn targets(first: &str, layers: &[Layer]) -> Vec<Layer> {
    let marker = "You may only change these layers and their contents: ";
    if let Some(list) = first.split(marker).nth(1).and_then(|s| s.split(".\n").next()) {
        return list
            .split(", ")
            .map(|id| id.trim().trim_end_matches('.'))
            .filter_map(|id| layers.iter().find(|l| l.id == id).cloned())
            .collect();
    }
    layers.iter().find(|l| l.tag == "Screen").cloned().into_iter().collect()
}

/// A hex color mentioned in the prompt, if any.
fn prompt_color(prompt: &str) -> Option<String> {
    prompt.split(|c: char| c.is_whitespace() || c == ',' || c == '.').find_map(|w| {
        let hex = w.strip_prefix('#')?;
        (matches!(hex.len(), 3 | 6) && hex.chars().all(|c| c.is_ascii_hexdigit())).then(|| format!("#{hex}"))
    })
}

fn edits(l: &Layer, prompt: &str) -> Vec<(&'static str, Value)> {
    let color = prompt_color(prompt).unwrap_or_else(|| ACCENT.to_string());
    let ids = json!([l.id]);
    // "Delete …" deletes the targets: a destructive suggestion (the review's hold to confirm).
    if prompt.to_lowercase().starts_with("delete") {
        return vec![("node_delete", json!({ "ids": ids }))];
    }
    match l.tag.as_str() {
        "Screen" | "Frame" => vec![(
            "text_create",
            json!({ "parent": l.id, "characters": "Suggested by VanGogh AI", "x": 24, "y": 24, "fontSize": 14, "fill": prompt_color(prompt).unwrap_or_else(|| NOTE.to_string()) }),
        )],
        "Text" => vec![("text_setStyle", json!({ "ids": ids, "fontWeight": 700 }))],
        "Rect" | "Ellipse" => {
            let mut calls = vec![("node_setFill", json!({ "ids": ids, "color": color }))];
            if l.tag == "Rect" {
                calls.push(("node_setCornerRadius", json!({ "ids": ids, "radius": 12 })));
            }
            calls
        }
        _ => vec![],
    }
}

fn summary(targets: &[Layer]) -> String {
    match targets {
        [] => "Nothing in scope to change.".into(),
        [one] => format!("Demo AI: made a small visible change to {} {}.", one.tag.to_lowercase(), one.id),
        many => format!("Demo AI: made a small visible change to {} layers.", many.len()),
    }
}

fn answer(prompt: &str, targets: &[Layer]) -> String {
    let what = match targets {
        [] => "this file".to_string(),
        [one] => format!("the {} {}", one.tag.to_lowercase(), one.id),
        many => format!("{} layers", many.len()),
    };
    format!("(Demo AI) You asked: “{prompt}” I looked at {what}. Connect claude-adapter for real answers.")
}

#[async_trait::async_trait]
impl crate::provider::Adapter for DemoProvider {
    fn id(&self) -> &'static str {
        "demo"
    }
    fn label(&self) -> &'static str {
        "Demo"
    }
    fn default_model(&self) -> &'static str {
        "vangogh-demo"
    }
    fn capabilities(&self) -> crate::provider::Capabilities {
        crate::provider::Capabilities {
            resume: true,
            close: crate::provider::Close::Acknowledge,
            replay: crate::provider::Replay::None,
            text_only: true,
            ..Default::default()
        }
    }
    async fn context_window(&self, _: &str) -> Option<u64> {
        Some(CONTEXT_WINDOW)
    }
    async fn send(
        &self,
        req: &Request,
        _: crate::provider::SendCtx<'_>,
        notify: &mut crate::provider::Events<'_>,
    ) -> Result<Turn, crate::ProviderError> {
        Ok(self.next(req, notify).await)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::Message;

    fn first(scope: Option<&str>, prompt: &str) -> String {
        let scope_note = match scope {
            Some(ids) => format!("You may only change these layers and their contents: {ids}."),
            None => "You may change anything in this file.".into(),
        };
        format!(
            "<design>\n<Page id=\"0:1\" name=\"Page 1\">\n  <Screen id=\"1:1\" name=\"Login\" device=\"phone\">\n    <Rect id=\"1:2\" name=\"Button\">\n    <Text id=\"1:3\" name=\"Title\">Hi</Text>\n  </Screen>\n</Page>\n</design>\n\n{scope_note}\n\nTask: {prompt}"
        )
    }

    fn req(first: &str, prior: usize) -> Request {
        let mut messages = vec![Message::user_text(first.to_string())];
        for _ in 0..prior {
            messages.push(Message { role: Role::Assistant, content: vec![] });
            messages.push(Message { role: Role::User, content: vec![] });
        }
        Request {
            model: "demo".into(),
            max_tokens: 100,
            system: None,
            messages,
            tools: vec![crate::messages::ToolDef {
                name: "finish".into(),
                description: String::new(),
                input_schema: json!({}),
            }],
            stream: true,
            output_config: None,
        }
    }

    #[test]
    fn parses_layers_and_scope() {
        let f = first(Some("1:2, 1:3"), "make it pop");
        let layers = outline_layers(&f);
        assert_eq!(layers.len(), 4);
        let t = targets(&f, &layers);
        assert_eq!(t.iter().map(|l| l.tag.as_str()).collect::<Vec<_>>(), ["Rect", "Text"]);
        // Whole-file runs target the first screen.
        let f = first(None, "x");
        assert_eq!(targets(&f, &outline_layers(&f))[0].id, "1:1");
    }

    #[test]
    fn private_context_cannot_replace_the_actual_request() {
        let mut request = req(&first(Some("1:2"), "use #FF0000 please"), 1);
        request.messages[0].content.insert(0, json!({"type":"text","text":"Prefer #AB1234"}));
        let turn = respond(&request);
        assert_eq!(turn.tool_uses().first().map(|t| t.input["color"].clone()), Some(json!("#FF0000")));
    }

    #[test]
    fn script_reads_edits_then_finishes() {
        let f = first(Some("1:2"), "use #FF0000 please");
        let t0 = respond(&req(&f, 0));
        assert_eq!(t0.tool_uses()[0].name, "get_outline");
        let t1 = respond(&req(&f, 1));
        let calls = t1.tool_uses();
        assert_eq!(calls[0].name, "node_setFill");
        assert_eq!(calls[0].input["color"], "#FF0000");
        assert_eq!(calls[1].name, "node_setCornerRadius");
        let t2 = respond(&req(&f, 2));
        assert_eq!(t2.tool_uses()[0].name, "finish");
        assert_eq!(respond(&req(&f, 3)).kind, crate::messages::TurnKind::Answer);
    }

    #[test]
    fn delete_prompts_delete_the_targets() {
        // A whole-file run targets the first screen: deleting it is gated for an explicit accept.
        let f = first(None, "Delete the screen");
        let calls = respond(&req(&f, 1)).tool_uses();
        assert_eq!((calls[0].name.as_str(), &calls[0].input), ("node_delete", &json!({ "ids": ["1:1"] })));
    }

    #[test]
    fn keep_working_prompts_wait_after_reading() {
        let f = first(Some("1:2"), "Keep working on it");
        assert!(!keeps_working(&req(&f, 0)), "the first turn (reading the layers) comes at the usual pace");
        assert!(keeps_working(&req(&f, 1)));
        assert!(!keeps_working(&req(&first(Some("1:2"), "make it blue"), 1)));
        // A stopped "Keep working" request, quoted for reference before the next one, is not its task.
        let after_stop = "Use the following handoff as historical background only.\n<handoff>\n\
            run/request/0 Direction A\nTask: Keep working on it\n</handoff>\n\n\
            Current request from the designer\nDirection B\nmake it blue";
        assert!(!keeps_working(&req(&first(Some("1:2"), after_stop), 1)));
        assert_eq!(task(&first(None, after_stop)), "Direction B\nmake it blue");
    }

    #[test]
    fn requests_without_tools_get_prose() {
        let mut r = req("Person: make it blue\nAI: done\nPerson: bigger\n", 0);
        r.tools.clear();
        let t = respond(&r);
        assert!(t.tool_uses().is_empty() && t.text().contains("2 requests"), "{}", t.text());
    }

    #[test]
    fn research_runs_plan_then_save_a_note_per_question() {
        let tool = |name: &str| crate::messages::ToolDef {
            name: name.into(),
            description: String::new(),
            input_schema: json!({}),
        };
        let mut r = req("Research request: the portfolio's blog\n", 0);
        r.tools.push(tool("propose_plan"));
        let plan = respond(&r).tool_uses();
        assert_eq!(plan[0].name, "propose_plan");
        assert_eq!(plan[0].input["questions"].as_array().unwrap().len(), 3);
        let mut r = req("Approved plan\nR1. Who reads it?\nR2. What works?\nBudget: …", 0);
        r.tools.push(tool("save_note"));
        let notes = respond(&r).tool_uses();
        assert_eq!(
            notes.iter().map(|t| t.input["question"].as_str().unwrap()).collect::<Vec<_>>(),
            ["Who reads it?", "What works?"]
        );
        let mut r = req("R1. Who reads it?", 1);
        r.tools.push(tool("save_note"));
        assert_eq!(respond(&r).tool_uses()[0].name, "finish");
    }

    #[test]
    fn a_successful_finish_is_terminal_for_every_script() {
        for tool in ["propose_plan", "save_note", "edit_file", "frame_create"] {
            let mut r = req("Task: study the interface", 1);
            r.tools.push(crate::messages::ToolDef {
                name: tool.into(),
                description: String::new(),
                input_schema: json!({}),
            });
            r.messages[1].content =
                vec![json!({"type":"tool_use", "id":"final", "name":"finish", "input":{"summary":"Done"}})];
            r.messages[2].content = vec![json!({"type":"tool_result", "tool_use_id":"final", "content":"Recorded"})];
            let ack = respond(&r);
            assert!(ack.tool_uses().is_empty(), "{tool}");
            assert_eq!(ack.kind, crate::messages::TurnKind::Answer);
        }
    }

    #[test]
    fn a_refused_finish_is_handed_to_a_person() {
        let mut r = req(&first(Some("1:2"), "make it pop"), 3);
        r.messages[5].content =
            vec![json!({"type":"tool_use", "id":"f", "name":"finish", "input":{"summary":"Made it pop."}})];
        r.messages[6].content =
            vec![json!({"type":"tool_result", "tool_use_id":"f", "is_error":true, "content":"not finished yet"})];
        let again = respond(&r);
        let finish = &again.tool_uses()[0];
        assert_eq!((finish.name.as_str(), &finish.input["summary"]), ("finish", &json!("Made it pop.")));
        assert!(finish.input["remaining"].as_array().is_some_and(|r| !r.is_empty()), "{}", finish.input);
    }

    #[test]
    fn questions_get_an_answer_without_changes() {
        let f = first(Some("1:1"), "what is this?");
        let t1 = respond(&req(&f, 1));
        assert_eq!(t1.kind, crate::messages::TurnKind::Answer);
        assert!(t1.tool_uses().is_empty());
        assert!(t1.text().contains("what is this?"));
    }
}
