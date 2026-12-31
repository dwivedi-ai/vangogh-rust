//! Only the run's copy of a finding is filtered. The editor and the
//! reviewer keep the complete measurements, even on a restricted run.
use super::RunConfig;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use vangogh_doc::{Doc, layout::FreeStack};
use vangogh_lint::Finding;
use vangogh_schema::{NodeId, NodeKind};

/// Index a large selection once instead of scanning it for every fix argument.
pub(super) fn within(doc: &Doc, roots: Option<&[NodeId]>) -> impl Fn(NodeId) -> bool {
    let roots = roots.map(|ids| ids.iter().copied().collect::<HashSet<_>>());
    move |id| roots.as_ref().is_none_or(|set| set.contains(&id) || doc.ancestors(id).any(|a| set.contains(&a)))
}

fn id(v: &Value) -> Option<NodeId> {
    v.as_str()?.parse().ok()
}

pub(crate) fn hide_unreadable(doc: &Doc, cfg: &RunConfig, findings: &mut Vec<Finding>) {
    if cfg.read_roots.is_none() && cfg.write_scope.is_empty() {
        return;
    }
    let read = within(doc, cfg.read_roots.as_deref());
    let write = within(doc, (!cfg.write_scope.is_empty()).then_some(&cfg.write_scope));
    let editable = |id| read(id) && write(id);
    // An endpoint's evidence is its whole export composed: every layer of
    // its screen, or of its page. A reader must be able to read all of it.
    if cfg.read_roots.is_some() {
        findings.retain(|f| f.rule != "structure/hidden-arrowhead" || read(f.screen_id.unwrap_or(f.page_id)));
    }
    let mut tails = HashMap::<NodeId, HashSet<NodeId>>::new();
    for f in findings {
        // A run can inspect a whole page but edit only its selection. Check
        // both the supplied arguments and any implicit translation targets.
        if let Some(fix) = &f.fix {
            let allowed = editable(f.node_id)
                && (cfg.read_roots.is_none() || crate::agent::hidden_ref(doc, &fix.args, &read).is_none())
                && (fix.command != "node.setStackGaps"
                    || doc.get(f.node_id).and_then(|n| n.parent).is_some_and(|parent| {
                        editable(parent)
                            || tails
                                .entry(parent)
                                .or_insert_with(|| {
                                    let Some(stack) = FreeStack::current(doc, parent) else { return HashSet::new() };
                                    stack.items.iter().rev().map(|item| item.0).take_while(|id| editable(*id)).collect()
                                })
                                .contains(&f.node_id)
                    }));
            if !allowed {
                f.fix = None;
            }
        }
        if cfg.read_roots.is_some() {
            hide_sources(doc, f, &read);
        }
    }
}

fn hide_sources(doc: &Doc, f: &mut Finding, readable: &impl Fn(NodeId) -> bool) {
    let hidden = |v: &Value| id(v).is_some_and(|v| !readable(v));
    if hidden(&f.data["clippedBy"]) {
        f.message = if f.data["padding"] == true {
            "This text extends into the padding of a frame outside the read scope. Check its spacing."
        } else {
            "A frame outside the read scope clips this text. Check its position and wrapping."
        }
        .into();
        f.data["clippedBy"] = Value::Null;
    }
    if hidden(&f.data["previous"]) {
        f.message = "The gap before this layer is off the spacing scale. Check the adjacent layers together.".into();
        for key in ["previous", "gap", "suggested"] {
            f.data[key] = Value::Null;
        }
        f.fix = None;
    }
    if hidden(&f.data["parent"]) {
        f.data["parent"] = Value::Null;
    }
    if let Some(main) = id(&f.data["component"])
        && (!readable(main)
            || doc
                .get(main)
                .and_then(|n| n.parent)
                .and_then(|p| doc.get(p))
                .is_some_and(|p| p.kind == NodeKind::ComponentSet && !readable(p.id)))
    {
        f.message =
            "This detached copy no longer follows its main component. Check whether it should be an instance.".into();
        f.data["component"] = Value::Null;
        f.data["componentName"] = Value::Null;
    }
    if hidden(&f.data["libraryComponent"]) {
        f.message = "This local component shares its name with a library component. Check whether it should receive updates from the library.".into();
        f.data["libraryComponent"] = Value::Null;
        f.data["library"] = Value::Null;
    }
    if hidden(&f.data["backgroundNode"]) {
        let what = match f.data.get("reason").and_then(Value::as_str) {
            Some("gradient") => "a gradient",
            Some("image") => "an image",
            Some("blendMode") => "a layer with a blend mode",
            _ => "a layer",
        };
        f.message = format!(
            "Can't verify the contrast of this text: it sits on {what} outside what this project lets the AI \
             read. Check it by eye, or put a solid backdrop behind the text."
        );
        f.data["backgroundNode"] = Value::Null;
    }
    if f.data["backgroundLayers"].as_array().is_some_and(|layers| layers.iter().any(hidden)) {
        let required = f.data.get("required").unwrap_or(&f.data["minContrast"]);
        f.message = format!(
            "Contrast against a background outside the read scope is {}:1. Aim for at least {required}:1.",
            f.data["ratio"]
        );
        for key in ["background", "backgroundLayers", "backgrounds", "effectiveColor", "color", "fill"] {
            if let Some(value) = f.data.get_mut(key) {
                *value = Value::Null;
            }
        }
        if f.fix.as_ref().is_some_and(|fix| !fix.available) {
            f.fix = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use vangogh_commands::Registry;
    use vangogh_doc::{Actor, IdGen};

    fn stack() -> (Doc, NodeId, Vec<NodeId>) {
        let mut doc = Doc::new_with_page("Test");
        let mut ids = IdGen::for_session(2, &doc);
        let markup = r#"<Frame name="Private container" w=140 h=160>
            <Rect name="Private start" y=0 w=50 h=20/>
            <Rect name="Visible" y=31 w=50 h=20/>
            <Rect name="Private next" y=62 w=50 h=20/>
            <Rect name="Private end" y=93 w=50 h=20/>
        </Frame>"#;
        let (_, selection) = Registry::standard()
            .exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({ "markup": markup }))
            .unwrap();
        let frame = selection.unwrap()[0];
        let kids = doc.children(frame).to_vec();
        (doc, frame, kids)
    }

    #[test]
    fn stack_fixes_require_the_entire_moved_suffix_even_when_the_run_can_read_more() {
        let (doc, frame, kids) = stack();
        let mut cfg = RunConfig::new("m");
        cfg.lint.spacing.base = 4.0;
        let mut inspect = |selected: &[NodeId]| {
            cfg.write_scope = selected.to_vec();
            let (ok, text) =
                crate::lint::run(&doc, &cfg, &json!({"scope":[frame],"rules":["consistency/off-scale-spacing"]}));
            assert!(ok && text.contains("3 warnings"), "{text}");
            text
        };
        let one = inspect(&kids[1..2]);
        assert!(one.contains("0 with a fix") && !one.contains("Option:"), "{one}");
        let tail = inspect(&kids[2..]);
        assert!(tail.contains("2 with a fix") && tail.matches("node_setStackGaps").count() == 2, "{tail}");
        let whole = inspect(&[frame]);
        assert!(whole.contains("3 with a fix") && whole.matches("node_setStackGaps").count() == 3, "{whole}");
    }

    #[test]
    fn whole_screen_verification_cannot_identify_hidden_neighbors_or_smuggle_ids_in_fix_args() {
        let (doc, frame, kids) = stack();
        let mut cfg = RunConfig::new("m");
        cfg.lint.spacing.base = 4.0;
        cfg.read_roots = Some(vec![kids[1]]);
        cfg.write_scope = vec![kids[1]];
        let (_, text) = crate::lint::run(&doc, &cfg, &json!({}));
        assert!(text.contains("off-scale-spacing") && !text.contains("Private") && !text.contains("Option:"), "{text}");
        let mut findings = vangogh_lint::lint(&doc, None, &cfg.lint, &());
        findings.retain(|f| f.node_id == kids[1] && f.rule == "consistency/off-scale-spacing");
        assert_eq!(findings.len(), 1);
        let mut extra = findings[0].clone();
        extra.data = json!({});
        extra.message = "Apply a correction".into();
        let fix = extra.fix.as_mut().unwrap();
        fix.command = "markup.apply".into();
        fix.args = json!({"markup":format!(r#"<Rect id="{}"/>"#,kids[3])});
        findings.push(extra);
        hide_unreadable(&doc, &cfg, &mut findings);
        for f in findings {
            assert!(f.fix.is_none() && !f.message.contains("Private"), "{f:?}");
            for id in [frame, kids[0], kids[2], kids[3]] {
                assert!(!f.data.to_string().contains(&id.to_string()));
            }
        }
    }

    #[test]
    fn hidden_background_colors_and_source_component_names_stay_in_the_reviewers_report() {
        let (mut doc, _, kids) = stack();
        let mut ids = IdGen::for_session(3, &doc);
        let registry = Registry::standard();
        let (_,created) = registry.exec(&mut doc,&mut ids,Actor::System,"markup.apply",
            json!({"markup":r##"<Frame name="Backdrop" w=160 h=70 fill="#FFEEEC"><Text x=8 y=8 size=16 fill="#CCC">Visible</Text></Frame>"##})).unwrap();
        let backdrop = created.unwrap()[0];
        let text = doc.children(backdrop)[0];
        let mut cfg = RunConfig::new("m");
        cfg.read_roots = Some(vec![text]);
        cfg.write_scope = vec![text];
        let mut findings = vangogh_lint::lint(&doc, Some(&[text]), &cfg.lint, &());
        findings.retain(|f| f.rule == "contrast/text");
        assert_eq!(findings.len(), 1);
        let mut detached = findings[0].clone();
        detached.rule = "consistency/detached-instance".into();
        detached.message = "A copy of Private start".into();
        detached.data = json!({"component":kids[0],"componentName":"Private start"});
        detached.fix = None;
        findings.push(detached);
        let reviewer = findings.clone();
        hide_unreadable(&doc, &cfg, &mut findings);
        assert!(reviewer[0].message.contains("#FFEEEC"));
        assert!(findings[0].message.contains("Contrast") && findings[0].fix.is_some());
        assert!(!findings[0].message.contains("#FFEEEC") && findings[0].data["backgroundLayers"].is_null());
        assert!(!serde_json::to_string(&findings[1]).unwrap().contains("Private start"));
        assert!(findings[1].data["component"].is_null());
    }
}
