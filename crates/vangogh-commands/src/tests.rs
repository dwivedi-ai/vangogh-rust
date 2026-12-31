use crate::Registry;
use serde_json::{Value, json};
use vangogh_doc::{Actor, Doc, IdGen, Op, Transaction};
use vangogh_geometry::{Rect, Size};
use vangogh_schema::{Color, Device, NodeId, NodeKind, Paint, ROOT_ID};

mod components;
mod core_fixes;
mod ds_queries;
mod graphics;
mod layout;
mod layout_tools;
mod library;
mod markup_ds;
mod paint_order;
mod placement;
mod property_order;
mod shared;
mod styles;
mod swap_library;
mod variable_order;
mod variables;
mod variants;

struct T {
    doc: Doc,
    ids: IdGen,
    reg: Registry,
}

impl T {
    fn new() -> T {
        let doc = Doc::new_with_page("Page 1");
        let ids = IdGen::for_session(1, &doc);
        T { doc, ids, reg: Registry::standard() }
    }

    fn page(&self) -> NodeId {
        self.doc.pages()[0]
    }

    /// Run a command, check invariants, and check that its inverse restores the previous state
    /// (then re-apply it). Returns the ids to select.
    fn run(&mut self, name: &str, args: Value) -> Vec<NodeId> {
        let before = self.doc.document().clone();
        let (applied, select) = self
            .reg
            .exec(&mut self.doc, &mut self.ids, Actor::User { id: "u".into() }, name, args)
            .unwrap_or_else(|e| panic!("{name} failed: {e}"));
        self.doc.check_invariants().unwrap();
        self.doc.check_instances().unwrap();
        let after = self.doc.document().clone();
        let undo = self.doc.apply(Transaction::new(applied.inverse.clone(), Actor::System, "undo")).unwrap();
        assert_eq!(self.doc.document(), &before, "{name}: undo did not restore");
        self.doc.apply(Transaction::new(undo.inverse, Actor::System, "redo")).unwrap();
        assert_eq!(self.doc.document(), &after, "{name}: redo did not restore");
        select.unwrap_or_default()
    }

    /// [`T::run`] as vanGogh itself (`Actor::System`: what system commands need).
    fn run_system(&mut self, name: &str, args: Value) -> Vec<NodeId> {
        let (_, select) = self
            .reg
            .exec(&mut self.doc, &mut self.ids, Actor::System, name, args)
            .unwrap_or_else(|e| panic!("{name} failed: {e}"));
        self.doc.check_invariants().unwrap();
        select.unwrap_or_default()
    }

    fn err(&mut self, name: &str, args: Value) -> String {
        self.error(name, args).code
    }

    /// The error of a command that must fail and change nothing.
    fn error(&mut self, name: &str, args: Value) -> crate::CommandError {
        let before = self.doc.document().clone();
        let e = self
            .reg
            .exec(&mut self.doc, &mut self.ids, Actor::System, name, args)
            .expect_err(&format!("{name} should fail"));
        assert_eq!(self.doc.document(), &before);
        e
    }

    fn rect(&mut self, parent: NodeId, x: f64, y: f64, w: f64, h: f64) -> NodeId {
        self.run("shape.createRectangle", json!({"parent": parent.to_string(), "x": x, "y": y, "w": w, "h": h}))[0]
    }

    fn bounds(&self, id: NodeId) -> Rect {
        self.doc.world_bounds(id).unwrap()
    }
}

#[test]
fn registry_lists_documented_commands_with_schemas() {
    let reg = Registry::standard();
    let list = reg.list();
    assert!(list.len() >= 25, "only {} commands", list.len());
    for c in &list {
        assert!(!c.description.is_empty(), "{} has no description", c.name);
        assert_eq!(c.args_schema["type"], "object", "{} args schema", c.name);
    }
    let frame = list.iter().find(|c| c.name == "frame.create").unwrap();
    assert!(frame.args_schema["properties"]["presetId"]["description"].as_str().unwrap().contains("iphone-16"));
}

#[test]
fn unknown_command_and_bad_args_are_reported() {
    let mut t = T::new();
    assert_eq!(t.err("nope", json!({})), "unknown_command");
    assert_eq!(t.err("shape.createRectangle", json!({"w": "wide"})), "invalid_args");
    assert_eq!(t.err("shape.createRectangle", json!({"bogus": 1})), "invalid_args");
    assert_eq!(t.err("node.delete", json!({"ids": []})), "invalid_args");
    assert_eq!(t.err("node.delete", json!({"ids": ["9:9"]})), "not_found");
}

#[test]
fn pages() {
    let mut t = T::new();
    let p2 = t.run("page.create", json!({}))[0];
    assert_eq!(t.doc.get(p2).unwrap().name, "Page 2");
    t.run("page.rename", json!({"id": p2.to_string(), "name": "Components"}));
    assert_eq!(t.doc.get(p2).unwrap().name, "Components");
    t.run("page.delete", json!({"id": p2.to_string()}));
    assert_eq!(t.doc.pages().len(), 1);
    let only = t.page();
    assert_eq!(t.err("page.delete", json!({"id": only.to_string()})), "forbidden");
}

#[test]
fn the_colour_profile_is_a_document_setting() {
    // P3.8b: on the root, undoable (T::run checks the inverse), values kept.
    let mut t = T::new();
    let r = t.rect(t.page(), 0.0, 0.0, 10.0, 10.0);
    let fills = t.doc.get(r).unwrap().fills.clone();
    assert_eq!(t.doc.document().color_profile(), vangogh_schema::ColorProfile::Srgb);
    t.run("document.setColorProfile", json!({"profile": "displayP3"}));
    assert_eq!(t.doc.document().color_profile(), vangogh_schema::ColorProfile::DisplayP3);
    assert_eq!(t.doc.get(r).unwrap().fills, fills, "colour values are assigned, not converted");
    t.run("document.setColorProfile", json!({"profile": "srgb"}));
    assert_eq!(t.doc.document().color_profile(), vangogh_schema::ColorProfile::Srgb);
    assert_eq!(t.err("document.setColorProfile", json!({"profile": "adobeRgb"})), "invalid_args");
    // Other root fields stay read-only.
    let set = |path: &'static str, value: Value| {
        Transaction::new(vec![Op::set_json(ROOT_ID, path, value)], Actor::System, "x")
    };
    assert!(t.doc.apply(set("opacity", json!(0.5))).is_err());
    // …and the settings belong to the root only.
    assert!(t.doc.apply(Transaction::new(vec![Op::set(r, "document", json!({}))], Actor::System, "x")).is_err());
}

#[test]
fn document_font_seeds_new_text_without_changing_authored_families() {
    let mut t = T::new();
    let default = "document.setDefaultFont";
    let bundled = vangogh_schema::text::BUNDLED_FONT_FAMILY;
    assert_eq!(t.doc.document().default_font_family(), None);
    let first = t.run("text.create", json!({"characters":"First"}))[0];
    t.run("document.setColorProfile", json!({"profile":"displayP3"}));
    t.run(default, json!({"family":"Unavailable Book"}));
    assert_eq!(t.doc.document().default_font_family(), Some("Unavailable Book"));
    assert_eq!(t.doc.document().color_profile(), vangogh_schema::ColorProfile::DisplayP3);
    let next = t.run("text.create", json!({"characters":"Next"}))[0];
    let named = t.run("text.create", json!({"characters":"Explicit","fontFamily":"Requested"}))[0];
    let rich = t.markup(r#"<Text>Next <span font="Accent">label</span></Text>"#)[0];
    let explicit = t.markup(r#"<Text font="Display">Title</Text>"#)[0];
    assert_eq!(text_of(&t, next).font_family, "Unavailable Book");
    assert_eq!(text_of(&t, named).font_family, "Requested");
    assert_eq!(text_of(&t, rich).font_family, "Unavailable Book");
    assert_eq!(text_of(&t, rich).runs[0].style.font_family.as_deref(), Some("Accent"));
    assert_eq!(text_of(&t, explicit).font_family, "Display");
    t.markup(&format!(r#"<Text id="{first}" size=17>Still here</Text>"#));
    assert_eq!(text_of(&t, first).font_family, bundled);
    // Keep explicit user choices when the setting is absent or invalid.
    for args in [json!({}), json!({"family":false}), json!({"family":"  "}), json!({"family":"a".repeat(257)})] {
        t.error(default, args);
    }
    let decoded = serde_json::from_value::<vangogh_schema::Document>(json!(t.doc.document())).unwrap();
    assert_eq!(Doc::from_document(decoded).unwrap().document().default_font_family(), Some("Unavailable Book"));
    t.run(default, json!({"family":null}));
    assert_eq!(t.doc.document().default_font_family(), None);
    assert_eq!(t.doc.document().color_profile(), vangogh_schema::ColorProfile::DisplayP3);
    let last = t.markup("<Text>After</Text>")[0];
    assert_eq!(text_of(&t, last).font_family, bundled);
    assert_eq!(text_of(&t, next).font_family, "Unavailable Book");
}

#[test]
fn screens_get_device_presets_and_headers() {
    let mut t = T::new();
    let phone = t.run("frame.create", json!({"device": "phone", "x": 0, "y": 0}))[0];
    let n = t.doc.get(phone).unwrap();
    assert_eq!(n.size, Size::new(393.0, 852.0));
    assert_eq!(n.name, "iPhone 16 - 1");
    assert_eq!(n.screen.as_ref().unwrap().device, Device::Phone);
    assert!(t.doc.is_screen(phone));

    let custom = t.run("frame.create", json!({"x": 500, "w": 300, "h": 200, "screen": true}))[0];
    assert_eq!(t.doc.get(custom).unwrap().screen.as_ref().unwrap().device, Device::Custom);

    let nested = t.run("frame.create", json!({"parent": phone.to_string(), "w": 100, "h": 40}))[0];
    assert!(t.doc.get(nested).unwrap().screen.is_none());
    assert_eq!(t.err("frame.create", json!({"parent": phone.to_string(), "device": "phone"})), "invalid_args");
    assert_eq!(t.err("frame.create", json!({"presetId": "iphone-16", "device": "desktop"})), "invalid_args");
    assert_eq!(t.err("frame.create", json!({"presetId": "nokia-3310"})), "invalid_args");

    t.run("screen.setDevice", json!({"id": phone.to_string(), "device": "tablet"}));
    let n = t.doc.get(phone).unwrap();
    assert_eq!(n.size, Size::new(834.0, 1194.0));
    assert_eq!(n.screen.as_ref().unwrap().preset_id.as_deref(), Some("ipad-pro-11"));
    t.run("screen.setDevice", json!({"id": phone.to_string(), "device": "custom"}));
    assert_eq!(t.doc.get(phone).unwrap().size, Size::new(834.0, 1194.0));
    assert_eq!(t.err("screen.setDevice", json!({"id": nested.to_string(), "device": "phone"})), "invalid_args");
}

/// UF2.27 (user, 2026-10-09; Figma): a frame made from a preset is "<preset> - N", N the first
/// number no sibling of that name has; other frames keep "Frame N" per parent.
#[test]
fn preset_frames_are_numbered_per_preset() {
    let mut t = T::new();
    let name = |t: &T, id: NodeId| t.doc.get(id).unwrap().name.clone();
    let p1 = t.run("frame.create", json!({"presetId": "iphone-16"}))[0];
    let p2 = t.run("frame.create", json!({"presetId": "iphone-16", "x": 500}))[0];
    let d1 = t.run("frame.create", json!({"presetId": "desktop", "x": 1000}))[0];
    let s1 = t.run("frame.create", json!({"presetName": "Slide 16:9", "screen": false, "w": 1920, "h": 1080}))[0];
    let plain = t.run("frame.create", json!({"screen": false, "w": 100, "h": 100}))[0];
    assert_eq!(
        [p1, p2, d1, s1, plain].map(|id| name(&t, id)),
        ["iPhone 16 - 1", "iPhone 16 - 2", "Desktop - 1", "Slide 16:9 - 1", "Frame 1"].map(String::from)
    );
    // A freed number is used again; a renamed sibling no longer holds its number.
    t.run("node.delete", json!({"ids": [p1.to_string()]}));
    t.run("node.rename", json!({"id": p2.to_string(), "name": "Home"}));
    let p3 = t.run("frame.create", json!({"presetId": "iphone-16"}))[0];
    let p4 = t.run("frame.create", json!({"presetId": "iphone-16"}))[0];
    assert_eq!([name(&t, p3), name(&t, p4)], ["iPhone 16 - 1", "iPhone 16 - 2"]);
    // A given name wins; numbering is per parent; an empty preset name is refused.
    let named = t.run("frame.create", json!({"presetId": "iphone-16", "name": "Login"}))[0];
    assert_eq!(name(&t, named), "Login");
    let inner = t.run("frame.create", json!({"parent": d1.to_string(), "presetName": "A4", "w": 595, "h": 842}))[0];
    assert_eq!(name(&t, inner), "A4 - 1");
    assert_eq!(t.err("frame.create", json!({"presetName": "  ", "screen": false})), "invalid_args");
}

#[test]
fn duplicate_as_device_creates_linked_variant_with_children() {
    let mut t = T::new();
    let desk = t.run("frame.create", json!({"device": "desktop", "name": "Cart"}))[0];
    t.rect(desk, 10.0, 10.0, 50.0, 50.0);
    let v = t.run("screen.duplicateAsDevice", json!({"id": desk.to_string(), "device": "phone"}))[0];
    let n = t.doc.get(v).unwrap();
    assert_eq!(n.name, "Cart – iPhone 16");
    assert_eq!(n.size, Size::new(393.0, 852.0));
    assert_eq!(n.screen.as_ref().unwrap().variant_of, Some(desk));
    assert_eq!(n.transform.e, 1440.0 + 100.0);
    assert_eq!(t.doc.children(v).len(), 1);
}

#[test]
fn shapes_and_text() {
    let mut t = T::new();
    let p = t.page();
    let r = t.run(
        "shape.createRectangle",
        json!({"x": 10, "y": 20, "w": 30, "h": 40, "fill": "#1473E6", "cornerRadius": 8}),
    )[0];
    let n = t.doc.get(r).unwrap();
    assert_eq!((n.transform.e, n.transform.f, n.size), (10.0, 20.0, Size::new(30.0, 40.0)));
    assert_eq!(n.fills, vec![Paint::solid(Color::from_hex("#1473E6").unwrap())]);
    assert_eq!(n.corner_radius, 8.0);
    assert_eq!(n.name, "Rectangle 1");
    let e = t.run("shape.createEllipse", json!({"fill": ""}))[0];
    assert!(t.doc.get(e).unwrap().fills.is_empty());
    assert_eq!(t.err("shape.createEllipse", json!({"cornerRadius": 4})), "invalid_args");
    assert_eq!(t.err("shape.createRectangle", json!({"w": -1})), "invalid_args");
    assert_eq!(t.err("shape.createRectangle", json!({"fill": "blue"})), "invalid_args");

    let tx = t.run("text.create", json!({"characters": "Welcome back\nSign in", "fontSize": 20}))[0];
    let n = t.doc.get(tx).unwrap();
    assert_eq!(n.name, "Welcome back");
    assert_eq!(n.parent, Some(p));
    let w0 = n.size.w;
    t.run("text.setContent", json!({"id": tx.to_string(), "characters": "Welcome back to vanGogh"}));
    assert!(t.doc.get(tx).unwrap().size.w > w0);
    assert_eq!(
        t.err("text.setContent", json!({"id": tx.to_string(), "characters": "Welcome back to vanGogh"})),
        "no_op"
    );
    t.run("text.setStyle", json!({"ids": [tx.to_string()], "fontWeight": 700, "align": "center", "lineHeight": 28}));
    let td = t.doc.get(tx).unwrap().text.clone().unwrap();
    assert_eq!((td.font_weight, td.line_height), (700, Some(vangogh_schema::TextLength::Px(28.0))));
    t.run("text.setStyle", json!({"ids": [tx.to_string()], "lineHeight": 0}));
    assert_eq!(t.doc.get(tx).unwrap().text.as_ref().unwrap().line_height, None);
    assert_eq!(t.err("text.setStyle", json!({"ids": [r.to_string()], "fontSize": 3})), "invalid_args");
    assert_eq!(t.err("text.setStyle", json!({"ids": [tx.to_string()], "fontSize": -3})), "invalid_args");
}

#[test]
fn line_separators_break_lines_inside_a_paragraph() {
    // UF1.9: ⇧Enter inserts U+2028 — a new line (Skia breaks there) in the same paragraph.
    let mut t = T::new();
    let one = t.run("text.create", json!({"characters": "ab"}))[0];
    let ls = t.run("text.create", json!({"characters": "ab\u{2028}cd"}))[0];
    let trailing = t.run("text.create", json!({"characters": "ab\u{2028}"}))[0];
    let h = |t: &T, id| t.doc.get(id).unwrap().size.h;
    assert_eq!((h(&t, one), h(&t, ls), h(&t, trailing)), (19.0, 38.0, 38.0));
    let td = t.doc.get(ls).unwrap().text.clone().unwrap();
    assert_eq!(td.paragraph_count(), 1, "one paragraph");
    assert_eq!(t.doc.get(ls).unwrap().name, "ab", "named after its first line");
}

#[test]
fn text_lengths_in_percent_px_and_auto() {
    // UF2.8: Figma's units — line height px / % / Auto, letter spacing px / % (em/100).
    use vangogh_schema::TextLength::{Percent, Px};
    let mut t = T::new();
    let tx = t.run("text.create", json!({"characters": "Hello\nworld", "fontSize": 20}))[0];
    let ids = json!([tx.to_string()]);
    let text = |t: &T| t.doc.get(tx).unwrap().text.clone().unwrap();
    t.run("text.setStyle", json!({"ids": ids, "lineHeight": "150%", "letterSpacing": "-2%"}));
    assert_eq!((text(&t).line_height, text(&t).letter_spacing), (Some(Percent(150.0)), Percent(-2.0)));
    assert_eq!(t.doc.get(tx).unwrap().size.h, 60.0, "two 30 px lines");
    // The same value in the object form is a no-op; px and Auto in every accepted spelling.
    assert_eq!(t.err("text.setStyle", json!({"ids": ids, "lineHeight": {"value": 150, "unit": "percent"}})), "no_op");
    t.run("text.setStyle", json!({"ids": ids, "lineHeight": "24px", "letterSpacing": 1}));
    assert_eq!((text(&t).line_height, text(&t).letter_spacing), (Some(Px(24.0)), Px(1.0)));
    t.run("text.setStyle", json!({"ids": ids, "lineHeight": "auto"}));
    assert_eq!(text(&t).line_height, None);
    t.run("text.setStyle", json!({"ids": ids, "lineHeight": {"value": 120, "unit": "percent"}}));
    t.run("text.setStyle", json!({"ids": ids, "lineHeight": 0}));
    assert_eq!(text(&t).line_height, None);
    for bad in [json!("tall"), json!("-5%"), json!({"value": 1, "unit": "em"})] {
        assert_eq!(t.err("text.setStyle", json!({"ids": ids, "lineHeight": bad})), "invalid_args", "{bad}");
    }
    assert_eq!(t.err("text.setStyle", json!({"ids": ids, "letterSpacing": "2000%"})), "invalid_args");
    // Ranges: a % run follows its own size; a layer-wide value replaces it.
    t.run(
        "text.setRangeStyle",
        json!({"id": tx.to_string(), "start": 0, "end": 5, "letterSpacing": "10%", "fontSize": 40}),
    );
    let r = text(&t);
    assert_eq!(r.runs[0].style.letter_spacing, Some(Percent(10.0)));
    assert_eq!(r.resolve(Some(&r.runs[0].style)).letter_spacing, 4.0);
    t.run("text.setStyle", json!({"ids": ids, "letterSpacing": {"value": 3, "unit": "percent"}}));
    assert!(text(&t).runs.iter().all(|r| r.style.letter_spacing.is_none()));
    // The Scale tool scales px and leaves % (it follows the scaled size).
    t.run("text.setStyle", json!({"ids": ids, "lineHeight": "120%"}));
    t.run("node.scale", json!({"ids": ids, "factor": 2}));
    assert_eq!((text(&t).line_height, text(&t).letter_spacing), (Some(Percent(120.0)), Percent(3.0)));
    t.run("text.setStyle", json!({"ids": ids, "lineHeight": 30, "letterSpacing": 2}));
    t.run("node.scale", json!({"ids": ids, "factor": 0.5}));
    assert_eq!((text(&t).line_height, text(&t).letter_spacing), (Some(Px(15.0)), Px(1.0)));
    // Paste style carries the unit.
    let other = t.run("text.create", json!({"characters": "Other"}))[0];
    t.run(
        "node.applyStyle",
        json!({"ids": [other.to_string()], "text": {"fontFamily": "Geist", "fontSize": 16, "fontWeight": 400,
            "lineHeight": {"value": 140, "unit": "percent"}, "letterSpacing": "-1%"}}),
    );
    let o = t.doc.get(other).unwrap().text.clone().unwrap();
    assert_eq!((o.line_height, o.letter_spacing), (Some(Percent(140.0)), Percent(-1.0)));
}

#[test]
fn property_edits() {
    let mut t = T::new();
    let p = t.page();
    let a = t.rect(p, 0.0, 0.0, 10.0, 10.0);
    let b = t.rect(p, 20.0, 0.0, 10.0, 10.0);
    let ids = json!([a.to_string(), b.to_string()]);
    t.run("node.rename", json!({"id": a.to_string(), "name": "  Hero  "}));
    assert_eq!(t.doc.get(a).unwrap().name, "Hero");
    t.run("node.setFill", json!({"ids": ids, "color": "#2D9D78"}));
    t.run("node.setFill", json!({"ids": [b.to_string()], "color": null}));
    assert!(t.doc.get(b).unwrap().fills.is_empty());
    t.run("node.setStroke", json!({"ids": ids, "color": "#000"}));
    assert_eq!(t.doc.get(a).unwrap().stroke_weight, 1.0);
    t.run("node.setStroke", json!({"ids": ids, "color": "#000", "weight": 3}));
    assert_eq!(t.doc.get(b).unwrap().stroke_weight, 3.0);
    t.run("node.setOpacity", json!({"ids": ids, "opacity": 0.5}));
    assert_eq!(t.err("node.setOpacity", json!({"ids": ids, "opacity": 2})), "invalid_args");
    t.run("node.setBlendMode", json!({"ids": ids, "mode": "multiply"}));
    assert_eq!(t.doc.get(a).unwrap().blend_mode, Some(vangogh_schema::BlendMode::Multiply));
    t.run("node.setBlendMode", json!({"ids": [b.to_string()], "mode": "normal"}));
    assert_eq!(t.doc.get(b).unwrap().blend_mode, None, "normal is stored as absent");
    assert_eq!(t.err("node.setBlendMode", json!({"ids": ids, "mode": "glow"})), "invalid_args");
    t.run("node.setCornerRadius", json!({"ids": ids, "radius": 6}));
    t.run("node.setVisible", json!({"ids": ids, "value": false}));
    t.run("node.setLocked", json!({"ids": [a.to_string()], "value": true}));
    assert!(!t.doc.get(a).unwrap().visible && t.doc.get(a).unwrap().locked);
    t.run("node.setProperties", json!({"ids": [a.to_string()], "properties": {"size.w": 64, "opacity": 0.25}}));
    assert_eq!(t.doc.get(a).unwrap().size.w, 64.0);
    assert_eq!(
        t.err("node.setProperties", json!({"ids": [a.to_string()], "properties": {"parent": "0:1"}})),
        "invalid_path"
    );
    // Misspelled paths fail instead of "succeeding" without changing anything (H1 R6).
    let v = t.doc.version();
    for p in [json!({"size.width": 200}), json!({"fill": "#f00"}), json!({"cornerradius": 8})] {
        assert_eq!(t.err("node.setProperties", json!({"ids": [a.to_string()], "properties": p})), "invalid_path");
    }
    assert_eq!(t.doc.version(), v);
    t.run("node.resize", json!({"ids": [a.to_string()], "h": 99}));
    assert_eq!(t.doc.get(a).unwrap().size, Size::new(64.0, 99.0));
    t.run("node.setPosition", json!({"id": a.to_string(), "x": 5}));
    assert_eq!(t.doc.get(a).unwrap().transform.e, 5.0);
}

#[test]
fn translate_works_in_page_space_inside_scaled_parents() {
    let mut t = T::new();
    let f = t.run("frame.create", json!({"x": 100, "y": 100, "w": 400, "h": 400}))[0];
    t.run("node.setProperties", json!({"ids": [f.to_string()], "properties": {"transform": {"a": 2, "b": 0, "c": 0, "d": 2, "e": 100, "f": 100}}}));
    let r = t.rect(f, 10.0, 10.0, 10.0, 10.0);
    let before = t.bounds(r);
    t.run("node.translate", json!({"ids": [r.to_string()], "dx": 20, "dy": -10}));
    let after = t.bounds(r);
    assert!((after.x - before.x - 20.0).abs() < 1e-9 && (after.y - before.y + 10.0).abs() < 1e-9);
}

#[test]
fn delete_and_duplicate() {
    let mut t = T::new();
    let f = t.run("frame.create", json!({"device": "phone"}))[0];
    let r = t.rect(f, 0.0, 0.0, 10.0, 10.0);
    let r2 = t.rect(f, 20.0, 0.0, 10.0, 10.0);
    // Duplicating a frame and its child together copies the frame once.
    let copies = t.run("node.duplicate", json!({"ids": [f.to_string(), r.to_string()], "dx": 500}))[0];
    assert_eq!(t.doc.children(copies).len(), 2);
    assert_eq!(t.doc.get(copies).unwrap().transform.e, 500.0);
    // A copy lands directly above its original.
    let c = t.run("node.duplicate", json!({"ids": [r.to_string()]}))[0];
    assert_eq!(t.doc.children(f), &[r, c, r2]);
    t.run("node.delete", json!({"ids": [f.to_string(), r.to_string()]}));
    assert!(t.doc.get(f).is_none() && t.doc.get(r2).is_none());
}

#[test]
fn move_into_keeps_visual_position_and_rejects_cycles() {
    let mut t = T::new();
    let p = t.page();
    let f = t.run("frame.create", json!({"x": 100, "y": 50, "w": 400, "h": 400}))[0];
    let r = t.rect(p, 150.0, 80.0, 10.0, 10.0);
    let before = t.bounds(r);
    t.run("node.move", json!({"ids": [r.to_string()], "parent": f.to_string()}));
    assert_eq!(t.doc.get(r).unwrap().parent, Some(f));
    assert_eq!(t.bounds(r), before);
    assert_eq!(t.doc.get(r).unwrap().transform.e, 50.0);
    let g = t.run("frame.create", json!({"parent": f.to_string(), "w": 10, "h": 10}))[0];
    assert_eq!(t.err("node.move", json!({"ids": [f.to_string()], "parent": g.to_string()})), "cycle");
    assert_eq!(t.err("node.move", json!({"ids": [f.to_string()], "parent": r.to_string()})), "invalid_args");
    // Move to the bottom of the stack.
    t.run("node.move", json!({"ids": [g.to_string()], "parent": f.to_string(), "position": 0}));
    assert_eq!(t.doc.children(f), &[g, r]);
}

#[test]
fn align_and_distribute() {
    let mut t = T::new();
    let p = t.page();
    let a = t.rect(p, 0.0, 0.0, 10.0, 10.0);
    let b = t.rect(p, 50.0, 30.0, 20.0, 20.0);
    let c = t.rect(p, 200.0, 5.0, 10.0, 40.0);
    let ids = json!([a.to_string(), b.to_string(), c.to_string()]);
    t.run("node.align", json!({"ids": ids, "edge": "top"}));
    assert!([a, b, c].iter().all(|id| t.bounds(*id).y == 0.0));
    t.run("node.align", json!({"ids": ids, "edge": "right"}));
    assert!([a, b, c].iter().all(|id| t.bounds(*id).right() == 210.0));

    let x = t.rect(p, 0.0, 300.0, 10.0, 10.0);
    let y = t.rect(p, 15.0, 300.0, 30.0, 10.0);
    let z = t.rect(p, 100.0, 300.0, 10.0, 10.0);
    t.run("node.distribute", json!({"ids": [z.to_string(), x.to_string(), y.to_string()], "axis": "horizontal"}));
    let (bx, by, bz) = (t.bounds(x), t.bounds(y), t.bounds(z));
    assert!(((by.x - bx.right()) - (bz.x - by.right())).abs() < 1e-9);
    assert_eq!(
        t.err("node.distribute", json!({"ids": [x.to_string(), y.to_string()], "axis": "vertical"})),
        "invalid_args"
    );

    // A single layer aligns to its parent frame.
    let f = t.run("frame.create", json!({"x": 1000, "y": 0, "w": 200, "h": 100}))[0];
    let r = t.rect(f, 10.0, 10.0, 20.0, 20.0);
    t.run("node.align", json!({"ids": [r.to_string()], "edge": "horizontalCenter"}));
    assert_eq!(t.bounds(r).center().x, 1100.0);
    // ⇧-click (UF2.18): several layers each align to their parent, not to the selection.
    let s1 = t.rect(f, 10.0, 60.0, 20.0, 20.0);
    let s2 = t.rect(f, 40.0, 70.0, 20.0, 10.0);
    t.run("node.align", json!({"ids": [s1.to_string(), s2.to_string()], "edge": "bottom", "toParent": true}));
    assert_eq!((t.bounds(s1).bottom(), t.bounds(s2).bottom()), (100.0, 100.0));
    assert_eq!(
        t.err("node.align", json!({"ids": [a.to_string(), b.to_string()], "edge": "top", "toParent": true})),
        "invalid_args"
    );
}

#[test]
fn group_and_ungroup_preserve_positions_and_order() {
    let mut t = T::new();
    let p = t.page();
    let a = t.rect(p, 10.0, 10.0, 10.0, 10.0);
    let b = t.rect(p, 40.0, 30.0, 10.0, 10.0);
    let top = t.rect(p, 500.0, 500.0, 10.0, 10.0);
    let (ba, bb) = (t.bounds(a), t.bounds(b));
    let g = t.run("node.group", json!({"ids": [a.to_string(), b.to_string()]}))[0];
    let gn = t.doc.get(g).unwrap();
    assert_eq!(gn.kind, NodeKind::Group);
    assert_eq!(gn.size, Size::new(40.0, 30.0));
    assert_eq!((t.bounds(a), t.bounds(b)), (ba, bb));
    assert_eq!(t.doc.children(p), &[g, top]);
    let kids = t.run("node.ungroup", json!({"ids": [g.to_string()]}));
    assert_eq!(kids, vec![a, b]);
    assert_eq!(t.doc.children(p), &[a, b, top]);
    assert_eq!((t.bounds(a), t.bounds(b)), (ba, bb));
    assert_eq!(t.err("node.ungroup", json!({"ids": [a.to_string()]})), "invalid_args");
    let f = t.run("frame.create", json!({"w": 10, "h": 10}))[0];
    let inner = t.rect(f, 0.0, 0.0, 1.0, 1.0);
    assert_eq!(t.err("node.group", json!({"ids": [a.to_string(), inner.to_string()]})), "invalid_args");
}

#[test]
fn frame_selection_wraps_without_changing_the_canvas() {
    let mut t = T::new();
    let p = t.page();
    let a = t.rect(p, 10.0, 10.0, 10.0, 10.0);
    let b = t.rect(p, 40.0, 30.0, 10.0, 10.0);
    let top = t.rect(p, 500.0, 500.0, 10.0, 10.0);
    let (ba, bb) = (t.bounds(a), t.bounds(b));
    let f = t.run("node.frame", json!({"ids": [b.to_string(), a.to_string()]}))[0];
    let fnode = t.doc.get(f).unwrap();
    assert_eq!(fnode.kind, NodeKind::Frame);
    assert_eq!((fnode.size, fnode.transform.e, fnode.transform.f), (Size::new(40.0, 30.0), 10.0, 10.0));
    assert!(fnode.fills.is_empty() && !fnode.clips_content, "no fill, no clipping: nothing changes on the canvas");
    assert!(fnode.screen.is_none(), "on a page it is a plain top-level frame (Figma), not a screen");
    assert_eq!(t.doc.children(p), &[f, top]);
    assert_eq!(t.doc.children(f), &[a, b], "layer order kept");
    assert_eq!((t.bounds(a), t.bounds(b)), (ba, bb));
    // Inside a frame: a nested frame (no screen header).
    let inner = t.run("node.frame", json!({"ids": [a.to_string()], "name": "Card"}))[0];
    let n = t.doc.get(inner).unwrap();
    assert_eq!((n.name.as_str(), n.parent, n.screen.is_none()), ("Card", Some(f), true));
    assert_eq!(t.bounds(a), ba);
    assert_eq!(t.err("node.frame", json!({"ids": [a.to_string(), top.to_string()]})), "invalid_args");
}

#[test]
fn tidy_up_makes_an_even_grid() {
    let mut t = T::new();
    let p = t.page();
    // A rough row: gaps 10 and 30 → 20 each, tops aligned to the highest.
    let a = t.rect(p, 0.0, 4.0, 10.0, 10.0);
    let b = t.rect(p, 20.0, 0.0, 20.0, 10.0);
    let c = t.rect(p, 70.0, 2.0, 10.0, 10.0);
    t.run("node.tidy", json!({"ids": [c.to_string(), a.to_string(), b.to_string()]}));
    let xs: Vec<(f64, f64)> = [a, b, c].iter().map(|id| (t.bounds(*id).x, t.bounds(*id).y)).collect();
    assert_eq!(xs, vec![(0.0, 0.0), (30.0, 0.0), (70.0, 0.0)]);
    // A rough 2×2 grid: columns as wide as their widest layer.
    let mut t = T::new();
    let p = t.page();
    let a = t.rect(p, 100.0, 100.0, 40.0, 20.0);
    let b = t.rect(p, 160.0, 104.0, 20.0, 20.0);
    let c = t.rect(p, 102.0, 150.0, 20.0, 30.0);
    let d = t.rect(p, 150.0, 140.0, 20.0, 20.0);
    t.run("node.tidy", json!({"ids": [a.to_string(), b.to_string(), c.to_string(), d.to_string()]}));
    // gap x = avg(160-140, 150-122) = 24; gap y = 140 - 124 = 16.
    let at = |t: &T, id| (t.bounds(id).x, t.bounds(id).y);
    assert_eq!(
        (at(&t, a), at(&t, b), at(&t, c), at(&t, d)),
        ((100.0, 100.0), (164.0, 100.0), (100.0, 136.0), (164.0, 136.0))
    );
    assert_eq!(t.err("node.tidy", json!({"ids": [a.to_string()]})), "invalid_args");
}

#[test]
fn set_paints_replaces_a_whole_list() {
    let mut t = T::new();
    let p = t.page();
    let a = t.rect(p, 0.0, 0.0, 10.0, 10.0);
    let ids = json!([a.to_string()]);
    let two = json!([
        {"type": "solid", "color": {"r": 1, "g": 0, "b": 0, "a": 1}},
        {"type": "solid", "color": {"r": 0, "g": 0, "b": 1, "a": 0.5}, "opacity": 0.8, "visible": false}
    ]);
    t.run("node.setPaints", json!({"ids": ids, "list": "fills", "paints": two}));
    let n = t.doc.get(a).unwrap();
    assert_eq!(n.fills.len(), 2);
    assert_eq!(
        n.fills[1],
        Paint::Solid { color: Color { r: 0.0, g: 0.0, b: 1.0, a: 0.5 }, opacity: 0.8, visible: false }
    );
    t.run("node.setStroke", json!({"ids": ids, "color": null, "weight": 0}));
    t.run("node.setPaints", json!({"ids": ids, "list": "strokes", "paints": [{"type": "solid", "color": {"r": 0, "g": 0, "b": 0, "a": 1}}]}));
    assert_eq!(t.doc.get(a).unwrap().stroke_weight, 1.0, "an added stroke shows up");
    let bad = json!([{"type": "solid", "color": {"r": 2, "g": 0, "b": 0, "a": 1}}]);
    assert_eq!(t.err("node.setPaints", json!({"ids": ids, "list": "fills", "paints": bad})), "invalid_args");
    let many: Vec<serde_json::Value> =
        (0..17).map(|_| json!({"type": "solid", "color": {"r": 0, "g": 0, "b": 0, "a": 1}})).collect();
    assert_eq!(t.err("node.setPaints", json!({"ids": ids, "list": "fills", "paints": many})), "invalid_args");
    t.run("node.setPaints", json!({"ids": ids, "list": "fills", "paints": []}));
    assert!(t.doc.get(a).unwrap().fills.is_empty());
    // History labels say what changed.
    let label = |t: &mut T, cmd: &str, args: Value| {
        t.reg.dry_run(&t.doc, &mut t.ids, vangogh_doc::Actor::System, cmd, args).unwrap().0.label
    };
    assert_eq!(label(&mut t, "node.setPaints", json!({"ids": ids, "list": "strokes", "paints": []})), "Change stroke");
    assert_eq!(
        label(&mut t, "node.setProperties", json!({"ids": ids, "properties": {"strokeWeight": 2}})),
        "Change stroke weight"
    );
    assert_eq!(
        label(
            &mut t,
            "node.setProperties",
            json!({"ids": ids, "properties": {"size": {"w": 1, "h": 1}, "transform.e": 3}})
        ),
        "Resize"
    );
    assert_eq!(
        label(&mut t, "node.setProperties", json!({"ids": ids, "properties": {"opacity": 0.5, "name": "x"}})),
        "Change name and opacity"
    );
    assert_eq!(
        label(&mut t, "node.setProperties", json!({"ids": ids, "properties": {"exports": []}})),
        "Set properties"
    );
}

#[test]
fn polygons_and_stars() {
    let mut t = T::new();
    let p = t.page();
    let tri = t.run("shape.createPolygon", json!({"x": 10, "y": 10}))[0];
    let n = t.doc.get(tri).unwrap();
    assert_eq!((n.kind, n.name.as_str(), n.size), (NodeKind::Polygon, "Polygon 1", Size::new(100.0, 100.0)));
    assert_eq!(n.polygon, Some(vangogh_schema::PolygonData { point_count: 3, inner_radius: None }));
    let star = t.run("shape.createStar", json!({"w": 40, "h": 40, "pointCount": 6}))[0];
    assert_eq!(t.doc.get(star).unwrap().polygon.unwrap().inner_radius, Some(0.382));
    t.run("shape.setPolygon", json!({"ids": [star.to_string()], "innerRadius": 0.5}));
    assert_eq!(
        t.doc.get(star).unwrap().polygon,
        Some(vangogh_schema::PolygonData { point_count: 6, inner_radius: Some(0.5) })
    );
    t.run("shape.setPolygon", json!({"ids": [tri.to_string(), star.to_string()], "pointCount": 8}));
    assert_eq!(
        (t.doc.get(tri).unwrap().polygon.unwrap().point_count, t.doc.get(star).unwrap().polygon.unwrap().point_count),
        (8, 8)
    );
    // Validation.
    assert_eq!(t.err("shape.createPolygon", json!({"pointCount": 2})), "invalid_args");
    assert_eq!(t.err("shape.createPolygon", json!({"innerRadius": 0.5})), "invalid_args");
    assert_eq!(t.err("shape.setPolygon", json!({"ids": [star.to_string()], "innerRadius": 0})), "invalid_args");
    assert_eq!(t.err("shape.setPolygon", json!({"ids": [tri.to_string()], "innerRadius": 0.5})), "invalid_args");
    assert_eq!(t.err("shape.setPolygon", json!({"ids": [tri.to_string()]})), "invalid_args");
    let r = t.rect(p, 0.0, 0.0, 1.0, 1.0);
    assert_eq!(t.err("shape.setPolygon", json!({"ids": [r.to_string()], "pointCount": 5})), "invalid_args");
    // Markup creates and patches them.
    let ids = t.run("markup.apply", json!({"markup": "<Star name=\"Rating\" w=24 h=24 points=5 inner=0.45/>"}));
    let s = t.doc.get(ids[0]).unwrap();
    assert_eq!((s.kind, s.polygon.unwrap().inner_radius), (NodeKind::Star, Some(0.45)));
    t.run("markup.apply", json!({"markup": format!("<Polygon id=\"{tri}\" points=6/>")}));
    assert_eq!(t.doc.get(tri).unwrap().polygon.unwrap().point_count, 6);
    assert_eq!(t.err("markup.apply", json!({"markup": "<Polygon w=10 h=10 inner=0.5/>"})), "invalid_args");
    assert_eq!(t.err("markup.apply", json!({"markup": "<Polygon w=10 h=10 points=2.5/>"})), "invalid_args");
}

#[test]
fn effects_are_set_validated_and_cleared() {
    let mut t = T::new();
    let p = t.page();
    let a = t.rect(p, 0.0, 0.0, 10.0, 10.0);
    let ids = json!([a.to_string()]);
    let shadow = json!({"type": "dropShadow", "color": {"r": 0, "g": 0, "b": 0, "a": 0.25}, "y": 4, "blur": 4});
    let exec = |t: &mut T, effects: Value| {
        t.reg.exec(
            &mut t.doc,
            &mut t.ids,
            vangogh_doc::Actor::System,
            "node.setEffects",
            json!({"ids": ids, "effects": effects}),
        )
    };
    let (applied, _) = exec(&mut t, json!([shadow, {"type": "layerBlur", "blur": 2}])).unwrap();
    assert_eq!(applied.tx.label, "Change effects");
    let fx = t.doc.get(a).unwrap().effects.clone().unwrap();
    let shadow = vangogh_schema::Effect::DropShadow {
        color: vangogh_schema::Color::rgba(0.0, 0.0, 0.0, 0.25),
        x: 0.0,
        y: 4.0,
        blur: 4.0,
        spread: 0.0,
        visible: true,
        show_shadow_behind_node: None,
    };
    assert_eq!(fx[0], shadow);
    assert_eq!(fx[1], vangogh_schema::Effect::LayerBlur { blur: 2.0, visible: true });
    assert_eq!(exec(&mut t, json!([{"type": "layerBlur", "blur": -1}])).unwrap_err().code, "invalid_args");
    assert_eq!(exec(&mut t, json!([{"type": "glow", "blur": 1}])).unwrap_err().code, "invalid_args");
    let (applied, _) = exec(&mut t, json!([])).unwrap();
    assert_eq!(applied.tx.label, "Remove effects");
    assert_eq!(t.doc.get(a).unwrap().effects, None, "no effects is stored as absent");
    // Markup: shadow / innerShadow / blur / bgBlur, each replacing only its own kind.
    let r = t.run(
        "markup.apply",
        json!({"markup": "<Rect w=10 h=10 shadow=\"0 4 12 0 #00000033, 0 1 2 0 #0000001A\" blur=3/>"}),
    )[0];
    let fx = t.doc.get(r).unwrap().effects.clone().unwrap();
    assert_eq!(fx.len(), 3);
    t.run("markup.apply", json!({"markup": format!("<Rect id=\"{r}\" shadow=\"none\" bgBlur=20/>")}));
    let fx = t.doc.get(r).unwrap().effects.clone().unwrap();
    assert_eq!(
        fx,
        vec![
            vangogh_schema::Effect::LayerBlur { blur: 3.0, visible: true },
            vangogh_schema::Effect::BackgroundBlur { blur: 20.0, visible: true }
        ]
    );
    assert_eq!(t.err("markup.apply", json!({"markup": "<Rect w=1 h=1 shadow=\"0 4 blue\"/>"})), "invalid_args");
}

#[test]
fn stroke_style_patches_and_normalizes() {
    let mut t = T::new();
    let p = t.page();
    let a = t.rect(p, 0.0, 0.0, 10.0, 10.0);
    let ids = json!([a.to_string()]);
    t.run("node.setStrokeStyle", json!({"ids": ids, "align": "outside", "dashes": [4, 2]}));
    let st = t.doc.get(a).unwrap().stroke_style.clone().unwrap();
    assert_eq!(
        (st.align, st.dashes.clone(), st.join),
        (Some(vangogh_schema::StrokeAlign::Outside), vec![4.0, 2.0], vangogh_schema::StrokeJoin::Miter)
    );
    t.run("node.setStrokeStyle", json!({"ids": ids, "join": "round"}));
    assert_eq!(t.doc.get(a).unwrap().stroke_style.as_ref().unwrap().dashes, vec![4.0, 2.0], "other settings stay");
    t.run("node.setStrokeStyle", json!({"ids": ids, "align": "inside", "dashes": [], "join": "miter"}));
    assert_eq!(t.doc.get(a).unwrap().stroke_style, None, "back to defaults = absent");
    assert_eq!(t.err("node.setStrokeStyle", json!({"ids": ids, "dashes": [0, 0]})), "invalid_args");
    assert_eq!(t.err("node.setStrokeStyle", json!({"ids": ids, "dashes": [-1]})), "invalid_args");
    let line = t.run("shape.createLine", json!({"x1": 0, "y1": 0, "x2": 10, "y2": 0}))[0];
    assert_eq!(t.err("node.setStrokeStyle", json!({"ids": [line.to_string()], "align": "inside"})), "invalid_args");
    t.run("node.setStrokeStyle", json!({"ids": [line.to_string()], "cap": "round", "dashes": [1, 3]}));
    assert_eq!(t.doc.get(line).unwrap().stroke_style.as_ref().unwrap().cap, vangogh_schema::StrokeCap::Round);
    let r = t.run(
        "markup.apply",
        json!({"markup": "<Rect w=10 h=10 stroke=\"#000\" strokeAlign=\"center\" dash=\"4 2\" join=\"round\"/>"}),
    )[0];
    let st = t.doc.get(r).unwrap().stroke_style.clone().unwrap();
    assert_eq!(
        (st.align, st.dashes, st.join),
        (Some(vangogh_schema::StrokeAlign::Center), vec![4.0, 2.0], vangogh_schema::StrokeJoin::Round)
    );
    assert_eq!(t.err("markup.apply", json!({"markup": "<Rect w=1 h=1 dash=\"x\"/>"})), "invalid_args");
    assert_eq!(t.err("markup.apply", json!({"markup": "<Rect w=1 h=1 join=\"wobbly\"/>"})), "invalid_args");
}

#[test]
fn replace_color_everywhere_inside() {
    let mut t = T::new();
    let ids = t.run(
        "markup.apply",
        json!({"markup": r##"<Frame name="Card" w=200 h=100 fill="#1473E6" stroke="#000000" shadow="0 2 4 0 #1473E6">
  <Rect w=10 h=10 fill="#1473E6 linear-gradient(90deg, #1473E6, #FFFFFF)"/>
  <Rect w=10 h=10 fill="#1473E680"/>
</Frame>"##}),
    );
    let card = ids[0];
    t.run("node.replaceColor", json!({"ids": [card.to_string()], "from": "#1473E6", "to": "#2D9D78"}));
    let kids: Vec<_> = t.doc.children(card).to_vec();
    let c = t.doc.get(card).unwrap();
    assert_eq!(c.fills[0].representative_color().to_hex(), "#2D9D78");
    assert_eq!(c.strokes[0].representative_color().to_hex(), "#000000", "other colors stay");
    assert!(
        matches!(&c.effects.as_ref().unwrap()[0], vangogh_schema::Effect::DropShadow { color, .. } if color.to_hex() == "#2D9D78")
    );
    let r1 = t.doc.get(kids[0]).unwrap();
    assert_eq!(r1.fills[1].gradient_css().unwrap(), "linear-gradient(90deg, #2D9D78 0%, #FFFFFF 100%)");
    assert_eq!(
        t.doc.get(kids[1]).unwrap().fills[0].representative_color().to_hex(),
        "#1473E680",
        "a different alpha is a different color"
    );
    assert_eq!(
        t.err("node.replaceColor", json!({"ids": [card.to_string()], "from": "#123456", "to": "#000000"})),
        "no_match"
    );
    assert_eq!(
        t.err("node.replaceColor", json!({"ids": [card.to_string()], "from": "blue", "to": "#000000"})),
        "invalid_args"
    );
    // a = 0.999 (SVG import, alpha math) rounds to an opaque byte: it is "#000000", as the web
    // and the AI see it, so replacing "#000000" finds it (H1 D1: it was "#000000FF", unmatchable).
    let almost = Paint::solid(Color { a: 0.999, ..Color::from_hex("#000000").unwrap() });
    t.run("node.setPaints", json!({"ids": [card.to_string()], "list": "fills", "paints": [almost]}));
    assert_eq!(t.doc.get(card).unwrap().fills[0].representative_color().to_hex(), "#000000");
    t.run("node.replaceColor", json!({"ids": [card.to_string()], "from": "#000000", "to": "#2D9D78"}));
    assert_eq!(t.doc.get(card).unwrap().fills[0].representative_color().to_hex(), "#2D9D78");
}

#[test]
fn apply_style_goes_only_where_it_fits() {
    let mut t = T::new();
    let ids = t.run(
        "markup.apply",
        json!({"markup": r##"<Frame w=300 h=300>
  <Rect name="A" w=10 h=10/>
  <Text name="T">Hello</Text>
  <Line x1=0 y1=0 x2=50 y2=0/>
</Frame>"##}),
    );
    let kids: Vec<NodeId> = t.doc.children(ids[0]).to_vec();
    let all: Vec<String> = kids.iter().map(|k| k.to_string()).collect();
    t.run(
        "node.applyStyle",
        json!({"ids": all, "fills": [{"type": "solid", "color": {"r": 1, "g": 0, "b": 0, "a": 1}}], "opacity": 0.5,
               "cornerRadius": 8, "strokeStyle": {"align": "outside", "dashes": [2, 2]},
               "text": {"fontFamily": "Inter", "fontSize": 32, "fontWeight": 700}}),
    );
    let (rect, text, line) = (t.doc.get(kids[0]).unwrap(), t.doc.get(kids[1]).unwrap(), t.doc.get(kids[2]).unwrap());
    assert_eq!((rect.corner_radius, rect.opacity), (8.0, 0.5));
    assert_eq!(text.corner_radius, 0.0, "radius only on rectangles and frames");
    let tt = text.text.as_ref().unwrap();
    assert_eq!(
        (tt.font_family.as_str(), tt.font_size, tt.font_weight, tt.characters.as_str()),
        ("Inter", 32.0, 700, "Hello")
    );
    assert!(text.size.h > 30.0, "auto-sized text grows with the new style");
    assert!(line.fills.is_empty(), "lines have no fills");
    assert_eq!(line.stroke_style.as_ref().unwrap().align, None, "lines stay centered");
    assert_eq!(rect.text, None);
    assert_eq!(t.err("node.applyStyle", json!({"ids": [all[0]], "opacity": 3})), "invalid_args");
}

#[test]
fn rename_many_in_one_step() {
    let mut t = T::new();
    let p = t.page();
    let a = t.rect(p, 0.0, 0.0, 1.0, 1.0);
    let b = t.rect(p, 0.0, 0.0, 1.0, 1.0);
    let (applied, _) = t
        .reg
        .exec(
            &mut t.doc,
            &mut t.ids,
            vangogh_doc::Actor::System,
            "node.renameMany",
            json!({"renames": [{"id": a.to_string(), "name": " Card 1 "}, {"id": b.to_string(), "name": "Card 2"}]}),
        )
        .unwrap();
    assert_eq!(applied.tx.label, "Rename 2 layers");
    assert_eq!((t.doc.get(a).unwrap().name.as_str(), t.doc.get(b).unwrap().name.as_str()), ("Card 1", "Card 2"));
    assert_eq!(t.err("node.renameMany", json!({"renames": [{"id": a.to_string(), "name": "  "}]})), "invalid_args");
    assert_eq!(t.err("node.renameMany", json!({"renames": []})), "invalid_args");
}

#[test]
fn reorder() {
    let mut t = T::new();
    let p = t.page();
    let a = t.rect(p, 0.0, 0.0, 1.0, 1.0);
    let b = t.rect(p, 0.0, 0.0, 1.0, 1.0);
    let c = t.rect(p, 0.0, 0.0, 1.0, 1.0);
    let d = t.rect(p, 0.0, 0.0, 1.0, 1.0);
    t.run("node.reorder", json!({"ids": [a.to_string()], "direction": "forward"}));
    assert_eq!(t.doc.children(p), &[b, a, c, d]);
    t.run("node.reorder", json!({"ids": [b.to_string(), c.to_string()], "direction": "front"}));
    assert_eq!(t.doc.children(p), &[a, d, b, c]);
    t.run("node.reorder", json!({"ids": [c.to_string()], "direction": "back"}));
    assert_eq!(t.doc.children(p), &[c, a, d, b]);
    t.run("node.reorder", json!({"ids": [d.to_string()], "direction": "backward"}));
    assert_eq!(t.doc.children(p), &[c, d, a, b]);
    // Already at the front: nothing to do.
    assert_eq!(t.err("node.reorder", json!({"ids": [b.to_string()], "direction": "front"})), "no_op");
}

#[test]
fn dry_run_does_not_change_the_document() {
    let t = T::new();
    let mut ids = t.ids.clone();
    let before = t.doc.document().clone();
    let (tx, changes) =
        t.reg.dry_run(&t.doc, &mut ids, Actor::System, "frame.create", json!({"device": "desktop"})).unwrap();
    assert_eq!(tx.ops.len(), 1);
    assert_eq!(changes.created.len(), 1);
    assert_eq!(t.doc.document(), &before);
}

#[test]
fn translate_into_a_parent_moves_and_reparents_in_one_step() {
    let mut t = T::new();
    let p = t.page();
    let f = t.run("frame.create", json!({"x": 100, "y": 50, "w": 400, "h": 400}))[0];
    let r = t.rect(p, 10.0, 10.0, 20.0, 20.0);
    let inner = t.rect(f, 5.0, 5.0, 10.0, 10.0);
    // Drag the page-level rect (and one already in the frame) into the frame, 200 px right.
    t.run(
        "node.translate",
        json!({"ids": [r.to_string(), inner.to_string()], "dx": 200, "dy": 100, "parent": f.to_string()}),
    );
    assert_eq!(t.doc.get(r).unwrap().parent, Some(f));
    assert_eq!(t.bounds(r), Rect::new(210.0, 110.0, 20.0, 20.0));
    assert_eq!(t.doc.get(r).unwrap().transform.e, 110.0, "local to the frame");
    assert_eq!(t.bounds(inner), Rect::new(305.0, 155.0, 10.0, 10.0));
    assert_eq!(*t.doc.children(f).last().unwrap(), r, "dropped layers land on top");
    // And back out onto the page.
    t.run("node.translate", json!({"ids": [r.to_string()], "dx": -300, "dy": 0, "parent": p.to_string()}));
    assert_eq!((t.doc.get(r).unwrap().parent, t.bounds(r)), (Some(p), Rect::new(-90.0, 110.0, 20.0, 20.0)));
    assert_eq!(
        t.err("node.translate", json!({"ids": [f.to_string()], "dx": 1, "parent": inner.to_string()})),
        "invalid_args"
    );
}

#[test]
fn pasted_text_is_measured() {
    // H1 D5: SVG import guesses a text's box (chars × size × 0.55 by size × 1.2); the paste
    // stores Skia's measurement instead, like every other way text arrives (the apply pass).
    let mut t = T::new();
    let p = t.page();
    let text = t.run("text.create", json!({ "characters": "Hello", "fontSize": 16 }))[0];
    let measured = t.doc.get(text).unwrap().size;
    let mut guessed = t.doc.get(text).unwrap().clone();
    guessed.size = Size::new(5.0 * 16.0 * 0.55, 16.0 * 1.2);
    assert_ne!(guessed.size, measured);
    let pasted = t.run("node.paste", json!({ "nodes": [guessed.clone()], "parent": p.to_string() }))[0];
    assert_eq!(t.doc.get(pasted).unwrap().size, measured);
    // The web's SVG import sends no size at all now: measured the same.
    guessed.size = Size::new(0.0, 0.0);
    let pasted = t.run("node.paste", json!({ "nodes": [guessed], "parent": p.to_string() }))[0];
    assert_eq!(t.doc.get(pasted).unwrap().size, measured);
}

#[test]
fn paste_recreates_copied_layers_with_new_ids() {
    let mut t = T::new();
    let p = t.page();
    let screen = t.run("frame.create", json!({"device": "phone", "name": "Login"}))[0];
    let card = t.run(
        "frame.create",
        json!({"parent": screen.to_string(), "x": 20, "y": 40, "w": 200, "h": 100, "name": "Card"}),
    )[0];
    let dot = t.rect(card, 10.0, 10.0, 8.0, 8.0);
    let target = t.run("frame.create", json!({"x": 1000, "y": 0, "w": 400, "h": 400, "name": "Target"}))[0];
    // What the client copies: the subtree, top-level transforms in page space.
    let mut card_node = t.doc.get(card).unwrap().clone();
    card_node.transform = t.doc.world_transform(card);
    let dot_node = t.doc.get(dot).unwrap().clone();
    let nodes = json!([card_node, dot_node]);

    let pasted = t.run("node.paste", json!({"nodes": nodes, "parent": target.to_string(), "dx": 50, "dy": 0}));
    assert_eq!(pasted.len(), 1);
    let copy = pasted[0];
    assert_ne!(copy, card);
    assert_eq!(t.doc.get(copy).unwrap().parent, Some(target));
    assert_eq!(t.bounds(copy), Rect::new(70.0, 40.0, 200.0, 100.0), "same page position + offset");
    let kids = t.doc.children(copy).to_vec();
    assert_eq!(kids.len(), 1);
    assert_ne!(kids[0], dot);
    // At a position: right above the first of Target's layers (paste over a selection, ⇧⌘V).
    let over = t.run(
        "node.paste",
        json!({"nodes": [card_node.clone(), dot_node.clone()], "parent": target.to_string(), "position": 1}),
    )[0];
    assert_eq!(t.doc.children(target), &[copy, over]);
    let under = t.run(
        "node.paste",
        json!({"nodes": [card_node.clone(), dot_node.clone()], "parent": target.to_string(), "position": 0}),
    )[0];
    assert_eq!(t.doc.children(target), &[under, copy, over]);
    assert_eq!(t.bounds(kids[0]), Rect::new(80.0, 50.0, 8.0, 8.0));
    // Pasting a screen into a frame makes it a plain frame; onto the page it stays a screen.
    let mut screen_node = t.doc.get(screen).unwrap().clone();
    screen_node.transform = t.doc.world_transform(screen);
    let into_frame = t.run("node.paste", json!({"nodes": [screen_node.clone()], "parent": target.to_string()}))[0];
    assert!(t.doc.get(into_frame).unwrap().screen.is_none());
    let on_page = t.run("node.paste", json!({"nodes": [screen_node], "parent": p.to_string(), "dx": 500}))[0];
    assert!(t.doc.get(on_page).unwrap().screen.is_some());
    // Errors.
    assert_eq!(t.err("node.paste", json!({"nodes": [], "parent": p.to_string()})), "invalid_args");
    assert_eq!(
        t.err("node.paste", json!({"nodes": [dot_node.clone(), dot_node], "parent": p.to_string()})),
        "invalid_args"
    );
    assert_eq!(t.err("node.paste", json!({"nodes": [card_node], "parent": dot.to_string()})), "invalid_args");
}

#[test]
fn rotation_turns_layers_around_their_center_or_a_pivot() {
    let mut t = T::new();
    let p = t.page();
    let r = t.rect(p, 0.0, 0.0, 100.0, 50.0);
    t.run("node.setRotation", json!({"ids": [r.to_string()], "degrees": 90}));
    let tr = t.doc.get(r).unwrap().transform;
    assert!((crate::edit::rotation_degrees(&tr) - 90.0).abs() < 1e-9);
    // Turned around its center: the bounds swap width and height around (50, 25).
    let b = t.bounds(r);
    assert!(
        (b.x - 25.0).abs() < 1e-9
            && (b.y + 25.0).abs() < 1e-9
            && (b.w - 50.0).abs() < 1e-9
            && (b.h - 100.0).abs() < 1e-9
    );
    assert_eq!(t.err("node.setRotation", json!({"ids": [r.to_string()], "degrees": 90})), "no_op");
    // Relative rotation around a pivot (the page origin): 90° counter-clockwise more.
    t.run("node.rotate", json!({"ids": [r.to_string()], "degrees": 90, "pivot": {"x": 0, "y": 0}}));
    assert!((crate::edit::rotation_degrees(&t.doc.get(r).unwrap().transform) - 180.0).abs() < 1e-9);
    let b = t.bounds(r);
    // Counter-clockwise on screen (y down) maps (x, y) → (y, −x).
    assert!((b.x + 25.0).abs() < 1e-9 && (b.y + 75.0).abs() < 1e-9, "{b:?}");
    // Inside a rotated parent the rotation stays relative to the parent.
    let f = t.run("frame.create", json!({"x": 200, "y": 200, "w": 100, "h": 100}))[0];
    t.run("node.setRotation", json!({"ids": [f.to_string()], "degrees": 30}));
    let c = t.rect(f, 10.0, 10.0, 20.0, 20.0);
    t.run("node.setRotation", json!({"ids": [c.to_string()], "degrees": 15}));
    assert!((crate::edit::rotation_degrees(&t.doc.get(c).unwrap().transform) - 15.0).abs() < 1e-9);
    assert_eq!(t.err("node.rotate", json!({"ids": [c.to_string()], "degrees": 360})), "no_op");
}

#[test]
fn set_geometry_updates_many_layers_in_one_step() {
    let mut t = T::new();
    let p = t.page();
    let a = t.rect(p, 0.0, 0.0, 10.0, 10.0);
    let b = t.rect(p, 20.0, 0.0, 10.0, 10.0);
    t.run(
        "node.setGeometry",
        json!({"items": [
            {"id": a.to_string(), "size": {"w": 20, "h": 20}},
            {"id": b.to_string(), "transform": {"a": 1, "b": 0, "c": 0, "d": 1, "e": 40, "f": 0}, "size": {"w": 20, "h": 20}},
        ]}),
    );
    assert_eq!(t.bounds(a), Rect::new(0.0, 0.0, 20.0, 20.0));
    assert_eq!(t.bounds(b), Rect::new(40.0, 0.0, 20.0, 20.0));
    assert_eq!(t.err("node.setGeometry", json!({"items": []})), "invalid_args");
    assert_eq!(
        t.err("node.setGeometry", json!({"items": [{"id": a.to_string(), "size": {"w": 20, "h": 20}}]})),
        "no_op"
    );
    assert_eq!(
        t.err(
            "node.setGeometry",
            json!({"items": [{"id": a.to_string(), "transform": {"a": 0, "b": 0, "c": 0, "d": 0, "e": 0, "f": 0}}]})
        ),
        "invalid_args"
    );
}

#[test]
fn lines_and_arrows() {
    let mut t = T::new();
    let p = t.page();
    let l = t.run("shape.createLine", json!({"x1": 10, "y1": 10, "x2": 110, "y2": 10}))[0];
    let n = t.doc.get(l).unwrap().clone();
    assert_eq!((n.kind, n.name.as_str(), n.size), (NodeKind::Line, "Line 1", Size::new(100.0, 0.0)));
    assert_eq!(n.parent, Some(p));
    assert_eq!(n.stroke_weight, 1.0);
    let a = t
        .run("shape.createLine", json!({"x1": 0, "y1": 0, "x2": 0, "y2": 50, "endCap": "arrow", "stroke": "#1473E6"}))
        [0];
    let an = t.doc.get(a).unwrap().clone();
    assert_eq!(an.name, "Arrow 1");
    assert_eq!(an.line.unwrap().end_cap, vangogh_schema::LineCap::Arrow);
    // Vertical: turned 90° clockwise on screen, 50 long, ending at (0, 50).
    let (s, e) = crate::line::endpoints(&an);
    assert!((s.x, s.y) == (0.0, 0.0) && e.x.abs() < 1e-9 && (e.y - 50.0).abs() < 1e-9);
    // Move the ends; set caps.
    t.run("line.setPoints", json!({"id": l.to_string(), "x1": 0, "y1": 0, "x2": 30, "y2": 40}));
    assert_eq!(t.doc.get(l).unwrap().size.w, 50.0);
    assert_eq!(t.err("line.setPoints", json!({"id": l.to_string(), "x1": 0, "y1": 0, "x2": 30, "y2": 40})), "no_op");
    t.run("line.setCaps", json!({"ids": [l.to_string()], "startCap": "arrow"}));
    assert_eq!(t.doc.get(l).unwrap().line.unwrap().start_cap, vangogh_schema::LineCap::Arrow);
    let r = t.rect(p, 0.0, 0.0, 10.0, 10.0);
    assert_eq!(t.err("line.setCaps", json!({"ids": [r.to_string()], "endCap": "arrow"})), "invalid_args");
    assert_eq!(
        t.err("shape.createLine", json!({"x1": 0, "y1": 0, "x2": 1, "y2": 1, "strokeWeight": 0})),
        "invalid_args"
    );
    // Lines can't contain layers.
    assert_eq!(t.err("shape.createRectangle", json!({"parent": l.to_string()})), "invalid_args");
}

#[test]
fn pages_duplicate_and_reorder() {
    let mut t = T::new();
    let p1 = t.page();
    t.run("frame.create", json!({"device": "phone", "name": "Login"}));
    let p2 = t.run("page.create", json!({"name": "Flows"}))[0];
    let copy = t.run("page.duplicate", json!({"id": p1.to_string()}))[0];
    assert_eq!(t.doc.pages(), &[p1, copy, p2], "the copy goes right after the original");
    assert_eq!(t.doc.get(copy).unwrap().name, "Page 1 copy");
    assert_eq!(t.doc.children(copy).len(), 1, "with everything on it");
    assert_ne!(t.doc.children(copy)[0], t.doc.children(p1)[0]);
    t.run("page.reorder", json!({"id": p2.to_string(), "position": 0}));
    assert_eq!(t.doc.pages(), &[p2, p1, copy]);
    t.run("page.reorder", json!({"id": p2.to_string(), "position": 9}));
    assert_eq!(t.doc.pages(), &[p1, copy, p2]);
    assert_eq!(t.err("page.reorder", json!({"id": p2.to_string(), "position": 2})), "no_op");
    let f = t.doc.children(p1)[0];
    assert_eq!(t.err("page.duplicate", json!({"id": f.to_string()})), "invalid_args");

    // Equal sibling indexes (two sessions appended a page at once) don't panic (H1 R7).
    let same = t.doc.get(p1).unwrap().index.clone();
    let tie = vangogh_doc::Op::Move { id: copy, parent: vangogh_schema::ROOT_ID, index: same };
    t.doc.apply(Transaction::new(vec![tie], Actor::System, "concurrent insert")).unwrap();
    assert_eq!(t.doc.pages(), &[p1, copy, p2]);
    let copy2 = t.run("page.duplicate", json!({"id": p1.to_string()}))[0];
    t.run("page.reorder", json!({"id": p2.to_string(), "position": 1}));
    // Tied keys can't be split: position 1 lands right after them.
    assert_eq!(t.doc.pages(), &[p1, copy, p2, copy2]);
}

#[test]
fn flip_mirrors_across_the_selection_center() {
    let mut t = T::new();
    let p = t.page();
    let a = t.rect(p, 0.0, 0.0, 10.0, 10.0);
    let b = t.rect(p, 90.0, 20.0, 10.0, 30.0);
    // Selection bounds x ∈ [0, 100]: a lands at the right, b at the left; y untouched.
    t.run("node.flip", json!({"ids": [a.to_string(), b.to_string()], "axis": "horizontal"}));
    assert_eq!(t.bounds(a), Rect::new(90.0, 0.0, 10.0, 10.0));
    assert_eq!(t.bounds(b), Rect::new(0.0, 20.0, 10.0, 30.0));
    let ta = t.doc.get(a).unwrap().transform;
    assert!(ta.a < 0.0 && ta.d > 0.0, "mirrored on x: {ta:?}");
    // Vertical flip of b alone stays in place (its own center) and mirrors y.
    t.run("node.flip", json!({"ids": [b.to_string()], "axis": "vertical"}));
    assert_eq!(t.bounds(b), Rect::new(0.0, 20.0, 10.0, 30.0));
    assert!(t.doc.get(b).unwrap().transform.d < 0.0);
    // Flipping twice restores the original transform.
    t.run("node.flip", json!({"ids": [a.to_string()], "axis": "horizontal"}));
    t.run("node.flip", json!({"ids": [a.to_string()], "axis": "horizontal"}));
    assert!(t.doc.get(a).unwrap().transform.approx_eq(&ta, 1e-9));
    // Children of a flipped frame stay inside it (their transforms are parent-relative).
    let f = t.run("frame.create", json!({"x": 200, "y": 0, "w": 100, "h": 100}))[0];
    let c = t.rect(f, 10.0, 10.0, 20.0, 20.0);
    t.run("node.flip", json!({"ids": [f.to_string()], "axis": "horizontal"}));
    assert_eq!(t.bounds(c), Rect::new(270.0, 10.0, 20.0, 20.0));
    assert_eq!(t.err("node.flip", json!({"ids": [a.to_string()], "axis": "diagonal"})), "invalid_args");
}

#[test]
fn export_settings_are_saved_on_layers() {
    let mut t = T::new();
    let p = t.page();
    let a = t.rect(p, 0.0, 0.0, 10.0, 10.0);
    let b = t.rect(p, 20.0, 0.0, 10.0, 10.0);
    let rows = json!([{"scale": 2, "format": "png", "suffix": "-dark"}, {"scale": 1, "format": "svg"}]);
    t.run("node.setExports", json!({"ids": [a.to_string(), b.to_string()], "exports": rows}));
    let ex = t.doc.get(a).unwrap().exports.clone().unwrap();
    assert_eq!(ex.len(), 2);
    assert_eq!(ex[0].suffix, "-dark");
    assert_eq!(ex[1].suffix, "");
    assert_eq!(t.doc.get(b).unwrap().exports, Some(ex));
    // Same again → no_op; empty list removes them.
    assert_eq!(t.err("node.setExports", json!({"ids": [a.to_string(), b.to_string()], "exports": rows})), "no_op");
    t.run("node.setExports", json!({"ids": [a.to_string()], "exports": []}));
    assert_eq!(t.doc.get(a).unwrap().exports, None);
    // Duplicates keep them.
    let d = t.run("node.duplicate", json!({"ids": [b.to_string()]}))[0];
    assert_eq!(t.doc.get(d).unwrap().exports.as_ref().map(|e| e.len()), Some(2));
    // Validation.
    let bad = |e: Value| json!({"ids": [b.to_string()], "exports": [e]});
    assert_eq!(t.err("node.setExports", bad(json!({"scale": 0, "format": "png"}))), "invalid_args");
    assert_eq!(t.err("node.setExports", bad(json!({"scale": 1, "format": "gif"}))), "invalid_args");
    assert_eq!(t.err("node.setExports", bad(json!({"scale": 1, "format": "png", "suffix": "a/b"}))), "invalid_args");
    assert_eq!(t.err("node.setExports", json!({"ids": [p.to_string()], "exports": rows})), "invalid_args");
}

#[test]
fn markup_creates_and_updates_layers_in_one_step() {
    let mut t = T::new();
    let p = t.page();
    let ids = t.run(
        "markup.apply",
        json!({"markup": r##"
<Screen name="Login" device="phone" x=0 y=0>
  <Text x=24 y=64 size=28 weight=600>Welcome back</Text>
  <Frame name="Card" x=24 y=120 w=345 h=160 fill="#FFFFFF" radius=12 stroke="#E5E5E5">
    <Rect name="Button" x=16 y=100 w=313 h=44 fill="#1473E6" radius=8/>
    <Ellipse x=8 y=8 w=20 h=20 fill="none"/>
  </Frame>
  <Group name="Icons" x=300 y=20>
    <Rect x=0 y=0 w=10 h=10/>
    <Rect x=20 y=5 w=10 h=10/>
  </Group>
  <Line x1=0 y1=300 x2=393 y2=300 arrow="end"/>
</Screen>"##}),
    );
    assert_eq!(ids.len(), 1);
    let screen = t.doc.get(ids[0]).unwrap().clone();
    // The device preset sets the size; name= wins over the preset's name.
    assert_eq!((screen.name.as_str(), screen.size.w, screen.size.h), ("Login", 393.0, 852.0));
    assert_eq!(screen.screen.as_ref().unwrap().device, Device::Phone);
    let kids: Vec<_> = t.doc.children(ids[0]).iter().map(|c| t.doc.get(*c).unwrap().clone()).collect();
    assert_eq!(
        kids.iter().map(|k| k.kind).collect::<Vec<_>>(),
        [NodeKind::Text, NodeKind::Frame, NodeKind::Group, NodeKind::Line]
    );
    let text = &kids[0];
    assert_eq!(
        (text.name.as_str(), text.text.as_ref().unwrap().font_size, text.text.as_ref().unwrap().font_weight),
        ("Welcome back", 28.0, 600)
    );
    assert!(text.size.w > 100.0, "text sizes itself");
    let card = &kids[1];
    assert_eq!((card.corner_radius, card.stroke_weight, card.screen.is_none()), (12.0, 1.0, true));
    let inner: Vec<_> = t.doc.children(card.id).iter().map(|c| t.doc.get(*c).unwrap().clone()).collect();
    assert_eq!(inner[0].name, "Button");
    assert!(inner[1].fills.is_empty(), "fill=\"none\"");
    assert_eq!(kids[2].size, Size::new(30.0, 15.0), "a group is as big as its contents");
    assert_eq!(kids[3].line.unwrap().end_cap, vangogh_schema::LineCap::Arrow);
    assert_eq!(kids[3].size.w, 393.0);

    // Patch by id: only the given attributes change; new children are added inside.
    let button = inner[0].id;
    t.run(
        "markup.apply",
        json!({"markup": format!(r##"<Rect id="{button}" fill="#2D9D78" radius=12/>
<Frame id="{}" name="Card v2"><Text x=16 y=16>Hello</Text></Frame>"##, card.id)}),
    );
    let b = t.doc.get(button).unwrap();
    assert_eq!((b.corner_radius, b.size.w, b.name.as_str()), (12.0, 313.0, "Button"));
    assert_eq!(t.doc.get(card.id).unwrap().name, "Card v2");
    assert_eq!(t.doc.children(card.id).len(), 3);

    // Errors: precise, and nothing changes.
    let e = t
        .reg
        .exec(&mut t.doc, &mut t.ids, vangogh_doc::Actor::System, "markup.apply", json!({"markup": "<Rect x=1/>"}))
        .unwrap_err();
    assert!(e.message.contains("needs w and h"), "{}", e.message);
    let e = t
        .reg
        .exec(
            &mut t.doc,
            &mut t.ids,
            vangogh_doc::Actor::System,
            "markup.apply",
            json!({"markup": "<Frame w=1 h=1>\n  <Rect w=1 h=1 colour=\"red\"/>\n</Frame>"}),
        )
        .unwrap_err();
    assert!(e.message.starts_with("line 2, column 17:") && e.message.contains("colour"), "{}", e.message);
    assert_eq!(t.err("markup.apply", json!({"markup": "<Screen/>", "parent": card.id.to_string()})), "invalid_args");
    assert_eq!(t.err("markup.apply", json!({"markup": format!("<Rect id=\"{button}\" fill=\"#2D9D78\"/>")})), "no_op");
    assert_eq!(t.err("markup.apply", json!({"markup": format!("<Ellipse id=\"{button}\"/>")})), "invalid_args");
    assert_eq!(t.err("markup.apply", json!({"markup": "<Rect w=1 h=1 fill=\"blue\"/>"})), "invalid_args");
    // Gradients in fill/stroke, alongside solid paints.
    t.run(
        "markup.apply",
        json!({"markup": format!("<Rect id=\"{button}\" fill=\"#FFFFFF linear-gradient(90deg, #1473E6, #7B61FF)\"/>")}),
    );
    let fills = t.doc.get(button).unwrap().fills.clone();
    assert_eq!(fills.len(), 2);
    assert_eq!(fills[1].gradient_css().unwrap(), "linear-gradient(90deg, #1473E6 0%, #7B61FF 100%)");
    assert_eq!(
        t.err("markup.apply", json!({"markup": "<Rect w=1 h=1 fill=\"linear-gradient(#FFF)\"/>"})),
        "invalid_args"
    );
    // Blend modes: set, clear with "normal", reject unknown ones.
    t.run("markup.apply", json!({"markup": format!("<Rect id=\"{button}\" blend=\"multiply\"/>")}));
    assert_eq!(t.doc.get(button).unwrap().blend_mode, Some(vangogh_schema::BlendMode::Multiply));
    t.run("markup.apply", json!({"markup": format!("<Rect id=\"{button}\" blend=\"normal\"/>")}));
    assert_eq!(t.doc.get(button).unwrap().blend_mode, None);
    assert_eq!(t.err("markup.apply", json!({"markup": "<Rect w=1 h=1 blend=\"glow\"/>"})), "invalid_args");
    let _ = p;
}

#[test]
fn vectors_from_path_data_are_placed_at_their_bounds() {
    let mut t = T::new();
    let id = t.run("shape.createVector", json!({"path": "M10 20 L30 20 L30 60", "x": 100}))[0];
    let n = t.doc.get(id).unwrap().clone();
    assert_eq!(n.kind, NodeKind::Vector);
    assert_eq!(n.name, "Vector 1");
    assert_eq!((n.transform.e, n.transform.f), (110.0, 20.0));
    assert_eq!(n.size, Size::new(20.0, 40.0));
    let v = n.vector.as_ref().unwrap();
    assert_eq!((v.vertices[0].x, v.vertices[0].y), (0.0, 0.0));
    assert!(v.regions.is_empty());
    // Pen defaults: a 1 px black stroke, no fill.
    assert!(n.fills.is_empty());
    assert_eq!(n.stroke_weight, 1.0);
    assert_eq!(n.strokes.len(), 1);
    // With a fill there is no default stroke; closed paths become a region.
    let f = t.run("shape.createVector", json!({"path": "M0 0 H10 V10 Z", "fill": "#FF0000"}))[0];
    let f = t.doc.get(f).unwrap();
    assert!(f.strokes.is_empty());
    assert_eq!(f.vector.as_ref().unwrap().regions.len(), 1);
    // "none" says no fill or stroke ("" still works: it streams badly through tool calls).
    for none in ["none", ""] {
        let v = t.run("shape.createVector", json!({"path": "M0 0 H10 V10 Z", "fill": "#FF0000", "stroke": none}))[0];
        assert!(t.doc.get(v).unwrap().strokes.is_empty());
        let v = t.run("shape.createVector", json!({"path": "M0 0 H10", "fill": none}))[0];
        assert!(t.doc.get(v).unwrap().fills.is_empty());
    }
    // Bad input.
    assert_eq!(t.err("shape.createVector", json!({"path": "M0 0"})), "invalid_args");
    assert_eq!(t.err("shape.createVector", json!({"path": "M0 0 Q"})), "invalid_args");
    assert_eq!(t.err("shape.createVector", json!({})), "invalid_args");
    let net = json!({"vertices": [{"x": 0, "y": 0}], "segments": [{"start": 0, "end": 3}]});
    assert_eq!(t.err("shape.createVector", json!({"network": net})), "invalid_args");
}

#[test]
fn set_network_renormalizes_and_keeps_the_drawing_in_place() {
    let mut t = T::new();
    let id = t.run("shape.createVector", json!({"path": "M0 0 L20 20", "x": 50, "y": 50}))[0];
    // New geometry in the layer's own coordinates, reaching left/up past its origin.
    t.run("vector.setNetwork", json!({"id": id.to_string(), "path": "M-10 -10 L20 20 L20 0 Z"}));
    let n = t.doc.get(id).unwrap();
    assert_eq!((n.transform.e, n.transform.f), (40.0, 40.0));
    assert_eq!(n.size, Size::new(30.0, 30.0));
    assert_eq!(t.bounds(id), Rect::new(40.0, 40.0, 30.0, 30.0));
    // A network works too, and an identical one is a no-op.
    let net = serde_json::to_value(n.vector.clone().unwrap()).unwrap();
    assert_eq!(t.err("vector.setNetwork", json!({"id": id.to_string(), "network": net})), "no_op");
    // Shapes become vectors (tests/graphics.rs); frames and other layers don't.
    let r = t.run("frame.create", json!({"x": 0, "y": 0, "w": 10, "h": 10}))[0];
    assert_eq!(t.err("vector.setNetwork", json!({"id": r.to_string(), "path": "M0 0 L1 1"})), "invalid_args");
    assert_eq!(
        t.err("vector.setNetwork", json!({"id": id.to_string(), "path": "M0 0 L1 1", "network": net})),
        "invalid_args"
    );
}

#[test]
fn flatten_converts_a_shape_in_place() {
    let mut t = T::new();
    let r = t.rect(t.page(), 10.0, 20.0, 100.0, 50.0);
    t.run("node.setCornerRadius", json!({"ids": [r.to_string()], "radius": 8}));
    t.run("node.setStroke", json!({"ids": [r.to_string()], "color": "#000000", "weight": 2}));
    t.run("node.setRotation", json!({"ids": [r.to_string()], "degrees": 30}));
    let before = t.bounds(r);
    let fills = t.doc.get(r).unwrap().fills.clone();
    let sel = t.run("node.flatten", json!({"ids": [r.to_string()]}));
    assert_eq!(sel, vec![r], "the layer keeps its id");
    let n = t.doc.get(r).unwrap();
    assert_eq!(n.kind, NodeKind::Vector);
    assert_eq!(n.fills, fills);
    assert_eq!(n.corner_radius, 0.0);
    assert_eq!(n.stroke_style.as_ref().unwrap().align, Some(vangogh_schema::StrokeAlign::Inside));
    let after = t.bounds(r);
    for (a, b) in [(before.x, after.x), (before.y, after.y), (before.w, after.w), (before.h, after.h)] {
        assert!((a - b).abs() < 1e-6, "{before:?} vs {after:?}");
    }
    assert_eq!(t.err("node.flatten", json!({"ids": [r.to_string()]})), "no_op");
    let text = t.run("text.create", json!({"characters": "Hi"}))[0];
    assert_eq!(t.err("node.flatten", json!({"ids": [text.to_string()]})), "invalid_args");
}

#[test]
fn flatten_merges_several_shapes_and_groups() {
    let mut t = T::new();
    let a = t.rect(t.page(), 0.0, 0.0, 10.0, 10.0);
    let b = t.run("shape.createEllipse", json!({"x": 20, "y": 0, "w": 10, "h": 10, "fill": "#00FF00"}))[0];
    let c = t.rect(t.page(), 0.0, 30.0, 5.0, 5.0);
    let g = t.run("node.group", json!({"ids": [b.to_string(), c.to_string()]}))[0];
    let fill_a = t.doc.get(a).unwrap().fills.clone();
    let sel = t.run("node.flatten", json!({"ids": [a.to_string(), g.to_string()]}));
    let v = t.doc.get(sel[0]).unwrap();
    assert_eq!(v.kind, NodeKind::Vector);
    assert_eq!(v.name, "Vector 1");
    assert_eq!(v.fills, fill_a, "the bottom layer's style");
    assert_eq!(v.vector.as_ref().unwrap().regions.len(), 3);
    assert!(t.doc.get(a).is_none() && t.doc.get(g).is_none() && t.doc.get(b).is_none());
    let bb = t.bounds(sel[0]);
    assert!((bb.w - 30.0).abs() < 1e-9 && (bb.h - 35.0).abs() < 1e-9 && bb.x.abs() < 1e-9, "{bb:?}");
}

#[test]
fn markup_creates_and_updates_vectors() {
    let mut t = T::new();
    let sel = t.run("markup.apply", json!({"markup": "<Vector name=\"Check\" x=10 y=10 d=\"M2 12 L9 19 L22 4\" stroke=\"#1473E6\" strokeWeight=2/>"}));
    let id = sel[0];
    let n = t.doc.get(id).unwrap().clone();
    assert_eq!(n.name, "Check");
    assert_eq!((n.transform.e, n.transform.f), (12.0, 14.0));
    assert_eq!(n.size, Size::new(20.0, 15.0));
    assert_eq!(n.stroke_weight, 2.0);
    // Only fillRule changes.
    t.run(
        "markup.apply",
        json!({"markup": format!("<Vector id=\"{id}\" d=\"M0 0 H10 V10 Z M2 2 H8 V8 Z\" fillRule=\"evenodd\"/>")}),
    );
    let n = t.doc.get(id).unwrap();
    assert_eq!(n.vector.as_ref().unwrap().regions[0].winding_rule, vangogh_schema::WindingRule::Evenodd);
    assert_eq!(n.size, Size::new(10.0, 10.0));
    assert_eq!(t.err("markup.apply", json!({"markup": "<Vector x=0 y=0/>"})), "invalid_args");
    assert_eq!(t.err("markup.apply", json!({"markup": "<Vector d=\"M0 0 L1\"/>"})), "invalid_args");
    // Vertex/segment counts (the outline's summary of long paths) only read back unchanged.
    let net = t.doc.get(id).unwrap().vector.clone().unwrap();
    let echo = format!("<Vector id=\"{id}\" vertices={} segments={}/>", net.vertices.len(), net.segments.len());
    assert_eq!(t.err("markup.apply", json!({ "markup": echo })), "no_op");
    let changed = format!("<Vector id=\"{id}\" vertices=3/>");
    assert_eq!(t.err("markup.apply", json!({ "markup": changed })), "invalid_args");
}

#[test]
fn markup_patches_rotation_and_line_ends_like_the_outline_writes_them() {
    // H1 R13, R14.
    let mut t = T::new();
    let r = t.rect(t.page(), 10.0, 10.0, 40.0, 20.0);
    t.run("node.flip", json!({"ids": [r.to_string()], "axis": "horizontal"}));
    let flipped = t.doc.get(r).unwrap().transform;
    // A new angle keeps the flip (a 180° turn would also mirror it vertically).
    t.run("markup.apply", json!({"markup": format!("<Rect id=\"{r}\" rotation=90/>")}));
    let n = t.doc.get(r).unwrap().transform;
    assert!((n.determinant() - flipped.determinant()).abs() < 1e-9, "still mirrored");
    assert!((-n.rotation().to_degrees() - 90.0).abs() < 1e-9);
    // Lines take new ends and arrows.
    let l = t.run("shape.createLine", json!({"x1": 0, "y1": 0, "x2": 100, "y2": 0}))[0];
    t.run("markup.apply", json!({"markup": format!("<Line id=\"{l}\" x2=0 y2=50 arrow=\"both\"/>")}));
    let n = t.doc.get(l).unwrap();
    assert!((n.size.w - 50.0).abs() < 1e-9 && n.line.unwrap().start_cap == vangogh_schema::LineCap::Arrow);
}

#[test]
fn images_are_rectangles_with_an_image_fill() {
    let mut t = T::new();
    let hash = "0123456789abcdef".repeat(4);
    let id = t.run("image.place", json!({"hash": hash, "width": 640, "height": 480, "x": 10, "name": "photo.jpg"}))[0];
    let n = t.doc.get(id).unwrap();
    assert_eq!((n.kind, n.name.as_str(), n.size), (NodeKind::Rectangle, "photo.jpg", Size::new(640.0, 480.0)));
    assert!(matches!(&n.fills[0], Paint::Image { hash: h, width: 640, .. } if *h == hash));
    assert_eq!(t.err("image.place", json!({"hash": "nope", "width": 1, "height": 1})), "invalid_args");
    assert_eq!(t.err("image.place", json!({"hash": hash, "width": 0, "height": 1})), "invalid_args");
    // Markup reads and writes them (the AI can move an image or reuse its paint).
    let markup = format!("<Rect name=\"Copy\" x=0 y=0 w=64 h=48 fill=\"image({hash} 640x480 fit)\"/>");
    let copy = t.run("markup.apply", json!({ "markup": markup }))[0];
    assert!(matches!(
        &t.doc.get(copy).unwrap().fills[0],
        Paint::Image { scale_mode: vangogh_schema::ImageScaleMode::Fit, .. }
    ));
    assert_eq!(t.err("markup.apply", json!({"markup": "<Rect w=1 h=1 fill=\"image(zz 1x1)\"/>"})), "invalid_args");
}

#[test]
fn boolean_groups_combine_live_and_flatten_exactly() {
    let mut t = T::new();
    let a = t.rect(t.page(), 0.0, 0.0, 100.0, 100.0);
    t.run("node.setFill", json!({"ids": [a.to_string()], "color": "#FF0000"}));
    let b = t.run("shape.createEllipse", json!({"x": 50, "y": 50, "w": 100, "h": 100}))[0];
    let id = t.run("boolean.create", json!({"ids": [b.to_string(), a.to_string()], "op": "subtract"}))[0];
    let g = t.doc.get(id).unwrap().clone();
    assert_eq!((g.kind, g.name.as_str()), (NodeKind::BooleanOp, "Subtract 1"));
    assert_eq!(g.boolean.unwrap().op, vangogh_schema::BooleanOperation::Subtract);
    assert_eq!(g.fills, t.doc.get(a).unwrap().fills, "the bottom shape's look");
    assert_eq!(t.doc.children(id), &[a, b], "children bottom to top");
    assert_eq!(t.bounds(id), Rect::new(0.0, 0.0, 150.0, 150.0));
    assert_eq!(t.bounds(a), Rect::new(0.0, 0.0, 100.0, 100.0), "children keep their place on the page");
    // Change the operation; booleans can't hold text.
    t.run("boolean.setOp", json!({"ids": [id.to_string()], "op": "union"}));
    assert_eq!(t.doc.get(id).unwrap().boolean.unwrap().op, vangogh_schema::BooleanOperation::Union);
    let text = t.run("text.create", json!({"characters": "Hi"}))[0];
    let c = t.rect(t.page(), 300.0, 0.0, 10.0, 10.0);
    assert_eq!(
        t.err("boolean.create", json!({"ids": [text.to_string(), c.to_string()], "op": "union"})),
        "invalid_args"
    );
    assert_eq!(t.err("boolean.create", json!({"ids": [c.to_string()], "op": "union"})), "invalid_args");
    // Flatten: the union outline as a vector (the square plus the circle's overhang).
    t.run("boolean.setOp", json!({"ids": [id.to_string()], "op": "subtract"}));
    let sel = t.run("node.flatten", json!({"ids": [id.to_string()]}));
    let v = t.doc.get(sel[0]).unwrap();
    assert_eq!(v.kind, NodeKind::Vector);
    assert!(t.doc.get(a).is_none(), "the shapes are gone");
    let bb = t.bounds(sel[0]);
    assert!(bb.w > 99.0 && bb.w < 101.0 && bb.h > 99.0 && bb.h < 101.0, "subtract keeps the square's extent: {bb:?}");
    assert!(v.vector.as_ref().unwrap().segments.iter().any(|s| !s.is_straight()), "the bite stays a curve");
}

#[test]
fn ungrouping_a_boolean_releases_its_shapes() {
    let mut t = T::new();
    let a = t.rect(t.page(), 0.0, 0.0, 10.0, 10.0);
    let b = t.rect(t.page(), 5.0, 5.0, 10.0, 10.0);
    let id = t.run("boolean.create", json!({"ids": [a.to_string(), b.to_string()], "op": "intersect"}))[0];
    t.run("node.ungroup", json!({"ids": [id.to_string()]}));
    assert!(t.doc.get(id).is_none());
    assert_eq!(t.bounds(b), Rect::new(5.0, 5.0, 10.0, 10.0));
}

#[test]
fn resizing_a_group_scales_its_layers() {
    // A group is as big as what it holds: resized, it scales its layers (Figma) instead of
    // fitting straight back around them.
    let mut t = T::new();
    let p = t.page();
    let a = t.rect(p, 100.0, 100.0, 10.0, 10.0);
    let b = t.rect(p, 120.0, 100.0, 10.0, 10.0);
    let c = t.rect(p, 100.0, 120.0, 30.0, 10.0);
    let inner = t.run("node.group", json!({ "ids": [a.to_string(), b.to_string()] }))[0];
    let g = t.run("node.group", json!({ "ids": [inner.to_string(), c.to_string()] }))[0];
    assert_eq!(t.bounds(g), Rect::new(100.0, 100.0, 30.0, 30.0));
    t.run("node.resize", json!({ "ids": [g.to_string()], "w": 60, "h": 90 }));
    assert_eq!(t.bounds(g), Rect::new(100.0, 100.0, 60.0, 90.0));
    assert_eq!(t.bounds(a), Rect::new(100.0, 100.0, 20.0, 30.0));
    assert_eq!(t.bounds(b), Rect::new(140.0, 100.0, 20.0, 30.0));
    assert_eq!(t.bounds(inner), Rect::new(100.0, 100.0, 60.0, 30.0));
    assert_eq!(t.bounds(c), Rect::new(100.0, 160.0, 60.0, 30.0));
}

#[test]
fn ungrouping_adjacent_groups_keeps_layer_order() {
    // H1 R20: each group's children were spread up to the next sibling's index, so two
    // adjacent groups' ranges overlapped and their children interleaved.
    let mut t = T::new();
    let p = t.page();
    let kids: String = (0..64).map(|i| format!("<Rect x={i} y=0 w=1 h=1/>")).collect();
    let markup = format!("<Rect w=1 h=1/><Group>{kids}</Group><Group>{kids}</Group><Rect w=1 h=1/>");
    let top = t.run("markup.apply", json!({ "markup": markup }));
    let mut order = vec![top[0]];
    order.extend(t.doc.children(top[1]));
    order.extend(t.doc.children(top[2]));
    order.push(top[3]);
    t.run("node.ungroup", json!({ "ids": [top[1].to_string(), top[2].to_string()] }));
    assert_eq!(t.doc.children(p), order.as_slice());
}

#[test]
fn echoing_markup_keeps_hidden_paints_effects_and_spaces() {
    // H1 R22: fill, stroke and shadow replaced whole lists, deleting the hidden entries the
    // outline doesn't show; text was trimmed; gap="8px" was rejected.
    let mut t = T::new();
    let r = t.rect(t.page(), 0.0, 0.0, 10.0, 10.0);
    let hidden = |hex: &str| Paint::Solid { color: Color::from_hex(hex).unwrap(), opacity: 1.0, visible: false };
    let red = Paint::solid(Color::from_hex("#FF0000").unwrap());
    let shadow = vangogh_schema::Effect::DropShadow {
        color: Color::from_hex("#00000040").unwrap(),
        x: 0.0,
        y: 4.0,
        blur: 8.0,
        spread: 0.0,
        visible: true,
        show_shadow_behind_node: None,
    };
    let off = vangogh_schema::Effect::DropShadow {
        color: Color::from_hex("#FF000080").unwrap(),
        x: 2.0,
        y: 2.0,
        blur: 0.0,
        spread: 0.0,
        visible: false,
        show_shadow_behind_node: None,
    };
    t.doc
        .apply(Transaction::new(
            vec![
                vangogh_doc::Op::set(r, "fills", vec![hidden("#0000FF"), red.clone()]),
                vangogh_doc::Op::set(r, "strokes", vec![red.clone(), hidden("#00FF00")]),
                vangogh_doc::Op::set(r, "strokeWeight", 1.0),
                vangogh_doc::Op::set(r, "effects", vec![off, shadow]),
            ],
            Actor::System,
            "setup",
        ))
        .unwrap();
    let before = t.doc.get(r).unwrap().clone();
    let echo = format!(
        "<Rect id=\"{r}\" x=0 y=0 w=10 h=10 fill=\"#FF0000\" stroke=\"#FF0000\" strokeWeight=1 shadow=\"0 4 8 0 #00000040\"/>"
    );
    assert_eq!(t.err("markup.apply", json!({ "markup": echo })), "no_op");
    assert_eq!(t.doc.get(r).unwrap(), &before);
    // A different visible paint replaces the list, as before.
    t.run("markup.apply", json!({ "markup": format!("<Rect id=\"{r}\" fill=\"#00FF00\"/>") }));
    assert_eq!(t.doc.get(r).unwrap().fills.len(), 1);

    let tx = t.run("markup.apply", json!({ "markup": "<Text> two  spaces </Text>" }))[0];
    assert_eq!(text_of(&t, tx).characters, " two  spaces ");
    let f = t.run(
        "markup.apply",
        json!({ "markup": "<Frame layout=\"grid\" columnGap=\"8px\" rowGap=\" 4 \" w=100 h=100/><Frame layout=\"horizontal\" gap=\"6px\" w=100 h=100/>" }),
    );
    let grid = t.doc.get(f[0]).unwrap().auto_layout.clone().unwrap().grid.unwrap();
    assert_eq!((grid.column_gap, grid.row_gap), (8.0, 4.0));
    assert_eq!(t.doc.get(f[1]).unwrap().auto_layout.as_ref().unwrap().gap, 6.0);
}

#[test]
fn markup_names_each_layer_once_and_does_not_move_layers() {
    // H1 R21: a second element with the same id patched from the document, not the first
    // patch, so the first one's changes were lost; nesting a layer that lives elsewhere was
    // silently ignored (in a patched element) or reported as "no layer has id" (in a new one).
    let mut t = T::new();
    let p = t.page();
    let f = t.run("markup.apply", json!({ "markup": "<Frame x=0 y=0 w=100 h=100/>" }))[0];
    let r = t.rect(p, 0.0, 0.0, 10.0, 10.0);
    let twice = t.error("markup.apply", json!({ "markup": format!("<Rect id=\"{r}\" x=5/><Rect id=\"{r}\" y=9/>") }));
    assert!(twice.message.contains(&format!("{r} appears twice")), "{}", twice.message);
    let into = format!("node.translate {{\"ids\": [\"{r}\"], \"parent\": \"{f}\"}}");
    let nested =
        t.error("markup.apply", json!({ "markup": format!("<Frame id=\"{f}\"><Rect id=\"{r}\" x=3/></Frame>") }));
    assert!(nested.message.contains(&into), "{}", nested.message);
    let in_new = t.error("markup.apply", json!({ "markup": format!("<Frame><Rect id=\"{r}\"/></Frame>") }));
    assert!(
        in_new.message.contains("existing layer") && in_new.message.contains("node.translate"),
        "{}",
        in_new.message
    );
    // Where it is, a nested layer is patched as before.
    t.run("node.translate", json!({ "ids": [r.to_string()], "parent": f.to_string() }));
    t.run("markup.apply", json!({ "markup": format!("<Frame id=\"{f}\"><Rect id=\"{r}\" x=3/></Frame>") }));
    assert_eq!(t.bounds(r).x, 3.0);
}

fn text_of(t: &T, id: NodeId) -> vangogh_schema::TextData {
    t.doc.get(id).unwrap().text.clone().unwrap()
}

#[test]
fn rich_text_commands() {
    let mut t = T::new();
    let p = t.page().to_string();
    let tx = t.run("text.create", json!({"parent": p, "x": 0, "y": 0, "characters": "Sign up for free today"}))[0];
    let id = tx.to_string();
    assert_eq!(t.doc.get(tx).unwrap().name, "Sign up for free today");
    let w0 = t.doc.get(tx).unwrap().size.w;
    // By match: every occurrence; the box grows with the bolder text.
    t.run("text.setRangeStyle", json!({"id": id, "match": "free", "fontWeight": 700, "fills": [{"type": "solid", "color": {"r": 1, "g": 0, "b": 0, "a": 1}, "opacity": 1, "visible": true}]}));
    let d = text_of(&t, tx);
    assert_eq!((d.runs.len(), d.runs[0].start, d.runs[0].end), (1, 12, 16));
    assert!(t.doc.get(tx).unwrap().size.w > w0);
    // By range, then the layer-wide weight clears the range's weight but keeps its color.
    t.run(
        "text.setRangeStyle",
        json!({"id": id, "start": 0, "end": 7, "decoration": "underline", "link": "https://vangogh.design"}),
    );
    t.run(
        "text.setStyle",
        json!({"ids": [id], "fontWeight": 500, "italic": true, "case": "upper", "truncate": true, "maxLines": 2}),
    );
    let d = text_of(&t, tx);
    assert_eq!(d.runs.len(), 2);
    assert_eq!(d.runs[1].style.font_weight, None);
    assert!(d.runs[1].style.fills.is_some());
    assert!(d.italic && d.truncate && d.max_lines == Some(2));
    assert_eq!(t.err("text.setRangeStyle", json!({"id": id, "match": "nope", "italic": true})), "no_match");
    assert_eq!(t.err("text.setRangeStyle", json!({"id": id, "start": 0, "end": 99, "italic": true})), "invalid_args");
    assert_eq!(t.err("text.setRangeStyle", json!({"id": id, "start": 0, "end": 2})), "invalid_args");
    assert_eq!(
        t.err("text.setRangeStyle", json!({"id": id, "start": 0, "end": 2, "link": "javascript:alert(1)"})),
        "invalid_args"
    );
    // "none" removes a link (as "" does).
    let linked = |t: &T| text_of(t, tx).runs.iter().any(|r| r.style.link.is_some());
    assert!(linked(&t));
    t.run("text.setRangeStyle", json!({"id": id, "start": 0, "end": 7, "link": "none"}));
    assert!(!linked(&t));
    // Editing keeps styles outside the change, and the auto name follows the content.
    t.run("text.setContent", json!({"id": id, "characters": "Sign up for free now"}));
    let n = t.doc.get(tx).unwrap();
    assert_eq!(n.name, "Sign up for free now");
    assert_eq!(n.text.as_ref().unwrap().runs[1].end, 16);
    // A renamed layer keeps its name.
    t.run("node.rename", json!({"id": id, "name": "CTA"}));
    t.run("text.setContent", json!({"id": id, "characters": "Join"}));
    assert_eq!(t.doc.get(tx).unwrap().name, "CTA");
    // Full rich replace.
    t.run("text.setContent", json!({"id": id, "characters": "a\nb", "runs": [{"start": 0, "end": 1, "style": {"fontSize": 30}}], "paragraphs": [{"list": "bullet"}, {}]}));
    let d = text_of(&t, tx);
    assert_eq!((d.runs.len(), d.paragraphs.len()), (1, 2));
    assert_eq!(t.err("text.setContent", json!({"id": id, "characters": "a", "paragraphs": [{}, {}]})), "invalid_args");
    // The whole text at once (the in-place editor's commit): base style changes included, one step.
    let mut full = text_of(&t, tx);
    full.characters = "Hello\nworld".into();
    full.align = vangogh_schema::TextAlign::Center;
    full.runs = vec![vangogh_schema::TextRun {
        start: 0,
        end: 5,
        style: vangogh_schema::TextStyle { italic: Some(false), font_weight: Some(700), ..Default::default() },
    }];
    full.paragraphs = vec![];
    t.run("text.setContent", json!({"id": id, "text": full}));
    let d = text_of(&t, tx);
    assert_eq!((d.align, d.runs.len(), d.characters.as_str()), (vangogh_schema::TextAlign::Center, 1, "Hello\nworld"));
    assert_eq!(t.err("text.setContent", json!({"id": id, "text": d, "characters": "x"})), "invalid_args");
    assert_eq!(t.err("text.setContent", json!({"id": id})), "invalid_args");
    // text.create takes runs and lists too.
    let p = t.page().to_string();
    let rich = t.run("text.create", json!({"parent": p, "characters": "a\nb", "runs": [{"start": 0, "end": 1, "style": {"italic": true}}], "paragraphs": [{"list": "bullet"}, {"list": "bullet"}]}))[0];
    assert_eq!(text_of(&t, rich).paragraphs.len(), 2);
}

#[test]
fn text_lists_and_find_replace() {
    let mut t = T::new();
    let p = t.page().to_string();
    let a = t.run("text.create", json!({"parent": p, "x": 0, "y": 0, "characters": "Milk\nEggs\nBread"}))[0];
    let h0 = t.doc.get(a).unwrap().size.h;
    t.run("text.setList", json!({"ids": [a.to_string()], "start": 5, "end": 14, "list": "ordered"}));
    let d = text_of(&t, a);
    assert_eq!(d.paragraphs.iter().map(|p| p.list.is_some()).collect::<Vec<_>>(), vec![false, true, true]);
    t.run("text.setList", json!({"ids": [a.to_string()], "start": 5, "end": 5, "indentBy": 1}));
    assert_eq!(text_of(&t, a).paragraphs[1].indent, 1);
    assert_eq!(t.doc.get(a).unwrap().size.h, h0, "lists don't change the line count");
    t.run("text.setList", json!({"ids": [a.to_string()], "list": "none"}));
    assert!(text_of(&t, a).paragraphs.is_empty());
    assert_eq!(t.err("text.setList", json!({"ids": [a.to_string()], "list": "dashes"})), "invalid_args");

    let b = t.run("text.create", json!({"parent": p, "x": 0, "y": 40, "characters": "Buy milk, not Milkshake"}))[0];
    t.run("text.setRangeStyle", json!({"id": b.to_string(), "match": "milk", "fontWeight": 700}));
    let sel = t.run("text.findReplace", json!({"find": "milk", "replace": "oat milk", "wholeWord": true}));
    assert!(sel.is_empty());
    assert_eq!(text_of(&t, a).characters, "oat milk\nEggs\nBread");
    let d = text_of(&t, b);
    assert_eq!(d.characters, "Buy oat milk, not Milkshake");
    assert_eq!((d.runs[0].start, d.runs[0].end), (4, 12), "the replacement takes the replaced text's style");
    assert_eq!(t.err("text.findReplace", json!({"find": "zebra", "replace": "x"})), "no_match");
    // Scoped to one layer, case-sensitive.
    t.run("text.findReplace", json!({"scope": [b.to_string()], "find": "Milk", "replace": "Soy", "matchCase": true}));
    assert_eq!(text_of(&t, b).characters, "Buy oat milk, not Soyshake");
    assert_eq!(text_of(&t, a).characters, "oat milk\nEggs\nBread");
    // One match at a time (the Find bar's Replace), counted across layers in document order.
    t.run("text.findReplace", json!({"find": "oat", "replace": "OAT", "nth": 1}));
    assert_eq!(text_of(&t, a).characters, "oat milk\nEggs\nBread");
    assert_eq!(text_of(&t, b).characters, "Buy OAT milk, not Soyshake");
    assert_eq!(t.err("text.findReplace", json!({"find": "oat", "replace": "x", "nth": 5})), "no_match");
    // nth 0 replaces only the first layer's match, never one in a later layer too.
    t.run("text.findReplace", json!({"find": "milk", "replace": "MILK", "nth": 0}));
    assert_eq!(text_of(&t, a).characters, "oat MILK\nEggs\nBread");
    assert_eq!(text_of(&t, b).characters, "Buy OAT milk, not Soyshake");
    // Found, and already as asked: nothing changes, and `nth` stops there instead of going on to the next layer.
    assert_eq!(t.err("text.findReplace", json!({"find": "Eggs", "replace": "Eggs"})), "no_op");
    let first = json!({"scope": [a.to_string(), b.to_string()], "find": "milk", "replace": "MILK", "nth": 0});
    assert_eq!(t.err("text.findReplace", first), "no_op");
    // Case folding that changes byte lengths per character (H1 R5: this panicked).
    let c = t.run("text.create", json!({"parent": p, "x": 0, "y": 80, "characters": "Ⱥẞ"}))[0];
    t.run("text.findReplace", json!({"scope": [c.to_string()], "find": "ß", "replace": "ss"}));
    assert_eq!(text_of(&t, c).characters, "Ⱥss");
}

#[test]
fn replace_fonts_in_bases_and_runs() {
    let mut t = T::new();
    let p = t.page().to_string();
    let a = t.run("markup.apply", json!({"parent": p, "markup": "<Text font=\"Missing Sans\">Hi <span font=\"Gone Serif\">there</span> <span font=\"Geist\" weight=700>you</span></Text>"}))[0];
    t.run(
        "text.replaceFonts",
        json!({"fonts": [{"from": "Missing Sans", "to": "Geist"}, {"from": "Gone Serif", "to": "Georgia"}]}),
    );
    let d = text_of(&t, a);
    assert_eq!(d.font_family, "Geist");
    // "Geist" runs now equal the base family, so normalization drops that override.
    let families: Vec<_> = d.runs.iter().map(|r| r.style.font_family.clone()).collect();
    assert_eq!(families, vec![Some("Georgia".to_string()), None]);
    assert_eq!(t.err("text.replaceFonts", json!({"fonts": [{"from": "Nope", "to": "Geist"}]})), "no_match");
    assert_eq!(t.err("text.replaceFonts", json!({"fonts": [{"from": "Geist", "to": "Geist"}]})), "no_op");
    assert_eq!(t.err("text.replaceFonts", json!({"fonts": [{"from": "Geist", "to": " "}]})), "invalid_args");
    // A scope limits it to the layers inside (the font index finds them; the scope filters).
    let frame =
        t.run("markup.apply", json!({"parent": p, "markup": "<Frame><Text font=\"Gone Serif\">In</Text></Frame>"}))[0];
    let inside = t.doc.children(frame)[0];
    let outside = t.run("markup.apply", json!({"parent": p, "markup": "<Text font=\"Gone Serif\">Out</Text>"}))[0];
    let swap = json!({"fonts": [{"from": "Gone Serif", "to": "Georgia"}], "scope": [frame.to_string()]});
    t.run("text.replaceFonts", swap);
    assert_eq!(text_of(&t, inside).font_family, "Georgia");
    assert_eq!(text_of(&t, outside).font_family, "Gone Serif");
    let scoped = json!({"fonts": [{"from": "Gone Serif", "to": "Georgia"}], "scope": [frame.to_string()]});
    assert_eq!(t.err("text.replaceFonts", scoped), "no_match");
    assert_eq!(
        t.err("text.replaceFonts", json!({"fonts": [{"from": "Geist", "to": "Inter"}], "scope": ["9:99"]})),
        "not_found"
    );
}

#[test]
fn rich_text_markup_round_trips() {
    let mut t = T::new();
    let p = t.page().to_string();
    let sel = t.run(
        "markup.apply",
        json!({"parent": p, "markup": "<Text size=18 paragraphSpacing=8 features=\"tnum\">Hello <b>bold</b> <span color=\"#1473E6\" italic>blue</span>\n<li>one</li>\n<li ordered indent=1>two &amp; more</li></Text>"}),
    );
    let d = text_of(&t, sel[0]);
    assert_eq!(d.characters, "Hello bold blue\none\ntwo & more");
    assert_eq!(d.runs.len(), 2);
    assert_eq!(d.paragraphs.len(), 3);
    assert_eq!(d.paragraph_spacing, 8.0);
    assert_eq!(d.features.as_ref().unwrap()["tnum"], 1);
    // Update by id with new content replaces the runs.
    let markup = format!("<Text id=\"{}\">Plain <u>now</u></Text>", sel[0]);
    t.run("markup.apply", json!({"markup": markup}));
    let d = text_of(&t, sel[0]);
    assert_eq!(d.characters, "Plain now");
    assert_eq!(d.runs[0].style.decoration, Some(vangogh_schema::TextDecoration::Underline));
    assert!(d.paragraphs.is_empty());
    assert_eq!(t.err("markup.apply", json!({"parent": p, "markup": "<Text>bad <b>tag</Text>"})), "invalid_args");
}

#[test]
fn masks() {
    let mut t = T::new();
    let p = t.page();
    let circle = t.run("shape.createEllipse", json!({"parent": p.to_string(), "x": 0, "y": 0, "w": 100, "h": 100}))[0];
    let photo = t.rect(p, 20.0, 20.0, 200.0, 200.0);
    let note = t.rect(p, 300.0, 0.0, 10.0, 10.0);
    // Several layers: grouped into a "Mask group" whose bottom layer is the mask.
    let g = t.run("node.useAsMask", json!({"ids": [photo.to_string(), circle.to_string()]}))[0];
    let gn = t.doc.get(g).unwrap();
    assert_eq!((gn.kind, gn.name.as_str()), (NodeKind::Group, "Mask group"));
    assert_eq!(t.doc.children(g), &[circle, photo]);
    assert_eq!(t.doc.get(circle).unwrap().mask, Some(vangogh_schema::MaskType::Alpha));
    assert_eq!(t.doc.get(photo).unwrap().mask, None);
    assert_eq!(t.bounds(photo), Rect::new(20.0, 20.0, 200.0, 200.0), "nothing moves");
    assert_eq!(t.bounds(g), Rect::new(0.0, 0.0, 100.0, 100.0), "the group is the mask's box (Figma)");
    // One layer toggles; setMask picks the type.
    t.run("node.useAsMask", json!({"ids": [note.to_string()]}));
    assert!(t.doc.get(note).unwrap().mask.is_some());
    t.run("node.useAsMask", json!({"ids": [note.to_string()]}));
    assert!(t.doc.get(note).unwrap().mask.is_none());
    t.run("node.setMask", json!({"ids": [circle.to_string()], "mask": "luminance"}));
    assert_eq!(t.doc.get(circle).unwrap().mask, Some(vangogh_schema::MaskType::Luminance));
    assert_eq!(t.err("node.setMask", json!({"ids": [circle.to_string()], "mask": "blur"})), "invalid_args");
    assert_eq!(t.err("node.setMask", json!({"ids": [p.to_string()], "mask": "alpha"})), "invalid_args");
    // Markup: `mask` attribute.
    let sel = t.run("markup.apply", json!({"parent": p.to_string(), "markup": "<Group><Ellipse w=10 h=10 mask=\"vector\"/><Rect w=20 h=20 fill=\"#FF0000\"/></Group>"}));
    let kids = t.doc.children(sel[0]).to_vec();
    assert_eq!(t.doc.get(kids[0]).unwrap().mask, Some(vangogh_schema::MaskType::Vector));
}

#[test]
fn per_side_stroke_weights() {
    let mut t = T::new();
    let p = t.page();
    let r = t.rect(p, 0.0, 0.0, 100.0, 50.0);
    let id = r.to_string();
    t.run("node.setStrokeStyle", json!({"ids": [id], "weights": [0, 0, 2, 0]}));
    let n = t.doc.get(r).unwrap();
    assert_eq!(n.stroke_weight, 2.0, "strokeWeight is the largest side");
    assert_eq!(
        n.stroke_style.as_ref().unwrap().weights,
        Some(vangogh_schema::StrokeWeights { top: 0.0, right: 0.0, bottom: 2.0, left: 0.0 })
    );
    // Equal sides collapse to one weight (and the default style is stored as absent).
    t.run("node.setStrokeStyle", json!({"ids": [id], "weights": [3, 3, 3, 3]}));
    let n = t.doc.get(r).unwrap();
    assert_eq!((n.stroke_weight, n.stroke_style.clone()), (3.0, None));
    assert_eq!(t.err("node.setStrokeStyle", json!({"ids": [id], "weights": [1, 2]})), "invalid_args");
    let e = t.run("shape.createEllipse", json!({"parent": p.to_string(), "w": 10, "h": 10}))[0];
    assert_eq!(t.err("node.setStrokeStyle", json!({"ids": [e.to_string()], "weights": [1, 0, 0, 0]})), "invalid_args");
    // Markup.
    let sel = t.run(
        "markup.apply",
        json!({"parent": p.to_string(), "markup": "<Rect w=40 h=40 stroke=\"#000000\" strokeWeights=\"0 0 1 0\"/>"}),
    );
    let n = t.doc.get(sel[0]).unwrap();
    assert_eq!((n.stroke_weight, n.stroke_style.as_ref().unwrap().weights.unwrap().bottom), (1.0, 1.0));
}

#[test]
fn scale_scales_geometry_and_properties() {
    let mut t = T::new();
    let p = t.page().to_string();
    let sel = t.run(
        "markup.apply",
        json!({"parent": p, "markup": "<Frame x=100 y=100 w=200 h=100 radius=8><Rect x=10 y=20 w=50 h=30 stroke=\"#000000\" strokeWeight=2 radius=4 dash=\"4 2\" shadow=\"0 4 8 0 #00000040\"/><Text x=10 y=60 size=16 lineHeight=20 letterSpacing=1>Hi <span size=24>there</span></Text></Frame>"}),
    );
    let f = sel[0];
    let kids = t.doc.children(f).to_vec();
    t.run("node.scale", json!({"ids": [f.to_string()], "factor": 2, "origin": {"x": 100, "y": 100}}));
    let fr = t.doc.get(f).unwrap();
    assert_eq!(
        (fr.transform.e, fr.transform.f, fr.size.w, fr.size.h, fr.corner_radius),
        (100.0, 100.0, 400.0, 200.0, 16.0)
    );
    let r = t.doc.get(kids[0]).unwrap();
    assert_eq!((r.transform.e, r.transform.f, r.size.w, r.size.h), (20.0, 40.0, 100.0, 60.0));
    assert_eq!(
        (r.stroke_weight, r.corner_radius, r.stroke_style.as_ref().unwrap().dashes.clone()),
        (4.0, 8.0, vec![8.0, 4.0])
    );
    assert!(
        matches!(r.effects.as_ref().unwrap()[0], vangogh_schema::Effect::DropShadow { y, blur, .. } if y == 8.0 && blur == 16.0)
    );
    let tx = t.doc.get(kids[1]).unwrap().text.clone().unwrap();
    assert_eq!(
        (tx.font_size, tx.line_height, tx.letter_spacing),
        (32.0, Some(vangogh_schema::TextLength::Px(40.0)), vangogh_schema::TextLength::Px(2.0))
    );
    assert_eq!(tx.runs[0].style.font_size, Some(48.0));
    // About another origin: the layer moves away from it.
    t.run("node.scale", json!({"ids": [f.to_string()], "factor": 0.5, "origin": {"x": 500, "y": 300}}));
    let fr = t.doc.get(f).unwrap();
    assert_eq!((fr.transform.e, fr.transform.f, fr.size.w), (300.0, 200.0, 200.0));
    // Default origin: the selection's top-left.
    t.run("node.scale", json!({"ids": [f.to_string()], "factor": 3}));
    let fr = t.doc.get(f).unwrap();
    assert_eq!((fr.transform.e, fr.transform.f, fr.size.w), (300.0, 200.0, 600.0));
    assert_eq!(t.err("node.scale", json!({"ids": [f.to_string()], "factor": 0})), "invalid_args");
}

#[test]
fn outline_stroke_turns_strokes_into_shapes() {
    let mut t = T::new();
    let p = t.page().to_string();
    let sel = t.run("markup.apply", json!({"parent": p, "markup": "<Rect name=\"Ring\" x=0 y=0 w=100 h=50 fill=\"none\" stroke=\"#FF0000\" strokeWeight=4/><Rect name=\"Card\" x=200 y=0 w=100 h=50 fill=\"#FFFFFF\" stroke=\"#000000\" strokeWeight=2 strokeAlign=\"outside\"/><Line x1=0 y1=100 x2=100 y2=100 stroke=\"#000000\" strokeWeight=2 arrow=\"end\"/>"}));
    let (ring, card, line) = (sel[0], sel[1], sel[2]);
    // No fill: the layer itself becomes the outlined stroke (same id), filled with the stroke paint.
    t.run("node.outlineStroke", json!({"ids": [ring.to_string()]}));
    let v = t.doc.get(ring).unwrap();
    assert_eq!(
        (v.kind, v.strokes.len(), v.fills[0].representative_color().to_hex()),
        (NodeKind::Vector, 0, "#FF0000".to_string())
    );
    assert!(
        (v.size.w - 100.0).abs() < 0.01 && (v.size.h - 50.0).abs() < 0.01,
        "inside strokes stay inside: {:?}",
        v.size
    );
    let png = vangogh_render::render(&t.doc, &[ring], 1.0, vangogh_render::ImageFormat::Png).unwrap();
    let img = vangogh_render::skia_safe::Image::from_encoded(vangogh_render::skia_safe::Data::new_copy(&png)).unwrap();
    let info =
        vangogh_render::skia_safe::ImageInfo::new_n32((100, 50), vangogh_render::skia_safe::AlphaType::Unpremul, None);
    let mut px = vec![0u8; 100 * 50 * 4];
    assert!(img.read_pixels(&info, &mut px, 400, (0, 0), vangogh_render::skia_safe::image::CachingHint::Allow));
    assert_eq!(px[(25 * 100 + 50) * 4 + 3], 0, "the middle stays empty");
    assert_eq!(px[(100 + 50) * 4 + 3], 255, "the stroke band is filled");
    // Fill and stroke: a group of the shape (no stroke) and the stroke vector (outside: 2 px bigger each side).
    let g = t.run("node.outlineStroke", json!({"ids": [card.to_string()]}))[0];
    let kids = t.doc.children(g).to_vec();
    assert_eq!(kids.len(), 2);
    assert_eq!(kids[0], card);
    assert!(t.doc.get(card).unwrap().strokes.is_empty());
    let sv = t.doc.get(kids[1]).unwrap();
    assert_eq!(sv.name, "Card stroke");
    assert!((sv.size.w - 104.0).abs() < 0.01, "{:?}", sv.size);
    assert_eq!(t.bounds(card), Rect::new(200.0, 0.0, 100.0, 50.0), "nothing moves");
    // A line with an arrowhead: one shape including the head.
    t.run("node.outlineStroke", json!({"ids": [line.to_string()]}));
    let lv = t.doc.get(line).unwrap();
    assert_eq!(lv.kind, NodeKind::Vector);
    assert!(lv.size.h > 6.0, "the arrowhead is part of it: {:?}", lv.size);
    assert_eq!(t.err("node.outlineStroke", json!({"ids": [line.to_string()]})), "no_match");
}

#[test]
fn creating_at_a_position_and_text_boxes() {
    let mut t = T::new();
    let p = t.page().to_string();
    let f = t.run("frame.create", json!({"parent": p, "w": 300, "h": 300}))[0];
    let fs = f.to_string();
    let a = t.run("shape.createRectangle", json!({"parent": fs}))[0];
    let b = t.run("shape.createRectangle", json!({"parent": fs}))[0];
    // Between a and b, at the bottom, and past the end (= on top).
    let r = t.run("shape.createRectangle", json!({"parent": fs, "position": 1}))[0];
    let e = t.run("shape.createEllipse", json!({"parent": fs, "position": 0}))[0];
    let s = t.run("shape.createStar", json!({"parent": fs, "position": 2}))[0];
    let g = t.run("frame.create", json!({"parent": fs, "w": 10, "h": 10, "position": 99}))[0];
    let x = t.run("text.create", json!({"parent": fs, "characters": "x", "position": 1}))[0];
    assert_eq!(t.doc.children(f), &[e, x, a, s, r, b, g]);

    // An empty text layer can exist (the Text tool creates it on the click) and is named "Text".
    let empty = t.run("text.create", json!({"parent": p, "characters": ""}))[0];
    let n = t.doc.get(empty).unwrap();
    assert_eq!((n.name.as_str(), n.text.as_ref().unwrap().resize), ("Text", vangogh_schema::TextResize::AutoWidth));
    assert!(n.size.h > 0.0, "an empty line still has its height");

    // A width alone: auto height, wrapping inside it.
    let long = "A sentence long enough to wrap inside a narrow box";
    let wrapped = t.run("text.create", json!({"parent": p, "characters": long, "w": 120}))[0];
    let one_line = t.run("text.create", json!({"parent": p, "characters": "A"}))[0];
    let n = t.doc.get(wrapped).unwrap();
    assert_eq!((n.text.as_ref().unwrap().resize, n.size.w), (vangogh_schema::TextResize::AutoHeight, 120.0));
    assert!(n.size.h > 2.0 * t.doc.get(one_line).unwrap().size.h, "wrapped onto several lines");
    // Width and height: a fixed box (Text tool drag).
    let fixed = t.run("text.create", json!({"parent": p, "characters": long, "w": 200, "h": 40}))[0];
    let n = t.doc.get(fixed).unwrap();
    assert_eq!((n.text.as_ref().unwrap().resize, n.size.w, n.size.h), (vangogh_schema::TextResize::Fixed, 200.0, 40.0));

    for bad in [
        json!({"characters": "x", "resize": "autoWidth", "w": 10}),
        json!({"characters": "x", "resize": "fixed", "w": 10}),
        json!({"characters": "x", "resize": "autoHeight"}),
        json!({"characters": "x", "w": 0}),
        json!({"characters": "x", "w": 10, "h": -1}),
    ] {
        assert_eq!(t.err("text.create", bad.clone()), "invalid_args", "{bad}");
    }
}

#[test]
fn plain_top_level_frames_and_wrapping() {
    let mut t = T::new();
    let p = t.page().to_string();
    // A frame on a page is plain unless asked to be a screen, as markup's <Frame> and <Screen>.
    let plain = t.run("frame.create", json!({"parent": p, "w": 100, "h": 100}))[0];
    assert!(t.doc.get(plain).unwrap().screen.is_none());
    assert!(t.doc.get(plain).unwrap().fills.is_empty(), "a plain frame's look is its author's");
    let screen = t.run("frame.create", json!({"parent": p, "screen": true}))[0];
    assert!(t.doc.get(screen).unwrap().screen.is_some());
    assert_eq!(t.doc.get(screen).unwrap().fills, vec![Paint::solid(Color::WHITE)], "a screen starts opaque");
    assert_eq!(t.err("frame.create", json!({"parent": p, "screen": false, "device": "phone"})), "invalid_args");
    assert_eq!(t.err("frame.create", json!({"parent": screen.to_string(), "screen": true})), "invalid_args");

    // Drawing a frame around layers nests them where they are, in their order.
    let a = t.run("shape.createRectangle", json!({"parent": p, "x": 210, "y": 220, "w": 10, "h": 10}))[0];
    let b = t.run("shape.createEllipse", json!({"parent": p, "x": 250, "y": 230, "w": 10, "h": 10}))[0];
    let outside = t.run("shape.createRectangle", json!({"parent": p, "x": 900, "y": 900}))[0];
    let f = t.run(
        "frame.create",
        json!({"parent": p, "x": 200, "y": 200, "w": 100, "h": 100, "screen": false, "wrap": [b.to_string(), a.to_string()]}),
    )[0];
    assert_eq!(t.doc.children(f), &[a, b]);
    assert_eq!((t.bounds(a).x, t.bounds(a).y, t.bounds(b).x), (210.0, 220.0, 250.0), "same places on the canvas");
    assert_eq!(t.doc.get(a).unwrap().transform.e, 10.0, "local to the frame");
    assert_eq!(t.doc.get(outside).unwrap().parent, Some(t.page()));
    assert_eq!(
        t.err("frame.create", json!({"parent": f.to_string(), "wrap": [outside.to_string()]})),
        "invalid_args",
        "only layers of the same parent"
    );
    // (`run` checks that one undo removes the frame and puts the layers back.)
}

/// UF2.36 (the user's Figma check): plain layer numbering is per page and goes on from the highest.
#[test]
fn default_names_number_page_wide_from_the_highest() {
    let mut t = T::new();
    let name = |t: &T, id: NodeId| t.doc.get(id).unwrap().name.clone();
    let f1 = t.run("frame.create", json!({"x": 0, "y": 0, "w": 300, "h": 300}))[0];
    let f2 = t.run("frame.create", json!({"x": 400, "y": 0, "w": 300, "h": 300}))[0];
    assert_eq!((name(&t, f1), name(&t, f2)), ("Frame 1".into(), "Frame 2".into()));
    // Inside Frame 1: the page's numbering goes on, not Frame 1's own children.
    let inner = t.run("frame.create", json!({"parent": f1.to_string(), "w": 50, "h": 50}))[0];
    assert_eq!(name(&t, inner), "Frame 3");
    // A rename to "Frame 50" moves the count past it, wherever the layer is.
    t.run("node.rename", json!({"id": inner.to_string(), "name": "Frame 50"}));
    let next = t.run("frame.create", json!({"x": 800, "y": 0, "w": 100, "h": 100}))[0];
    assert_eq!(name(&t, next), "Frame 51");
    // Each base counts on its own; names that only look alike don't count.
    let r = t.rect(f1, 0.0, 0.0, 10.0, 10.0);
    assert_eq!(name(&t, r), "Rectangle 1");
    t.run("node.rename", json!({"id": r.to_string(), "name": "Rectangle 9 copy"}));
    {
        let id = t.rect(f2, 0.0, 0.0, 10.0, 10.0);
        assert_eq!(name(&t, id), "Rectangle 1");
    }
    t.run("node.rename", json!({"id": r.to_string(), "name": "Rectangle 0x7"}));
    {
        let id = t.rect(t.page(), 0.0, 0.0, 10.0, 10.0);
        assert_eq!(name(&t, id), "Rectangle 2");
    }
    // After deleting the highest, its number comes back (max + 1).
    t.run("node.delete", json!({"ids": [next.to_string()]}));
    {
        let id = t.run("frame.create", json!({"x": 800, "y": 0, "w": 100, "h": 100}))[0];
        assert_eq!(name(&t, id), "Frame 51");
    }
    // A new page starts at 1.
    let p2 = t.run("page.create", json!({}))[0];
    assert_eq!(name(&t, p2), "Page 2");
    {
        let id = t.run("frame.create", json!({"parent": p2.to_string(), "w": 100, "h": 100}))[0];
        assert_eq!(name(&t, id), "Frame 1");
    }
    // Preset frames keep "<preset> - N" (UF2.27).
    let ph = t.run("frame.create", json!({"parent": p2.to_string(), "device": "phone", "presetName": "iPhone 16"}))[0];
    assert_eq!(name(&t, ph), "iPhone 16 - 1");
}

/// vanGogh Lens adds each captured screen with one command (S4.10): new ids, kept layers and screen
/// meta, placed on the page, a device variant linked to its desktop screen, labelled by route.
#[test]
fn captured_screens_are_added_with_new_ids_as_device_variants() {
    use vangogh_schema::{FractionalIndex, Node, ScreenMeta};
    let mut t = T::new();
    let p = t.page();
    let captured = |device: Device, w: f64| {
        let page = NodeId::new(0, 1); // the capture's own page: not in this file
        let mut root = Node::new(NodeId::new(7, 1), NodeKind::Frame, Some(page), FractionalIndex::first(), "Home");
        root.size = Size::new(w, 900.0);
        root.screen = Some(ScreenMeta { device, preset_id: None, variant_of: None, route: None });
        let mut a = Node::new(NodeId::new(7, 3), NodeKind::Rectangle, Some(root.id), FractionalIndex::first(), "b");
        a.size = Size::new(10.0, 10.0);
        let mut b = Node::new(NodeId::new(7, 2), NodeKind::Frame, Some(root.id), FractionalIndex::after(&a.index), "a");
        b.size = Size::new(20.0, 20.0);
        // Children may come before their parents.
        serde_json::to_value(vec![a, b, root]).unwrap()
    };
    let (applied, select) = t
        .reg
        .exec(
            &mut t.doc,
            &mut t.ids,
            Actor::System,
            "screen.addCaptured",
            json!({ "page": p.to_string(), "nodes": captured(Device::Desktop, 1440.0), "x": 0, "y": 0, "route": "/" }),
        )
        .unwrap();
    assert_eq!(applied.tx.label, "Lens: / · Desktop");
    let desktop = select.unwrap()[0];
    assert!(t.doc.is_screen(desktop) && desktop.session == 1);
    let kids: Vec<String> = t.doc.children(desktop).iter().map(|c| t.doc.get(*c).unwrap().name.clone()).collect();
    assert_eq!(kids, ["b", "a"], "siblings keep their order");
    let phone = t.run_system(
        "screen.addCaptured",
        json!({ "page": p.to_string(), "nodes": captured(Device::Phone, 390.0), "x": 1600, "y": 0,
                "route": "/", "variantOf": desktop.to_string() }),
    )[0];
    let n = t.doc.get(phone).unwrap();
    assert_eq!(n.screen.as_ref().map(|s| (s.device, s.variant_of)), Some((Device::Phone, Some(desktop))));
    assert_eq!((n.transform.e, n.transform.f), (1600.0, 0.0));
    // Captured at a preset's exact width, it shows as that device (iPhone 14 is 390 wide), not Custom.
    assert_eq!(n.screen.as_ref().and_then(|s| s.preset_id.as_deref()), Some("iphone-14"));
    assert_eq!(vangogh_schema::display_device(n.screen.as_ref(), n.size.w), Device::Phone);
    let tablet = t.run_system(
        "screen.addCaptured",
        json!({ "page": p.to_string(), "nodes": captured(Device::Tablet, 768.0), "x": 1500, "y": 0,
                "route": "/", "variantOf": desktop.to_string() }),
    )[0];
    let n = t.doc.get(tablet).unwrap();
    assert_eq!(vangogh_schema::display_device(n.screen.as_ref(), n.size.w), Device::Tablet);
    // A width no preset has stays without one (and shows as Custom, as any odd-sized screen does).
    let odd = t.run_system(
        "screen.addCaptured",
        json!({ "page": p.to_string(), "nodes": captured(Device::Tablet, 700.0), "x": 0, "y": 2000, "route": "/odd" }),
    )[0];
    assert_eq!(t.doc.get(odd).unwrap().screen.as_ref().and_then(|s| s.preset_id.clone()), None);
    // Each remembers the route it came from (Interact opens the live app there); a device copy
    // and a device change keep it.
    let route = |t: &T, id: NodeId| t.doc.get(id).unwrap().screen.as_ref().and_then(|s| s.route.clone());
    assert_eq!(route(&t, desktop).as_deref(), Some("/"));
    assert_eq!(route(&t, odd).as_deref(), Some("/odd"));
    let copy = t.run("screen.duplicateAsDevice", json!({ "id": odd.to_string(), "device": "phone" }))[0];
    assert_eq!(route(&t, copy).as_deref(), Some("/odd"));
    t.run("screen.setDevice", json!({ "id": odd.to_string(), "device": "desktop" }));
    assert_eq!(route(&t, odd).as_deref(), Some("/odd"));
    // Only vanGogh itself runs it: a person (or an agent, a plugin) is refused, and nothing changes.
    let before = t.doc.document().clone();
    for actor in [Actor::User { id: "u".into() }, Actor::Agent { run_id: "r".into() }, Actor::Plugin { id: "p".into() }]
    {
        let args =
            json!({ "page": p.to_string(), "nodes": captured(Device::Desktop, 1440.0), "x": 0, "y": 0, "route": "/" });
        let e = t.reg.exec(&mut t.doc, &mut t.ids, actor, "screen.addCaptured", args).unwrap_err();
        assert_eq!(e.code, "not_allowed");
        assert!(
            t.reg.dry_run(&t.doc, &mut t.ids, Actor::User { id: "u".into() }, "screen.addCaptured", json!({})).is_err()
        );
    }
    assert_eq!(t.doc.document(), &before);
    // Refusals: two top layers, a variant of a layer that isn't a screen, not a page.
    let mut two = captured(Device::Desktop, 100.0);
    two.as_array_mut().unwrap()[0]["parent"] = Value::Null;
    assert_eq!(
        t.err("screen.addCaptured", json!({ "page": p.to_string(), "nodes": two, "x": 0, "y": 0, "route": "/" })),
        "invalid_args"
    );
    let inner = t.doc.children(desktop)[0];
    let args = json!({ "page": p.to_string(), "nodes": captured(Device::Tablet, 768.0), "x": 0, "y": 0, "route": "/", "variantOf": inner.to_string() });
    assert_eq!(t.err("screen.addCaptured", args), "invalid_args");
    let args =
        json!({ "page": desktop.to_string(), "nodes": captured(Device::Tablet, 768.0), "x": 0, "y": 0, "route": "/" });
    assert_eq!(t.err("screen.addCaptured", args), "invalid_args");
}

/// Part of a text can have its own colour, which isn't the layer's.
#[test]
fn replace_color_reaches_part_of_a_text() {
    let mut t = T::new();
    let text = t.run("markup.apply", json!({"markup": r##"<Text fill="#111111">Pay now, later</Text>"##}))[0];
    let fill = json!([Paint::solid(Color::from_hex("#444BD7").unwrap())]);
    t.run("text.setRangeStyle", json!({"id": text, "start": 0, "end": 3, "fills": fill}));
    t.run("node.replaceColor", json!({"ids": [text], "from": "#444BD7", "to": "#2F7D5B"}));
    let n = t.doc.get(text).unwrap();
    let run = &n.text.as_ref().unwrap().runs[0];
    assert_eq!((run.start, run.end), (0, 3));
    assert_eq!(run.style.fills.as_ref().unwrap()[0].representative_color().to_hex(), "#2F7D5B");
    assert_eq!(n.fills[0].representative_color().to_hex(), "#111111");
}

/// Layers can move out of and into layers that move in the same call. Only a loop is refused.
#[test]
fn organize_moves_a_layer_and_fills_it() {
    let mut t = T::new();
    let list = t.run("markup.apply", json!({"markup": r##"<Frame name="List" x=10 y=20 w=300 h=300><Rect name="Row" x=5 y=7 w=50 h=10/><Frame name="Group" x=30 y=90 w=100 h=100><Frame name="Inner" x=4 y=4 w=40 h=40/></Frame></Frame>"##}))[0];
    let [row, group] = t.doc.children(list)[..] else { panic!() };
    let inner = t.doc.children(group)[0];
    let place = |t: &T, id| t.doc.world_transform(id);
    let before = [row, group, inner].map(|id| place(&t, id));
    // The benchmark's refused call: fill a group and put it first.
    t.run("node.organize", json!({"groups": [{"from": list, "ids": [row], "parent": group}, {"from": list, "ids": [group], "parent": list, "position": 0}]}));
    assert_eq!((t.doc.children(list), t.doc.children(group)), (&[group][..], &[inner, row][..]));
    // Turn a parent and its child around, whichever is named first.
    t.run("node.organize", json!({"groups": [{"from": list, "ids": [group], "parent": inner}, {"from": group, "ids": [inner], "parent": list}]}));
    assert_eq!((t.doc.children(list), t.doc.children(inner)), (&[inner][..], &[group][..]));
    assert_eq!([row, group, inner].map(|id| place(&t, id)), before, "nothing moves on the canvas");
    let loops = json!({"groups": [{"from": list, "ids": [inner], "parent": row}]});
    assert_eq!(t.err("node.organize", loops), "cycle");
}
