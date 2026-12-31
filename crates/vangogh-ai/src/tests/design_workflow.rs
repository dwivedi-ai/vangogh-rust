//! Replay the costly operations in the Home / All Sessions conversation
//! without a network, a native runtime or any of the person's files.
use super::*;
use crate::agent::{Spent, call_tool};
use crate::outline::inspect;
use vangogh_doc::Transaction;
use vangogh_schema::ROOT_ID;

fn add(doc: &mut Doc, reg: &Registry, ids: &mut IdGen, markup: String) -> NodeId {
    let (applied, _) = reg.exec(doc, ids, Actor::System, "markup.apply", json!({"markup":markup})).unwrap();
    applied.changes.created[0]
}

#[test]
fn late_boards_are_visible_in_the_first_request_and_can_be_compared_in_one_call() {
    let mut doc = Doc::new_with_page("Designs");
    let reg = Registry::standard();
    let mut ids = IdGen::for_session(42, &doc);
    for i in 0..80 {
        add(
            &mut doc,
            &reg,
            &mut ids,
            format!(
                r#"<Screen name="Archive {i} draft with a long name" device="phone"><Text>Archived</Text></Screen>"#
            ),
        );
    }
    let home =
        add(&mut doc, &reg, &mut ids, r#"<Screen name="Home" device="phone"><Text>Files</Text></Screen>"#.into());
    let light = add(
        &mut doc,
        &reg,
        &mut ids,
        r##"<Screen name="All Sessions light" device="phone" fill="#FFFFFF"><Text>Light preview</Text></Screen>"##
            .into(),
    );
    let dark = add(
        &mut doc,
        &reg,
        &mut ids,
        r##"<Screen name="All Sessions dark" device="phone" fill="#222222"><Text>Dark preview</Text></Screen>"##.into(),
    );
    let context =
        crate::context::build_first_message(&doc, &[], &[], None, "Group All Sessions by project and preserve Home");
    for s in ["Light preview", "Dark preview", "Files", "view=map offset="] {
        assert!(context.contains(s), "{s}");
    }
    let mut cfg = RunConfig::new("test");
    cfg.recent_targets = vec![doc.children(dark)[0]];
    let followup = crate::context::for_run(&doc, &cfg, "Change that one");
    assert!(followup.contains(&format!("Recent edit in {dark}")) && followup.contains("Dark preview"));
    cfg.read_roots = Some(vec![light]);
    assert!(!crate::context::for_run(&doc, &cfg, "Change that one").contains("Dark preview"));
    let args = json!({"roots":[light,dark],"view":"compare"});
    let report = inspect(&doc, ROOT_ID, &args, None).unwrap();
    assert!(
        report.contains("All Sessions light") && report.contains("All Sessions dark") && report.contains("+fill="),
        "{report}"
    );
    let revision = report.split_whitespace().nth(1).unwrap();
    let request = json!({"roots":[light,dark],"view":"compare","ifRevision":revision});
    assert!(inspect(&doc, ROOT_ID, &request, None).unwrap().starts_with("unchanged"));
    assert!(inspect(&doc, light, &request, Some(&[light])).is_err());
    let visible = inspect(&doc, light, &json!({"view":"map"}), Some(&[light])).unwrap();
    assert!(!visible.contains("dark") && !visible.contains("Designs"));
    assert!(inspect(&doc, light, &json!({"roots":[light,light]}), None).is_err());
    assert!(inspect(&doc, light, &json!({"root":light,"roots":[dark]}), None).is_err());
    // An explicit request must never consult or fall back to a stale default.
    let stale = NodeId::new(99, 99);
    let single = inspect(&doc, stale, &json!({"root":light}), Some(&[light])).unwrap();
    assert!(single.contains("Light preview") && !single.contains("Dark preview"));
    assert!(inspect(&doc, light, &json!({"root":"invalid"}), None).is_err());
    assert!(inspect(&doc, light, &json!({"view":false}), None).is_err());
    let restricted = |id| inspect(&doc, light, &json!({"root":id}), Some(&[light])).unwrap_err();
    assert_eq!(restricted(dark), restricted(stale));
    let pair = inspect(&doc, ROOT_ID, &json!({"roots":[light,dark]}), None).unwrap();
    assert!(pair.contains("Light preview") && pair.contains("Dark preview"));
    reg.exec(&mut doc, &mut ids, Actor::System, "node.setFill", json!({"ids":[home],"color":"#111111"})).unwrap();
    assert!(inspect(&doc, ROOT_ID, &request, None).unwrap().starts_with("unchanged"));
    reg.exec(&mut doc, &mut ids, Actor::System, "node.setFill", json!({"ids":[dark],"color":"#333333"})).unwrap();
    assert!(!inspect(&doc, ROOT_ID, &request, None).unwrap().starts_with("unchanged"));
}

#[test]
fn sibling_examples_do_not_cross_the_read_boundary() {
    let mut doc = Doc::new_with_page("Sessions");
    let mut ids = IdGen::for_session(18, &doc);
    let parent = add(
        &mut doc,
        &Registry::standard(),
        &mut ids,
        r#"<Frame name="List"><Frame name="Row"/><Frame name="Row"/></Frame>"#.into(),
    );
    let row = doc.children(parent)[0];
    let mut cfg = RunConfig::new("test");
    cfg.write_scope = vec![row];
    assert!(crate::context::for_run(&doc, &cfg, "Align").contains("same name as"));
    cfg.read_roots = Some(vec![row]);
    assert!(!crate::context::for_run(&doc, &cfg, "Align").contains("same name as"));
}

#[test]
fn regroup_two_themes_once_preserving_rows_previews_and_undo() {
    let mut doc = Doc::new_with_page("Sessions");
    let reg = Registry::standard();
    let tools = Toolset::new(&reg);
    let mut ids = IdGen::for_session(18, &doc);
    let rows =
        (0..19).map(|i| format!(r#"<Frame name="Session {i}"><Text>Preview {i}</Text></Frame>"#)).collect::<String>();
    let mut groups = vec![];
    let mut original = vec![];
    for theme in ["Light", "Dark"] {
        let list = add(
            &mut doc,
            &reg,
            &mut ids,
            format!(
                r#"<Screen device="desktop" name="All Sessions {theme}"><Frame name="Project A"/><Frame name="Project B"/>{rows}</Screen>"#
            ),
        );
        let children = doc.children(list).to_vec();
        for i in 0..2 {
            let ordered: Vec<_> = children[2..].iter().skip(i).step_by(2).rev().copied().collect();
            groups.push(json!({"from":list,"ids":ordered,"parent":children[i]}));
        }
        original.push((list, children));
    }
    let mut draft = Draft::new(&doc);
    let mut cfg = RunConfig::new("test");
    let input = json!({"groups":groups});
    let mut attempt = |draft: &mut Draft, cfg: &RunConfig, args: &Value| {
        call_tool(&reg, &tools, cfg, draft, &mut ids, &mut Spent::default(), "node_organize", args)
    };
    cfg.write_scope = vec![original[0].0];
    assert!(!attempt(&mut draft, &cfg, &input).ok);
    cfg.write_scope.push(original[1].0);
    for field in ["from", "ids", "position"] {
        let mut bad = input.clone();
        bad["groups"][3][field] = match field {
            "ids" => bad["groups"][2]["ids"].clone(),
            "position" => json!(100),
            _ => json!(original[0].0),
        };
        assert!(!attempt(&mut draft, &cfg, &bad).ok);
        assert!(draft.is_empty());
    }
    let done = attempt(&mut draft, &cfg, &input);
    assert!(done.ok, "{}", done.result);
    assert_eq!(draft.batch_lengths().len(), 1);
    assert!(!attempt(&mut draft, &cfg, &input).ok, "stale source must stop a retry");
    for group in &groups {
        let parent = serde_json::from_value(group["parent"].clone()).unwrap();
        assert_eq!(json!(draft.view().children(parent)), group["ids"]);
        for &row in draft.view().children(parent) {
            assert_eq!(draft.view().children(row), doc.children(row));
        }
    }
    let applied = draft.accept(&mut doc, Actor::System, "Group lists").unwrap();
    doc.apply(Transaction::new(applied.inverse, Actor::System, "Undo")).unwrap();
    for (list, children) in original {
        assert_eq!(doc.children(list), children);
    }
}

#[test]
fn scoped_instance_edits_authorize_only_planner_recorded_override_metadata() {
    let mut doc = Doc::new_with_page("Library");
    let reg = Registry::standard();
    let tools = Toolset::new(&reg);
    let mut ids = IdGen::for_session(7, &doc);
    let frame = add(&mut doc, &reg, &mut ids, r#"<Frame name="Button"><Text>Save</Text></Frame>"#.into());
    let main =
        reg.exec(&mut doc, &mut ids, Actor::System, "component.create", json!({"ids":[frame]})).unwrap().1.unwrap()[0];
    let instance =
        reg.exec(&mut doc, &mut ids, Actor::System, "instance.create", json!({"component":main})).unwrap().1.unwrap()
            [0];
    let target = doc.children(instance)[0];
    let mut cfg = RunConfig::new("test");
    cfg.write_scope = vec![target];
    let mut draft = Draft::new(&doc);
    let mut edit = |id| {
        call_tool(
            &reg,
            &tools,
            &cfg,
            &mut draft,
            &mut ids,
            &mut Spent::default(),
            "node_setFill",
            &json!({"ids":[id],"color":"#449944"}),
        )
    };
    let parent = edit(instance);
    assert!(!parent.ok && parent.result.contains("out_of_scope"), "{}", parent.result);
    let child = edit(target);
    assert!(child.ok, "{}", child.result);
    assert!(!draft.view().get(instance).unwrap().instance.as_ref().unwrap().overrides.is_empty());
    assert_eq!(doc.get(main), draft.view().get(main));
}

#[test]
fn visual_references_follow_the_exact_draft_and_expire_on_writes() {
    let (doc, reg, tools) = setup();
    let cfg = RunConfig::new("test");
    let mut draft = Draft::new(&doc);
    let mut ids = IdGen::for_session(20, &doc);
    let mut spent = Spent::default();
    let mut call = |draft: &mut Draft, name: &str, args: Value| {
        let result = call_tool(&reg, &tools, &cfg, draft, &mut ids, &mut spent, name, &args);
        assert!(result.ok, "{}", result.result);
        result.result
    };
    let before = call(&mut draft, "get_snapshot", json!({"node":"1:1"}));
    let edit = call(&mut draft, "node_setFill", json!({"ids":["1:1"],"color":"#DDBB44"}));
    assert!(edit.contains("snapshot predates"));
    let after = call(&mut draft, "get_snapshot", json!({"node":"1:1"}));
    let stamp = Draft::stamp_for(doc.version(), draft.staged_ops()).unwrap();
    assert!(!before.contains(&stamp) && after.contains(&stamp));
}
