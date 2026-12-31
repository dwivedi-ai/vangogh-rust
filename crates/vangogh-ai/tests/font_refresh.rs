//! Isolate the process-wide font registry from other test suites.
use serde_json::json;
use vangogh_ai::{CallOutcome, RunConfig, Spent, Step, Toolset, call_tool, completion::WorkReceipt};
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, Draft, IdGen};
use vangogh_render::fonts;

static FONT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn a_font_arrives_between_writes_and_reads_without_becoming_an_authored_change() {
    let _guard = FONT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let reg = Registry::standard();
    let tools = Toolset::new(&reg);
    let cfg = RunConfig::new("test");
    let mut doc = Doc::new_with_page("Page 1");
    let mut draft = Draft::tracked(&doc);
    let mut spent = Spent::default();
    let mut ids = IdGen::for_session(6, &doc);
    let family = "VG Live Font 001";
    let markup = format!(
        r##"<Frame x=24 y=32 name="Row" fill="#fff" layout="horizontal" gap=8><Text font="{family}">iiiiiiiiii</Text><Text>next</Text></Frame>"##
    );
    let result = call_tool(
        &reg,
        &tools,
        &cfg,
        &mut draft,
        &mut ids,
        &mut spent,
        "markup_apply",
        &json!({"parent":"0:1","markup":markup}),
    );
    assert!(result.ok, "{}", result.result);
    let original = draft.input_ops().to_vec();
    let lengths = draft.batch_lengths().to_vec();
    let (row, label, next) = ("6:1".parse().unwrap(), "6:2".parse().unwrap(), "6:3".parse().unwrap());
    let mut shapes = Draft::new(&doc);
    let rect = call_tool(
        &reg,
        &tools,
        &cfg,
        &mut shapes,
        &mut ids,
        &mut Spent::default(),
        "markup_apply",
        &json!({"parent":"0:1","markup":"<Rect w=20 h=20/>"}),
    );
    assert!(rect.ok, "{}", rect.result);
    let shape_evidence = vangogh_ai::verify::verify(&doc, shapes.view(), shapes.staged_ops(), &cfg.lint, &cfg.rules);
    let before = draft.view().get(label).unwrap().size.w;
    let before_next = draft.view().get(next).unwrap().transform.e;
    let evidence = vangogh_ai::verify::verify(&doc, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
    assert!(evidence.fonts_current());
    assert!(evidence.lint.new.iter().any(|f| f.rule == "typography/missing-font"));
    let ops = draft.staged_ops().len();
    let seen = call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, &mut spent, "get_snapshot", &json!({"node":"6:1"}));
    assert!(seen.ok);
    let data = include_bytes!("../../../fixtures/ds/fonts/JetBrainsMono.ttf");
    assert!(fonts::register("Another Label", data, 0, None).unwrap());
    let unrelated = call_tool(
        &reg,
        &tools,
        &cfg,
        &mut draft,
        &mut ids,
        &mut spent,
        "find_fonts",
        &json!({"family":"Another Label"}),
    );
    assert!(unrelated.ok && !unrelated.result.contains("snapshotStale"));
    assert!(fonts::register(family, data, 0, None).unwrap());
    assert!(!evidence.fonts_current());
    assert!(shape_evidence.covers(doc.version(), shapes.staged_ops()));
    let mut gate = vangogh_ai::FinishGate::default();
    assert_eq!(
        gate.check(&doc, &draft, &cfg, &[], &serde_json::json!({})),
        None,
        "the new face must not be tested against the old box"
    );
    // Finishing alone shows no new geometry to the agent. The last
    // refresh belongs to the server's review check.
    let finish =
        call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, &mut spent, "finish", &json!({"summary":"Added the row."}));
    assert!(finish.ok && finish.ops.is_empty());
    assert_eq!(draft.view().get(label).unwrap().size.w, before);
    let names = call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, &mut spent, "find_fonts", &json!({"query":"Book"}));
    assert_eq!(serde_json::from_str::<serde_json::Value>(&names.result).unwrap()["snapshotStale"], true);
    assert!(names.ops.is_empty());
    let refreshed = call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, &mut spent, "get_outline", &json!({}));
    assert!(refreshed.ok, "{}", refreshed.result);
    let after = draft.view().get(label).unwrap().size.w;
    assert!(after > before + 25.0, "{before} -> {after}, {}", refreshed.result);
    assert!((draft.view().get(next).unwrap().transform.e - before_next - (after - before)).abs() < 0.01);
    assert_eq!(draft.input_ops(), original);
    assert_eq!(draft.batch_lengths(), lengths);
    assert_eq!(&draft.staged_ops()[ops..], refreshed.ops);
    assert!(!refreshed.ops.is_empty());
    assert!(
        refreshed.ops.iter().all(|op| matches!(op,vangogh_doc::Op::Set{path,..} if path=="size"||path=="transform"))
    );
    let wrong = call_tool(
        &reg,
        &tools,
        &cfg,
        &mut draft,
        &mut ids,
        &mut spent,
        "get_snapshot",
        &json!({"node":"6:1","crop":"6:3"}),
    );
    assert!(wrong.ok && wrong.image.is_some());
    let again = call_tool(
        &reg,
        &tools,
        &cfg,
        &mut draft,
        &mut ids,
        &mut spent,
        "get_snapshot",
        &json!({"node":"6:1","crop":"6:2"}),
    );
    assert!(again.ok && again.image.is_some());
    assert!(again.ops.is_empty());
    let updated = vangogh_ai::verify::verify(&doc, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
    let decide = |steps: &[vangogh_ai::Step]| {
        vangogh_ai::completion::decide(
            &vangogh_ai::Stop::Finished,
            steps,
            Some(&draft),
            Some(&updated),
            Some(doc.version()),
        )
    };
    let finish = finish.into_step();
    let mut steps = vec![seen.into_step(), names.into_step(), refreshed.into_step(), finish.clone()];
    let held = decide(&steps);
    assert!(!held.may_apply() && held.remaining.iter().any(|s| s.contains("6:2")), "{held:?}");
    assert!(!held.remaining.iter().any(|s| s.contains("6:3")));
    steps.pop();
    steps.extend([wrong.into_step(), finish.clone()]);
    assert!(!decide(&steps).may_apply(), "a sibling crop cannot certify the affected label");
    steps.pop();
    steps.extend([again.into_step(), finish]);
    let checked = decide(&steps);
    assert!(checked.may_apply(), "{checked:?} {updated:?}");
    draft.finish_staging();
    draft.accept(&mut doc, Actor::System, "apply").unwrap();
    for id in [row, label, next] {
        assert_eq!(doc.get(id), draft.view().get(id), "{id}");
    }
}

struct Scene {
    live: Doc,
    draft: Draft,
    reg: Registry,
    tools: Toolset,
    cfg: RunConfig,
    ids: IdGen,
    spent: Spent,
}

impl Scene {
    fn new(session: u32) -> Self {
        let reg = Registry::standard();
        let tools = Toolset::new(&reg);
        let live = Doc::new_with_page("Page");
        let draft = Draft::tracked(&live);
        let ids = IdGen::for_session(session, &live);
        Self { live, draft, reg, tools, cfg: RunConfig::new("test"), ids, spent: Spent::default() }
    }

    #[track_caller]
    fn call(&mut self, name: &str, args: serde_json::Value) -> CallOutcome {
        let done =
            call_tool(&self.reg, &self.tools, &self.cfg, &mut self.draft, &mut self.ids, &mut self.spent, name, &args);
        assert!(done.ok, "{name}: {}", done.result);
        done
    }

    fn review(&self, make: Step, finish: Step) -> impl Fn(Vec<Step>) -> WorkReceipt + '_ {
        let verify = vangogh_ai::verify::verify(
            &self.live,
            self.draft.view(),
            self.draft.staged_ops(),
            &self.cfg.lint,
            &self.cfg.rules,
        );
        move |mut snapshots| {
            snapshots.insert(0, make.clone());
            snapshots.push(finish.clone());
            vangogh_ai::completion::decide(
                &vangogh_ai::Stop::Finished,
                &snapshots,
                Some(&self.draft),
                Some(&verify),
                Some(self.live.version()),
            )
        }
    }
}

#[test]
fn a_crop_refreshes_only_the_affected_text_it_actually_shows() {
    let _guard = FONT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut scene = Scene::new(3);
    let markup = r##"<Frame w=500 h=160 fill="#fff"><Rect x=0 y=0 w=480 h=54 fill="#fff"/><Rect x=0 y=55 w=480 h=55 fill="#fff"/><Rect x=8 y=56 w=30 h=45 fill="#fff"/><Text size=28 lineHeight=50 x=10 y=5 font="Geist" w=460 h=150 resize="fixed" fill="#000">UNCHANGED TOP
<span font="VG Crop Font">DETAILS iiiiiiiiii</span></Text></Frame>"##;
    let make = scene.call("markup_apply", json!({"parent":"0:1","markup":markup})).into_step();
    let full = json!({"node":"3:1","scale":1});
    let top = json!({"node":"3:1","crop":"3:2","scale":1});
    let before = scene.call("get_snapshot", full.clone());
    let unaffected = scene.call("get_snapshot", top.clone());
    assert!(
        fonts::register("VG Crop Font", include_bytes!("../../../fixtures/ds/fonts/JetBrainsMono.ttf"), 0, None)
            .unwrap()
    );
    let other = scene.call("get_snapshot", top);
    let part = scene.call("get_snapshot", json!({"node":"3:1","crop":"3:4","scale":1}));
    let bottom = scene.call("get_snapshot", json!({"node":"3:1","crop":"3:3","scale":1}));
    let after = scene.call("get_snapshot", full);
    let finish = scene.call("finish", json!({"summary":"Two lines."})).into_step();
    assert_ne!(before.image, after.image);
    assert_eq!(unaffected.image, other.image);
    let decide = scene.review(make, finish);
    let before = before.into_step();
    for shot in [other, part] {
        let held = decide(vec![before.clone(), shot.into_step()]);
        assert!(!held.may_apply() && held.remaining.iter().any(|s| s.contains("3:5")), "{held:?}");
    }
    for shot in [bottom, after] {
        let current = decide(vec![before.clone(), shot.into_step()]);
        assert!(current.may_apply(), "{current:?}");
    }
    let current = decide(vec![unaffected.into_step()]);
    assert!(current.may_apply(), "{current:?}");
}

#[test]
fn a_script_fallback_is_a_dependency_only_when_it_can_affect_the_painted_face() {
    let _guard = FONT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let hindi = include_bytes!("../../../fixtures/ds/fonts/TiroDevanagariHindi.ttf");
    fonts::register("VG Hindi", hindi, 0, None).unwrap();
    fonts::register("VG Backup", hindi, 0, Some("hi")).unwrap();
    let reg = Registry::standard();
    let tools = Toolset::new(&reg);
    let source = Doc::new_with_page("Page");
    let mut draft = Draft::tracked(&source);
    let mut ids = IdGen::for_session(4, &source);
    let cfg = RunConfig::new("test");
    let mut spending = [Spent::default(), Spent::default()];
    let mut call = |spent: &mut Spent, name, args| {
        let done = call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, spent, name, &args);
        assert!(done.ok, "{name}: {}", done.result);
        done
    };
    let markup = r##"<Frame w=420 h=180 fill="#fff"><Text font="VG Hindi" x=8 y=8 size=28>नमस्ते दुनिया</Text><Text x=8 y=70 size=28 font="Geist">नमस्ते दुनिया</Text></Frame>"##;
    call(&mut Spent::default(), "markup_apply", json!({"markup":markup}));
    for (spent, id) in spending.iter_mut().zip(["4:2", "4:3"]) {
        let shot = call(spent, "get_snapshot", json!({"node":id}));
        assert!(shot.image.is_some() && shot.result.contains("Tiro"), "{}", shot.result);
    }
    // Add an ordinary managed face under the registered fallback name.
    // Both original faces have identical embedded names and glyph shapes.
    fonts::register("VG Backup", include_bytes!("../../../fixtures/ds/fonts/JetBrainsMono.ttf"), 0, None).unwrap();
    for (spent, expected) in spending.iter_mut().zip([false, true]) {
        let info = call(spent, "find_fonts", json!({"family":"VG Backup"}));
        let report: serde_json::Value = serde_json::from_str(&info.result).unwrap();
        assert_eq!(report["snapshotStale"] == true, expected, "{report}");
    }
}

#[test]
fn a_hole_in_a_letter_and_a_fragment_do_not_refresh_the_whole_glyph() {
    let _guard = FONT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut scene = Scene::new(9);
    let markup = r##"<Frame w=400 h=240 fill="#fff"><Rect x=60 y=99 w=6 h=6 fill="#fff"/><Rect x=300 y=99 w=6 h=6 fill="#fff"/><Rect x=0 y=0 w=200 h=99 fill="#fff"/><Rect x=0 y=0 w=200 h=205 fill="#fff"/><Text size=120 lineHeight=160 x=20 y=20 font="VG Letter" w=260 h=180 resize="fixed" fill="#000">O</Text></Frame>"##;
    let make = scene.call("markup_apply", json!({"parent":"0:1","markup":markup})).into_step();
    let image = json!({"node":"9:1","scale":1});
    let detail = |id| json!({"node":"9:1","scale":1,"crop":id});
    let first = scene.call("get_snapshot", image.clone());
    let blank = scene.call("get_snapshot", detail("9:3"));
    let tip = scene.call("get_snapshot", detail("9:4"));
    fonts::register("VG Letter", include_bytes!("../../../fixtures/ds/fonts/JetBrainsMono.ttf"), 0, None).unwrap();
    let hole = scene.call("get_snapshot", detail("9:2"));
    let edge = scene.call("get_snapshot", detail("9:4"));
    let letter = scene.call("get_snapshot", detail("9:5"));
    let updated = scene.call("get_snapshot", image);
    let finish = scene.call("finish", json!({"summary":"One initial."})).into_step();
    assert_eq!(hole.image, blank.image);
    assert_ne!(first.image, updated.image);
    assert_ne!(tip.image, edge.image);
    let decide = scene.review(make, finish);
    let (first, tip) = (first.into_step(), tip.into_step());
    let (hole, edge) = (hole.into_step(), edge.into_step());
    for crop in [hole.clone(), edge.clone()] {
        let held = decide(vec![first.clone(), crop]);
        assert!(!held.may_apply() && held.remaining.iter().any(|s| s.contains("9:6")), "{held:?}");
    }
    assert!(!hole.result.contains("VG Letter"), "{}", hole.result);
    assert!(edge.result.contains("VG Letter"), "{}", edge.result);
    assert!(decide(vec![tip, edge]).may_apply(), "a fresh look at the same partial view suffices for that view");
    assert!(decide(vec![first.clone(), letter.into_step()]).may_apply());
    assert!(decide(vec![first, updated.into_step()]).may_apply());
}

#[test]
fn each_character_of_a_split_ligature_can_be_refreshed_in_a_different_image() {
    let _guard = FONT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let face = |data: &[u8]| fonts::replace_downloads([("VG Ligature".into(), data.to_vec())]);
    face(include_bytes!("../../../fixtures/ds/fonts/InstrumentSerif-Regular.ttf"));
    let mut scene = Scene::new(7);
    let markup = r##"<Frame w=400 h=240 fill="#fff">
        <Rect x=0 y=0 w=80 h=230 fill="#fff"/>
        <Rect x=80 y=0 w=200 h=230 fill="#fff"/>
        <Text size=120 lineHeight=160 x=8 y=20 font="VG Ligature" w=350 h=180 resize="fixed" fill="#000">fi</Text>
    </Frame>"##;
    let make = scene.call("markup_apply", json!({"parent":"0:1","markup":markup})).into_step();
    let both = scene.call("get_snapshot", json!({"node":"7:1","scale":1})).into_step();
    face(include_bytes!("../../../fixtures/ds/fonts/JetBrainsMono.ttf"));
    let f = scene.call("get_snapshot", json!({"node":"7:1","crop":"7:2","scale":1})).into_step();
    let i = scene.call("get_snapshot", json!({"node":"7:1","crop":"7:3","scale":1})).into_step();
    let finish = scene.call("finish", json!({"summary":"Two letters."})).into_step();
    let decide = scene.review(make, finish);
    for (views, fresh) in [(vec![&f], false), (vec![&i], false), (vec![&f, &i], true), (vec![&i, &f], true)] {
        let receipt = decide(std::iter::once(&both).chain(views).cloned().collect());
        assert_eq!(receipt.may_apply(), fresh, "{receipt:?}");
    }
    fonts::replace_downloads([]);
}

#[test]
fn badges_that_cover_the_changed_digit_cannot_clear_the_plain_view() {
    let _guard = FONT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let old = include_bytes!("../../../fixtures/ds/fonts/JetBrainsMono.ttf");
    let new = include_bytes!("../../vangogh-render/fonts/Geist-Variable.ttf");
    for (box_size, covered) in [(18, true), (60, false)] {
        let family = format!("VG Badge {box_size}");
        let swap = |bytes: &[u8]| fonts::replace_downloads([(family.clone(), bytes.to_vec())]);
        swap(old);
        let mut scene = Scene::new(8);
        let markup = format!(
            r##"<Screen w=120 h=96><Text x=12 y=12 size=12 w={box_size} h={box_size} align="center" alignV="middle" resize="fixed" font="{family}" fill="#111">5</Text></Screen>"##
        );
        let make = scene.call("markup_apply", json!({"parent":"0:1","markup":markup})).into_step();
        let plain = json!({"node":"8:1"});
        let marks = json!({"node":"8:1","marks":true});
        let before = scene.call("get_snapshot", plain.clone());
        let numbered = scene.call("get_snapshot", marks.clone());
        swap(new);
        let raw = scene.call("get_node", json!({"id":"8:2"}));
        assert_eq!(serde_json::from_str::<serde_json::Value>(&raw.result).unwrap()["name"], "5");
        let info = scene.call("find_fonts", json!({"family":family})).result;
        let notice = serde_json::from_str::<serde_json::Value>(&info).unwrap();
        assert_eq!(notice["snapshotStale"], true, "{notice}");
        assert!(notice["snapshotNotice"].as_str().unwrap().contains("8:2"));
        let marked = scene.call("get_snapshot", marks);
        let fresh = scene.call("get_snapshot", plain);
        assert_ne!(before.image, fresh.image);
        assert_eq!(numbered.image == marked.image, covered);
        assert_eq!(marked.result.contains("Fonts changed"), covered);
        assert!(!fresh.result.contains("Fonts changed"));
        let finish = scene.call("finish", json!({"summary":"One digit."})).into_step();
        let decide = scene.review(make, finish);
        let mut views = vec![before.into_step(), numbered.into_step(), marked.into_step()];
        assert_eq!(decide(views.clone()).may_apply(), !covered);
        views.push(fresh.into_step());
        assert!(decide(views).may_apply());
    }
    fonts::replace_downloads([]);
}
