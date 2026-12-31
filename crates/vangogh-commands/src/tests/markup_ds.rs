//! The design system in markup (P5 5.11): `<Instance component=… Prop=…>`, `{variable}`
//! bindings and style links — created, patched, echoed unchanged, with errors that say what the
//! file has. `T::run` checks every step undoes and redoes exactly.

use super::T;
use serde_json::json;
use vangogh_schema::{NodeId, NodeKind, Paint};

fn s(id: NodeId) -> String {
    id.to_string()
}

/// A small design system: a Button set (variant = primary | secondary, a Label text property),
/// a Theme collection (Light, Dark) with `color/action/primary` and `space/4`, a text style Body.
pub(super) struct Ds {
    pub(super) t: T,
    pub(super) set: NodeId,
    pub(super) primary: NodeId,
    pub(super) secondary: NodeId,
    pub(super) label: NodeId,
    pub(super) action: NodeId,
    pub(super) space: NodeId,
    pub(super) body: NodeId,
    pub(super) modes: Vec<String>,
    pub(super) theme: NodeId,
}

pub(super) fn ds() -> Ds {
    let mut t = T::new();
    let main = |t: &mut T, name: &str, x: f64, fill: &str| {
        let f = t.markup(&format!(
            r#"<Frame name="{name}" x={x} y=0 layout="horizontal" padding="8 16" fill="{fill}"><Text name="Label">Button</Text></Frame>"#
        ))[0];
        let label = t.doc.children(f)[0];
        (t.run("component.create", json!({"ids": [s(f)]}))[0], label)
    };
    let (primary, label) = main(&mut t, "variant=primary", 0.0, "#1473E6");
    let (secondary, label2) = main(&mut t, "variant=secondary", 200.0, "#EEEEEE");
    let set = t.run("componentSet.combineAsVariants", json!({"ids": [s(primary), s(secondary)]}))[0];
    t.run("node.rename", json!({"id": s(set), "name": "Button"}));
    t.run("component.addProperty", json!({"id": s(set), "name": "Label", "type": "text", "defaultValue": "Button"}));
    for l in [label, label2] {
        t.run("component.bindProperty", json!({"layer": s(l), "field": "characters", "key": "Label"}));
    }
    let theme = t.run("variable.createCollection", json!({"name": "Theme", "modes": ["Light", "Dark"]}))[0];
    let modes: Vec<String> = t
        .doc
        .get(theme)
        .unwrap()
        .variable_collection
        .as_ref()
        .unwrap()
        .modes
        .iter()
        .map(|m| m.mode_id.to_string())
        .collect();
    let action = t.run(
        "variable.create",
        json!({"collection": s(theme), "name": "color/action/primary", "type": "color",
               "values": {&modes[0]: "#1473E6", &modes[1]: "#5298ED"}}),
    )[0];
    let space = t.run(
        "variable.create",
        json!({"collection": s(theme), "name": "space/4", "type": "float", "values": {&modes[0]: 16, &modes[1]: 16}}),
    )[0];
    let sample = t.markup(r#"<Text size=15 weight=500 x=0 y=300>Body</Text>"#)[0];
    let body = t.run("style.create", json!({"type": "text", "name": "Body", "from": s(sample)}))[0];
    Ds { t, set, primary, secondary, label, action, space, body, modes, theme }
}

impl Ds {
    pub(super) fn main_of(&self, i: NodeId) -> Option<NodeId> {
        self.t.doc.main_component(i)
    }

    /// The text of instance `i`'s label.
    pub(super) fn label_of(&self, i: NodeId) -> String {
        let d = &self.t.doc;
        let l = d
            .subtree(i)
            .into_iter()
            .find(|c| d.get(*c).unwrap().kind == NodeKind::Text)
            .unwrap_or_else(|| panic!("{i} has no text"));
        d.get(l).unwrap().text.as_ref().unwrap().characters.clone()
    }

    pub(super) fn fill_hex(&self, id: NodeId) -> String {
        match &self.t.doc.get(id).unwrap().fills[0] {
            Paint::Solid { color, .. } => color.to_hex(),
            p => panic!("{p:?}"),
        }
    }
}

#[test]
fn instances_are_created_by_component_variant_and_properties() {
    let mut d = ds();
    let i = d.t.markup(r#"<Instance component="Button" variant="secondary" Label="Save" x=10 y=400/>"#)[0];
    assert_eq!(d.main_of(i), Some(d.secondary));
    assert_eq!(d.label_of(i), "Save");
    assert_eq!(d.t.rel(i).0, 10.0);
    let data = d.t.doc.get(i).unwrap().instance.clone().unwrap();
    assert!(data.overrides.is_empty(), "values, not overrides: {:?}", data.overrides);
    // A set's name gives its default variant; one variant by label; an id works too.
    let j = d.t.markup(r#"<Instance component="Button"/>"#)[0];
    assert_eq!(d.main_of(j), Some(d.primary));
    let k = d.t.markup(r#"<Instance component="Button[variant=secondary]"/>"#)[0];
    assert_eq!(d.main_of(k), Some(d.secondary));
    let l = d.t.markup(&format!(r#"<Instance component="{}"/>"#, d.secondary))[0];
    assert_eq!(d.main_of(l), Some(d.secondary));
    // Inside new layers, in auto layout, with its own look (an override the main doesn't change).
    let f = d.t.markup(
        r##"<Frame layout="vertical" gap=8 y=600><Instance component="Button" Label="Pay" fill="#FF0000" w="fill"/></Frame>"##,
    )[0];
    let pay = d.t.doc.children(f)[0];
    assert_eq!((d.label_of(pay), d.fill_hex(pay)), ("Pay".to_string(), "#FF0000".to_string()));
    let units = &d.t.doc.get(pay).unwrap().instance.as_ref().unwrap().overrides[""];
    assert!(units.contains(&"fills".to_string()) && units.contains(&"layout.sizingH".to_string()), "{units:?}");
    d.t.run("node.setFill", json!({"ids": [s(d.primary)], "color": "#00AA00"}));
    assert_eq!(d.fill_hex(pay), "#FF0000");
    assert_eq!(d.fill_hex(j), "#00AA00");
    d.t.assert_laid_out();
}

#[test]
fn nested_instance_properties_and_layout_share_the_outer_override_path() {
    let mut d = ds();
    let frame = d.t.markup(r#"<Frame name="Card" layout="vertical" w=240><Instance component="Button"/></Frame>"#)[0];
    let button = d.t.doc.children(frame)[0];
    let card = d.t.run("component.create", json!({"ids":[frame]}))[0];
    let copy = d.t.run("instance.create", json!({"component":card}))[0];
    let nested = d.t.copy_of(copy, &[button]);
    let prior = d.t.overrides(nested);
    let patch = format!(r#"<Instance id="{nested}" Label="Continue" w="fill" wrap=true/>"#);
    d.t.markup(&patch);
    assert_eq!(d.label_of(nested), "Continue");
    assert_eq!(d.t.rel(nested).2, 240.);
    assert_eq!(d.t.overrides(nested), prior);
    assert_eq!(d.t.overrides(copy)[&s(button)], ["autoLayout.wrap", "instance.componentProperties", "layout"]);
    assert!(d.t.markup_err(&patch).contains("nothing to change"));
    let forbidden = format!(r#"<Instance id="{nested}" Label="Stop" constraints="right top"/>"#);
    assert_eq!(d.t.err("markup.apply", json!({"markup": forbidden})), "forbidden");
    d.t.run("node.resize", json!({"ids":[card], "w":300}));
    assert_eq!(d.t.rel(nested).2, 300.);
    assert_eq!(d.label_of(nested), "Continue");
    assert_eq!(d.label_of(button), "Button");
    d.t.run("instance.resetOverrides", json!({"ids":[copy]}));
    assert_eq!(d.label_of(nested), "Button");
    assert_eq!(d.t.rel(nested), d.t.rel(button));
    assert!(d.t.overrides(copy).is_empty());
    d.t.assert_laid_out();
}

#[test]
fn instances_are_patched_and_an_echo_changes_nothing() {
    let mut d = ds();
    let i = d.t.markup(r#"<Instance component="Button" Label="Save" x=0 y=400/>"#)[0];
    let (w, h) = (d.t.rel(i).2, d.t.rel(i).3);
    // What the outline writes for it, echoed: nothing to do.
    let echo = format!(
        r#"<Instance id="{i}" name="Button" component="Button" variant="primary" Label="Save" x=0 y=400 w={w} h={h}/>"#
    );
    assert!(d.t.markup_err(&echo).contains("nothing to change"));
    // A variant switch keeps the label; a new label; a property name works as well as its attribute.
    d.t.markup(&format!(r#"<Instance id="{i}" variant="secondary"/>"#));
    assert_eq!((d.main_of(i), d.label_of(i)), (Some(d.secondary), "Save".to_string()));
    d.t.markup(&format!(r#"<Instance id="{i}" component="Button[variant=primary]" Label="Send"/>"#));
    assert_eq!((d.main_of(i), d.label_of(i)), (Some(d.primary), "Send".to_string()));
    // Its own attributes with property values: overrides as well.
    d.t.markup(&format!(r##"<Instance id="{i}" Label="Go" fill="#123456"/>"##));
    assert_eq!(d.label_of(i), "Go");
    assert_eq!(d.t.doc.get(i).unwrap().instance.as_ref().unwrap().overrides[""], vec!["fills".to_string()]);
    // A layer it overrides, written inside it (as the outline does, however deep): an override.
    let copy = d.t.doc.subtree(i).into_iter().find(|c| d.t.doc.get(*c).unwrap().kind == NodeKind::Text).unwrap();
    d.t.markup(&format!(r##"<Instance id="{i}"><Text id="{copy}" fill="#FF00FF">Go</Text></Instance>"##));
    let data = d.t.doc.get(i).unwrap().instance.clone().unwrap();
    assert_eq!(data.overrides.len(), 2, "{:?}", data.overrides);
    // New layers can't go into an instance.
    assert!(
        d.t.markup_err(&format!(r#"<Instance id="{i}"><Rect w=4 h=4/></Instance>"#))
            .contains("can't go inside instance")
    );
    let _ = (d.set, d.label);
}

#[test]
fn variables_bind_by_name_and_follow_modes() {
    let mut d = ds();
    let f = d.t.markup(r#"<Frame x=0 y=800 w=200 h=100 layout="horizontal" padding="{space/4} 8"><Rect w=40 h=40 fill="{color/action/primary}" radius="{space/4}"/></Frame>"#)[0];
    let r = d.t.doc.children(f)[0];
    let b = d.t.doc.get(r).unwrap().bound_variables.clone().unwrap();
    assert_eq!((b["fills.0.color"], b["cornerRadius"]), (d.action, d.space));
    let fb = d.t.doc.get(f).unwrap().bound_variables.clone().unwrap();
    assert_eq!(fb.keys().collect::<Vec<_>>(), ["autoLayout.padding.bottom", "autoLayout.padding.top"]);
    assert_eq!(d.fill_hex(r), "#1473E6");
    d.t.run("node.setMode", json!({"ids": [s(f)], "collection": s(d.theme), "mode": &d.modes[1]}));
    assert_eq!(d.fill_hex(r), "#5298ED", "a bound fill follows the frame's mode");
    // Echoing the bindings changes nothing; a raw value unbinds (Figma); binding again binds.
    assert!(
        d.t.markup_err(&format!(r#"<Rect id="{r}" fill="{{color/action/primary}}" radius="{{space/4}}"/>"#))
            .contains("nothing to change")
    );
    d.t.markup(&format!(r##"<Rect id="{r}" fill="#000000"/>"##));
    assert!(!d.t.doc.get(r).unwrap().bound_variables.clone().unwrap_or_default().contains_key("fills.0.color"));
    d.t.markup(&format!(r#"<Rect id="{r}" fill="{{Theme/color/action/primary}}"/>"#));
    assert_eq!(d.t.doc.get(r).unwrap().bound_variables.clone().unwrap()["fills.0.color"], d.action);
    // Type and scope are checked like variable.bind; unknown names say so.
    assert!(d.t.markup_err(r#"<Rect w=4 h=4 fill="{space/4}"/>"#).contains("colour variable"));
    assert!(d.t.markup_err(r#"<Rect w=4 h=4 fill="{color/nope}"/>"#).contains("no variable is named"));
}

#[test]
fn styles_link_by_name() {
    let mut d = ds();
    let t = d.t.markup(r#"<Text style="Body" y=900>Hello</Text>"#)[0];
    let n = d.t.doc.get(t).unwrap();
    assert_eq!(n.styles.as_ref().unwrap().text, Some(d.body));
    assert_eq!((n.text.as_ref().unwrap().font_size, n.text.as_ref().unwrap().font_weight), (15.0, 500));
    assert!(d.t.markup_err(&format!(r#"<Text id="{t}" style="Body">Hello</Text>"#)).contains("nothing to change"));
    assert!(d.t.markup_err(r#"<Rect w=4 h=4 fillStyle="Body"/>"#).contains("no fill style is named"));
    assert!(d.t.markup_err(r#"<Rect w=4 h=4 style="Body"/>"#).contains("isn't a text layer"));
}

#[test]
fn errors_say_what_the_file_has() {
    let mut d = ds();
    assert!(d.t.markup_err(r#"<Instance component="Card"/>"#).contains("components: Button"));
    let e = d.t.markup_err(r#"<Instance component="Button" Title="x"/>"#);
    assert!(e.contains("no property \"Title\"") && e.contains("variant, Label"), "{e}");
    assert!(d.t.markup_err(r#"<Instance component="Button" variant="ghost"/>"#).contains("takes one of"));
    assert!(d.t.markup_err(r#"<Instance/>"#).contains("needs component="));
    // A component's name as a tag says how to place it.
    let e = d.t.markup_err(r#"<Button Label="Save"/>"#);
    assert!(e.contains(r#"<Instance component="Button" …/>"#), "{e}");
    assert!(d.t.markup_err(r#"<Card/>"#).contains("unknown tag <Card>"));
    assert!(
        d.t.markup_err(r#"<Instance component="Button"><Rect w=1 h=1/></Instance>"#).contains("come from its main")
    );
    assert!(d.t.markup_err(&format!(r#"<Instance component="Button" parent="{}"/>"#, d.primary)).contains("itself"));
}

/// A new instance given its own size and resizing (`w="fill"` in an auto layout) records both
/// as overrides, in the sorted list `InstanceData` requires (it failed validation when `opacity`
/// came before `layout.sizingH`).
#[test]
fn a_new_instance_filling_its_parent_lists_its_overrides_sorted() {
    let mut d = ds();
    let frame = d.t.markup(
        r#"<Frame name="Row" x=0 y=400 w=300 layout="vertical"><Instance component="Button" w="fill" opacity=0.5/></Frame>"#,
    )[0];
    let inst = d.t.doc.children(frame)[0];
    let data = d.t.doc.get(inst).unwrap().instance.clone().unwrap();
    assert_eq!(data.overrides[""], ["layout.sizingH", "opacity"]);
    assert_eq!(d.t.doc.get(inst).unwrap().size.w, 300.0);
}

#[test]
fn a_style_with_type_attributes_keeps_its_values_and_is_overridden_by_plain_ones() {
    let mut d = ds();
    let t = &mut d.t;
    let m = &d.modes;
    let lh = t.run(
        "variable.create",
        json!({"collection": s(d.theme), "name": "type/lead/line-height", "type": "float",
               "values": {&m[0]: 1.5, &m[1]: 1.5}}),
    )[0];
    let display = t.run(
        "variable.create",
        json!({"collection": s(d.theme), "name": "font/display", "type": "string",
               "values": {&m[0]: "Geist", &m[1]: "Geist"}}),
    )[0];
    // A style whose line height is a multiple (150 %) bound to a variable.
    let sample = t.markup(r#"<Text size=18 weight=600 lineHeight="150%" y=600>Lead</Text>"#)[0];
    t.run("variable.bind", json!({"ids": [s(sample)], "path": "text.lineHeight", "variable": s(lh)}));
    let lead = t.run("style.create", json!({"type": "text", "name": "Lead", "from": s(sample)}))[0];
    let text = |t: &super::T, id: NodeId| t.doc.get(id).unwrap().text.clone().unwrap();
    let bound = |t: &super::T, id: NodeId| t.doc.get(id).unwrap().bound_variables.clone().unwrap_or_default();
    t.run("document.setDefaultFont", json!({"family":"Local default"}));
    // A variable font on it detaches the style into bindings, its values kept: 150 %, not 1.5 px.
    let a = t.markup(r#"<Text style="Lead" font="{font/display}" y=700>Detached</Text>"#)[0];
    assert_eq!(text(t, a).line_height, Some(vangogh_schema::TextLength::Percent(150.0)));
    assert!(t.doc.get(a).unwrap().styles.is_none());
    assert_eq!(bound(t, a).get("text.lineHeight"), Some(&lh));
    assert_eq!(bound(t, a).get("text.fontFamily"), Some(&display));
    assert_eq!(text(t, a).font_family, "Geist");
    assert!(t.doc.get(a).unwrap().size.h > 20.0, "{:?}", t.doc.get(a).unwrap().size);
    // A plain weight over it overrides the style (Figma: an edited style property detaches it):
    // the weight is the element's, the other fields keep the style's variables.
    let b = t.markup(r#"<Text style="Lead" weight=400 y=800>Lighter</Text>"#)[0];
    assert_eq!((text(t, b).font_weight, text(t, b).font_size), (400, 18.0));
    assert_eq!(text(t, b).line_height, Some(vangogh_schema::TextLength::Percent(150.0)));
    assert!(t.doc.get(b).unwrap().styles.is_none());
    assert_eq!(bound(t, b).get("text.lineHeight"), Some(&lh));
    assert!(!bound(t, b).contains_key("text.fontWeight"));
    // The style alone stays linked.
    let c = t.markup(r#"<Text style="Lead" y=900>Linked</Text>"#)[0];
    assert_eq!(t.doc.get(c).unwrap().styles.as_ref().and_then(|r| r.text), Some(lead));
    assert_eq!(text(t, c).font_family, text(t, sample).font_family);
}

#[test]
fn an_instance_given_a_size_is_resized_like_by_hand() {
    // The Button main hugs; `h=60` makes the instance fixed at 60 (an override), `sizingV="fixed"`
    // too; an instance given no size keeps hugging, with no override.
    let mut d = ds();
    let f = d.t.markup(r#"<Frame name="Col" w=400 layout="vertical"><Instance component="Button" h=60/><Instance component="Button" sizingV="fixed" h=61/><Instance component="Button"/></Frame>"#)[0];
    let kids: Vec<_> = d.t.doc.children(f).to_vec();
    let main_layout = d.t.doc.get(d.primary).unwrap().layout.unwrap_or_default();
    for (k, h) in [(0, 60.0), (1, 61.0)] {
        let n = d.t.doc.get(kids[k]).unwrap();
        assert_eq!((n.size.h, n.layout.unwrap().sizing_v), (h, vangogh_schema::Sizing::Fixed), "{k}");
        assert!(n.instance.as_ref().unwrap().overrides[""].contains(&"layout.sizingV".to_string()));
    }
    // Binding its height keeps what the main binds on it (its fill).
    d.t.run("variable.bind", json!({"ids": [s(d.primary)], "path": "fills.0.color", "variable": s(d.action)}));
    let bound = d.t.markup(r#"<Frame name="Col2" w=400 layout="vertical"><Instance component="Button" variant="primary" h="{space/4}"/></Frame>"#)[0];
    let b = d.t.doc.get(d.t.doc.children(bound)[0]).unwrap();
    let vars = b.bound_variables.clone().unwrap_or_default();
    assert_eq!(vars.get("size.h"), Some(&d.space));
    let main_vars = d.t.doc.get(d.primary).unwrap().bound_variables.clone().unwrap_or_default();
    assert!(!main_vars.is_empty());
    for (k, v) in &main_vars {
        assert_eq!(vars.get(k), Some(v), "the main's binding of {k} is kept");
    }
    let plain = d.t.doc.get(kids[2]).unwrap();
    assert_eq!(plain.layout.unwrap_or_default().sizing_v, main_layout.sizing_v);
    assert!(plain.instance.as_ref().unwrap().overrides.get("").is_none_or(|u| u.is_empty()), "{:?}", plain.instance);
}
