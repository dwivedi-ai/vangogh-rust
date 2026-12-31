//! Generated code as a read-only AI tool (`generate_code`, docs/12 F14, TODO P7.4 integration):
//! a layer as HTML/CSS, Tailwind, React, SwiftUI or Compose, or as the UI IR those come from.

use crate::agent::RunConfig;
use serde_json::Value;
use vangogh_codegen::{Options, Target};
use vangogh_doc::Doc;
use vangogh_schema::NodeId;

/// Longest code one answer carries (the model reads it; ask for one layer at a time).
pub const MAX_CHARS: usize = 30_000;

/// The `generate_code` tool's input schema.
pub fn input_schema() -> Value {
    let targets: Vec<String> = Target::ALL.iter().map(|t| t.to_string()).collect();
    serde_json::json!({
        "type": "object",
        "properties": {
            "node": { "type": "string", "description": "The screen, frame or layer to generate code for." },
            "target": { "type": "string", "enum": targets, "description": "Default: react. ir = the UI IR as JSON." }
        },
        "required": ["node"],
        "additionalProperties": false
    })
}

/// Generate code for a layer the run may read. Returns (ok, text for the model).
pub fn run(doc: &Doc, cfg: &RunConfig, input: &Value) -> (bool, String) {
    let Some(id) = input.get("node").and_then(Value::as_str).and_then(|s| s.parse::<NodeId>().ok()) else {
        return (false, "invalid_args: node must be a layer id like \"3:17\"".into());
    };
    if doc.get(id).is_none() {
        return (false, format!("node {id} does not exist"));
    }
    if !cfg.can_read(doc, id) {
        return (false, format!("{id} is outside what this project lets the AI read"));
    }
    let target = match input.get("target").and_then(Value::as_str).unwrap_or("react").parse::<Target>() {
        Ok(t) => t,
        Err(e) => return (false, format!("invalid_args: {e}")),
    };
    // Stored geometry for now: auto layout comes out as computed boxes until the doc-model
    // provider exists (vangogh-codegen README § Integration 4).
    match vangogh_codegen::generate_with(doc.document(), id, target, &Options::default(), &vangogh_codegen::DocProvider)
    {
        Ok(code) if code.chars().count() > MAX_CHARS => {
            let cut: String = code.chars().take(MAX_CHARS).collect();
            (true, format!("{cut}\n… (cut at {MAX_CHARS} characters; generate a smaller layer to see the rest)"))
        }
        Ok(code) => (true, code),
        Err(e) => (false, e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use vangogh_commands::Registry;
    use vangogh_doc::{Actor, IdGen};

    #[test]
    fn layers_become_code_the_run_may_read() {
        let mut doc = Doc::new_with_page("Page 1");
        let mut ids = IdGen::for_session(1, &doc);
        let markup = "<Screen name=\"Login\" device=\"phone\"><Text name=\"Title\" x=24 y=24 size=24>Welcome back</Text></Screen><Screen name=\"Other\" device=\"phone\" x=500/>";
        Registry::standard()
            .exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({ "markup": markup }))
            .unwrap();
        let mut cfg = RunConfig::new("m");
        let (ok, react) = run(&doc, &cfg, &json!({ "node": "1:1" }));
        assert!(ok && react.contains("Welcome back") && react.contains("export"), "{react}");
        let (ok, swift) = run(&doc, &cfg, &json!({ "node": "1:1", "target": "swiftui" }));
        assert!(ok && swift.contains("struct LoginView: View"), "{swift}");
        let (ok, ir) = run(&doc, &cfg, &json!({ "node": "1:2", "target": "ir" }));
        assert!(ok && serde_json::from_str::<Value>(&ir).unwrap()["format"] == "vangogh-ir/1");
        let (ok, e) = run(&doc, &cfg, &json!({ "node": "0:1" }));
        assert!(!ok && e.contains("generate code for a screen"), "pages aren't layers: {e}");
        assert!(!run(&doc, &cfg, &json!({ "node": "1:1", "target": "cobol" })).0);
        assert!(!run(&doc, &cfg, &json!({ "node": "9:9" })).0);
        cfg.read_roots = Some(vec!["1:3".parse().unwrap()]);
        let (ok, e) = run(&doc, &cfg, &json!({ "node": "1:1" }));
        assert!(!ok && e.contains("outside what this project lets the AI read"), "{e}");
    }
}
