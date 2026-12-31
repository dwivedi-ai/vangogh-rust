use super::*;
use serde_json::json;
use vangogh_doc::{Actor, Doc, IdGen};

#[test]
fn bare_layout_keywords_plan_the_exact_quoted_transaction() {
    let reg = Registry::standard();
    let doc = Doc::new_with_page("Page");
    let plan = |src: &str| {
        let mut ids = IdGen::for_session(7, &doc);
        let mut ctx = CommandCtx::new(&doc, &mut ids, Actor::System);
        reg.plan(&mut ctx, "markup.apply", json!({"markup":src})).unwrap_or_else(|e| panic!("{src}: {e}"))
    };
    for bare in [
        "<Text w=hug>Hi</Text>",
        r#"<Frame layout="vertical" w=123><Rect w=fill h=10/></Frame>"#,
        r#"<Frame layout="horizontal" w=123 gap=auto><Text>Hi</Text></Frame>"#,
        "<Rect maxW=none w=11 h=10/>",
        r#"<Frame layout="horizontal" w=123 gap=auto><Text w=hug>Hi</Text><Rect w=fill maxW=none h=10/></Frame>"#,
        r#"<Frame layout="vertical" w=123 h=180><Text sizingH=hug sizingV=fixed h=42>Hi</Text><Rect w=24 h=fill minW=none maxH=none minH=none/></Frame>"#,
    ] {
        let quoted = ["hug", "fill", "auto", "none", "fixed"]
            .iter()
            .fold(bare.to_owned(), |s, k| s.replace(&format!("={k}"), &format!("=\"{k}\"")));
        let (x, y) = (plan(&quoted), plan(bare));
        assert_eq!(x.tx.ops, y.tx.ops, "{bare}");
        assert_eq!(x.scope_ops(), y.scope_ops());
        assert_eq!(x.select, y.select);
        assert_eq!(x.warnings, y.warnings);
    }
}

#[test]
fn keywords_are_exact_tokens_scoped_to_the_attribute() {
    for rejected in [
        "w=hugged",
        "w=hug-foo",
        "w=hug.bar",
        "w=hug!",
        "w=hug🛒",
        "w=hug$var",
        "w=HUG",
        "w=none",
        "w=auto",
        "gap=fill",
        "gap=none",
        "maxW=auto",
        "minH=hug",
        "sizingH=none",
        "name=hug",
        "font=fill",
        "id=auto",
        "w=$Space",
        "w={hug}",
        "weight=auto",
        "fill=none",
    ] {
        let markup = format!("<Text {rejected}>Hi</Text>");
        assert!(parse(&markup).is_err(), "{markup}");
    }
    let markup = r#"<Text name="w=hug \"ok\"" w="{space/md}" y={-1.2e2} hidden=false>gap=auto w=fill</Text>"#;
    let parsed = parse(markup).unwrap();
    let a = Attrs { el: &parsed[0] };
    assert_eq!(a.str("name").unwrap().unwrap(), r#"w=hug "ok""#);
    assert_eq!(a.str("w").unwrap().unwrap(), "{space/md}");
    assert_eq!(a.num("y").unwrap(), Some(-120.0));
    assert_eq!(a.flag("hidden").unwrap(), Some(false));
    assert_eq!(a.el.text.as_deref(), Some("gap=auto w=fill"));
    let err = parse("<Text name=\"🛒\" w=hugg/>").unwrap_err();
    assert!(err.message.contains("hugg") && err.message.contains("fill") && err.message.contains("hug"), "{err}");
    let err = parse("<Text 🛒/>").unwrap_err();
    assert!(err.message.contains("🛒") && !err.message.contains("ð"), "{err}");
}

#[test]
fn duplicate_attributes_and_patch_targets_report_both_sources_and_apply_nothing() {
    let reg = Registry::standard();
    let mut doc = Doc::new_with_page("Page");
    let mut ids = IdGen::for_session(1, &doc);
    reg.exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({"markup":"<Rect w=10 h=11/>"})).unwrap();
    let before = doc.document().clone();
    for (src, first, second) in [
        ("<Rect name=\"作🛒\" id=\"1:1\" x=24/>\n  <Rect id=\"1:1\" y=30/>", r#"id="1:1""#, r#"id="1:1""#),
        ("<Rect name=\"作🛒\" id=\"1:1\" id=\"101:10\" x=24/>", r#"id="1:1""#, r#"id="101:10""#),
        ("<Rect id=\"1:1\" x=45/>\n<Rect w=2 h=20 w=4/>", "w=2", "w=4"),
        ("<Rect w=24 h=15 hidden hidden/>", "hidden", "hidden"),
    ] {
        let err = reg.exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({"markup":src})).unwrap_err();
        assert_eq!(err.code, "invalid_args");
        for (i, token) in [(src.find(first).unwrap(), first), (src.rfind(second).unwrap(), second)] {
            let line = src[..i].bytes().filter(|b| *b == b'\n').count() + 1;
            let col = src[..i].rsplit('\n').next().unwrap().chars().count() + 1;
            assert!(err.message.contains(&format!("line {line}, column {col}")), "{err}");
            assert!(err.message.contains(&format!("bytes {i}..{}", i + token.len())), "{err}");
        }
        assert_eq!(doc.document(), &before);
    }
}

#[test]
fn path_locations_preserve_the_original_markup_even_through_escapes() {
    let reg = Registry::standard();
    let mut doc = Doc::new_with_page("Page");
    let mut ids = IdGen::for_session(1, &doc);
    let before = doc.document().clone();
    for (src, segment) in [
        ("<Rect w=12 h=11/>\n<Vector name=\"Ω🛒\" d=\"M0 0 l20z\"/>", "l20"),
        (r#"<Vector name="Ω🛒" d={"M0 0\nl 10 15 30 z"}/>"#, "30"),
        (r#"<Vector d = { {/*"comment"*/} "M0 0 l8z" }/>"#, "l8"),
        (r#"<Vector d={"M0 0\nl\n6"}/>"#, r#"l\n6"#),
        ("<Vector d=\"M0 0\nl 10\"/>", "l 10"),
    ] {
        let err = reg.exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({"markup":src})).unwrap_err();
        assert_eq!(doc.document(), &before);
        assert!(err.message.contains("missing y") && err.message.contains("l"), "{err}");
        let start = src.rfind(segment).unwrap();
        assert!(err.message.contains(&format!("bytes {start}..{}", start + segment.len())), "{err}");
        let line = src[..start].bytes().filter(|b| *b == b'\n').count() + 1;
        let col = src[..start].rsplit('\n').next().unwrap().chars().count() + 1;
        assert!(err.message.contains(&format!("line {line}, column {col}")), "{err}");
    }
}

#[test]
fn only_outer_argument_errors_need_the_command_schema() {
    let reg = Registry::standard();
    let doc = Doc::new_with_page("Page");
    let mut ids = IdGen::for_session(7, &doc);
    let mut ctx = CommandCtx::new(&doc, &mut ids, Actor::System);
    let outer = reg.plan(&mut ctx, "markup.apply", json!({"markup":42})).unwrap_err();
    let inner = reg.plan(&mut ctx, "markup.apply", json!({"markup":"<Text w=hugg/>"})).unwrap_err();
    assert!(outer.needs_schema);
    assert!(!inner.needs_schema);
    assert!(!reg.plan(&mut ctx, "unknown", json!({})).unwrap_err().needs_schema);
    for err in [outer, inner] {
        assert_eq!(serde_json::to_value(&err).unwrap(), json!({"code":"invalid_args", "message":err.message}));
    }
}
