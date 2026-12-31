//! Variants and component properties (5.6): combine as variants (Figma's naming), add variant,
//! properties (boolean, text, instance swap, variant) declared, wired, set on instances, edited
//! and removed; variant switches carrying overrides Figma's way; nested instances' properties.
//! `T::run` checks every command undoes and redoes exactly.

use super::T;
use serde_json::json;
use vangogh_schema::{ComponentPropertyType, ComponentPropertyValue, NodeId, NodeKind};

fn s(id: NodeId) -> String {
    id.to_string()
}

fn hex(t: &T, id: NodeId) -> String {
    match &t.doc.get(id).unwrap().fills[0] {
        vangogh_schema::Paint::Solid { color, .. } => color.to_hex(),
        p => panic!("{p:?}"),
    }
}

impl T {
    pub(super) fn layer_of(&self, inst: NodeId, path: &[NodeId]) -> NodeId {
        self.doc
            .subtree(inst)
            .into_iter()
            .find(|d| self.doc.get(*d).unwrap().instance_source.as_deref() == Some(path))
            .unwrap_or_else(|| panic!("{inst} has no layer from {path:?}"))
    }

    pub(super) fn chars(&self, id: NodeId) -> String {
        self.doc.get(id).unwrap().text.as_ref().unwrap().characters.clone()
    }

    pub(super) fn defs(
        &self,
        id: NodeId,
    ) -> std::collections::BTreeMap<String, vangogh_schema::ComponentPropertyDefinition> {
        self.doc.get(id).unwrap().component.as_ref().unwrap().component_property_definitions.clone()
    }

    /// A main named `name` with a background (`fill`) and a "Label" text, at x.
    pub(super) fn main_at(&mut self, name: &str, x: f64, fill: &str) -> (NodeId, NodeId, NodeId) {
        let page = s(self.page());
        let f = self.run("frame.create", json!({"parent": page, "x": x, "y": 0, "w": 120, "h": 40, "name": name}))[0];
        let bg = self.run(
            "shape.createRectangle",
            json!({"parent": s(f), "x": 0, "y": 0, "w": 120, "h": 40, "fill": fill, "name": "Bg"}),
        )[0];
        let label = self
            .run("text.create", json!({"parent": s(f), "x": 10, "y": 10, "characters": "Button", "name": "Label"}))[0];
        let c = self.run("component.create", json!({"ids": [s(f)]}))[0];
        (c, bg, label)
    }
}

#[test]
fn combine_as_variants_reads_figma_names() {
    let mut t = T::new();
    let (a, ..) = t.main_at("Button/Primary/Sm", 0.0, "#111111");
    let (b, ..) = t.main_at("Button/Secondary/Lg", 200.0, "#222222");
    let set = t.run("componentSet.combineAsVariants", json!({"ids": [s(a), s(b)]}))[0];
    let n = t.doc.get(set).unwrap();
    assert_eq!((n.kind, n.name.as_str()), (NodeKind::ComponentSet, "Button"));
    assert!(n.fills.is_empty() && n.stroke_style.as_ref().unwrap().dashes == vec![10.0, 5.0], "dashed, no fill");
    assert_eq!(t.doc.get(a).unwrap().name, "Variant=Primary, Property 2=Sm");
    let d = t.defs(set);
    assert_eq!(d["Variant"].variant_options, vec!["Primary", "Secondary"]);
    assert_eq!(d["Property 2"].default_value, Some(ComponentPropertyValue::String("Sm".into())), "top-left");
    // Prop=Value names keep their properties; positions stay.
    let (c, ..) = t.main_at("Size=Sm, State=Hover", 0.0, "#333333");
    let (e, ..) = t.main_at("Size=Lg, State=Hover", 300.0, "#444444");
    let before = t.bounds(e);
    let set2 = t.run("componentSet.combineAsVariants", json!({"ids": [s(c), s(e)]}))[0];
    assert_eq!(t.defs(set2).keys().collect::<Vec<_>>(), vec!["Size", "State"]);
    assert_eq!(t.bounds(e), before, "the variants stay where they were");
    // Instances of the set are its default variant, named after the set.
    let i = t.run("instance.create", json!({"component": s(set)}))[0];
    assert_eq!(t.doc.main_component(i), Some(a));
    assert_eq!(t.doc.get(i).unwrap().name, "Button");
    assert_eq!(t.err("componentSet.combineAsVariants", json!({"ids": [s(a)]})), "invalid_args");
}

#[test]
fn add_variant_to_a_lone_main_and_to_a_set() {
    let mut t = T::new();
    let (m, ..) = t.main_at("Chip", 0.0, "#111111");
    let v2 = t.run("variant.add", json!({"id": s(m)}))[0];
    let set = t.doc.get(m).unwrap().parent.unwrap();
    assert_eq!(t.doc.get(set).unwrap().kind, NodeKind::ComponentSet);
    assert_eq!(t.doc.get(m).unwrap().name, "Property 1=Default");
    assert_eq!(t.doc.get(v2).unwrap().name, "Property 1=Variant2");
    assert!(t.bounds(v2).y > t.bounds(m).bottom(), "below");
    let v3 = t.run("variant.add", json!({"id": s(set)}))[0];
    assert_eq!(t.doc.get(v3).unwrap().name, "Property 1=Variant3");
    assert_eq!(t.defs(set)["Property 1"].variant_options, vec!["Default", "Variant2", "Variant3"]);
    assert!(t.bounds(set).bottom() >= t.bounds(v3).bottom(), "the set holds it");
}

#[test]
fn text_boolean_and_swap_properties() {
    let mut t = T::new();
    let (m, bg, label) = t.main_at("Button", 0.0, "#111111");
    let (icon, glyph, _) = t.main_at("Icon", 400.0, "#00FF00");
    let (star, ..) = t.main_at("Star", 600.0, "#FFFF00");
    let nested = t.run("instance.create", json!({"component": s(icon), "parent": s(m), "x": 90, "y": 5}))[0];
    t.run("component.addProperty", json!({"id": s(m), "name": "Label", "type": "text", "defaultValue": "Button"}));
    t.run("component.addProperty", json!({"id": s(m), "name": "Show icon", "type": "boolean", "defaultValue": true}));
    t.run(
        "component.addProperty",
        json!({"id": s(m), "name": "Icon", "type": "instanceSwap", "defaultValue": s(icon)}),
    );
    let d = t.defs(m);
    let key = |name: &str| d.keys().find(|k| k.starts_with(&format!("{name}#"))).unwrap().clone();
    assert_eq!(d[&key("Label")].kind, ComponentPropertyType::Text);
    t.run("component.bindProperty", json!({"layer": s(label), "field": "characters", "key": "Label"}));
    t.run("component.bindProperty", json!({"layer": s(nested), "field": "visible", "key": "Show icon"}));
    t.run("component.bindProperty", json!({"layer": s(nested), "field": "mainComponent", "key": "Icon"}));
    assert_eq!(
        t.err("component.bindProperty", json!({"layer": s(bg), "field": "characters", "key": "Label"})),
        "invalid_args"
    );
    let (i, j) = (
        t.run("instance.create", json!({"component": s(m)}))[0],
        t.run("instance.create", json!({"component": s(m), "x": 0, "y": 100}))[0],
    );
    t.run(
        "instance.setProperties",
        json!({"id": s(i), "properties": {"Label": "Save", "Show icon": false, "Icon": s(star)}}),
    );
    assert_eq!(t.chars(t.layer_of(i, &[label])), "Save");
    assert!(!t.doc.get(t.layer_of(i, &[nested])).unwrap().visible);
    assert_eq!(t.doc.main_component(t.layer_of(i, &[nested])), Some(star));
    assert!(t.doc.get(i).unwrap().instance.as_ref().unwrap().overrides.is_empty(), "values, not overrides");
    // A new default: the main shows it, instances without a value follow, the others keep theirs.
    t.run("component.editProperty", json!({"id": s(m), "key": "Label", "defaultValue": "Continue"}));
    assert_eq!(t.chars(label), "Continue");
    assert_eq!(
        (t.chars(t.layer_of(i, &[label])), t.chars(t.layer_of(j, &[label]))),
        ("Save".into(), "Continue".into())
    );
    // Rename: the key keeps its id, instances keep their value.
    t.run("component.editProperty", json!({"id": s(m), "key": key("Label"), "name": "Text"}));
    let renamed = key("Label").replace("Label#", "Text#");
    assert!(t.doc.get(i).unwrap().instance.as_ref().unwrap().component_properties.contains_key(&renamed));
    assert_eq!(t.chars(t.layer_of(i, &[label])), "Save");
    // Remove: the instance shows the main's again.
    t.run("component.removeProperty", json!({"id": s(m), "key": "Text"}));
    assert_eq!(t.chars(t.layer_of(i, &[label])), "Continue");
    assert!(t.doc.get(label).unwrap().component_property_references.is_none());
    let _ = glyph;
}

#[test]
fn a_variant_switch_keeps_custom_text_and_equal_overrides() {
    let mut t = T::new();
    // Figma's example: A and B share a fill, C doesn't.
    let (a, abg, alabel) = t.main_at("State=A", 0.0, "#1BC47D");
    let (b, bbg, blabel) = t.main_at("State=B", 200.0, "#1BC47D");
    let (c, cbg, _) = t.main_at("State=C", 400.0, "#FFFFFF");
    let set = t.run("componentSet.combineAsVariants", json!({"ids": [s(a), s(b), s(c)]}))[0];
    let i = t.run("instance.create", json!({"component": s(a), "parent": s(t.page()), "x": 0, "y": 300}))[0];
    t.run("node.setFill", json!({"ids": [s(t.layer_of(i, &[abg]))], "color": "#F531B3"}));
    t.run("text.setContent", json!({"id": s(t.layer_of(i, &[alabel])), "characters": "Buy now"}));
    t.run("instance.setProperties", json!({"id": s(i), "properties": {"State": "B"}}));
    assert_eq!(t.doc.main_component(i), Some(b));
    assert_eq!(hex(&t, t.layer_of(i, &[bbg])), "#F531B3", "same fill in A and B: kept");
    assert_eq!(t.chars(t.layer_of(i, &[blabel])), "Buy now", "text by name: kept");
    t.run("instance.setProperties", json!({"id": s(i), "properties": {"State": "C"}}));
    assert_eq!(hex(&t, t.layer_of(i, &[cbg])), "#FFFFFF", "C's fill differed: the main's wins");
    assert_eq!(t.doc.get(i).unwrap().name, t.doc.get(set).unwrap().name);
    assert_eq!(t.err("instance.setProperties", json!({"id": s(i), "properties": {"State": "Z"}})), "invalid_args");
}

#[test]
fn nested_instance_properties_are_overrides_of_the_outer_one() {
    let mut t = T::new();
    let (button, _, label) = t.main_at("Button", 0.0, "#111111");
    t.run("component.addProperty", json!({"id": s(button), "name": "Label", "type": "text", "defaultValue": "Button"}));
    t.run("component.bindProperty", json!({"layer": s(label), "field": "characters", "key": "Label"}));
    let page = s(t.page());
    let card = t.run("frame.create", json!({"parent": page, "x": 0, "y": 200, "w": 300, "h": 100, "name": "Card"}))[0];
    let nested = t.run("instance.create", json!({"component": s(button), "parent": s(card), "x": 10, "y": 10}))[0];
    let card = t.run("component.create", json!({"ids": [s(card)]}))[0];
    t.run("component.setExposed", json!({"ids": [s(nested)], "exposed": true}));
    let ci = t.run("instance.create", json!({"component": s(card), "x": 400, "y": 200}))[0];
    let copy = t.layer_of(ci, &[nested]);
    assert!(t.doc.get(copy).unwrap().instance.as_ref().unwrap().is_exposed_instance);
    t.run("instance.setProperties", json!({"id": s(copy), "properties": {"Label": "Pay"}}));
    assert_eq!(t.chars(t.layer_of(ci, &[nested, label])), "Pay");
    let o = t.doc.get(ci).unwrap().instance.as_ref().unwrap().overrides.clone();
    assert_eq!(o[&s(nested)], vec!["instance.componentProperties"]);
}

#[test]
fn definitions_are_figma_rest_shaped() {
    let mut t = T::new();
    let (m, ..) = t.main_at("Button", 0.0, "#111111");
    t.run("component.addProperty", json!({"id": s(m), "name": "Label", "type": "text", "defaultValue": "Go"}));
    t.run("component.addProperty", json!({"id": s(m), "name": "Size", "type": "variant", "defaultValue": "Md"}));
    let set = t.doc.get(m).unwrap().parent.unwrap();
    let json = serde_json::to_value(t.doc.get(set).unwrap().component.as_ref().unwrap()).unwrap();
    let defs = json["componentPropertyDefinitions"].as_object().unwrap();
    assert_eq!(defs["Size"], json!({"type": "variant", "defaultValue": "Md", "variantOptions": ["Md"]}));
    let (k, v) = defs.iter().find(|(k, _)| k.starts_with("Label#")).unwrap();
    assert!(vangogh_schema::split_property_key(k).1.unwrap().parse::<NodeId>().is_ok(), "{k}: Name#id");
    assert_eq!(v, &json!({"type": "text", "defaultValue": "Go"}));
    // The round trip: the JSON reads back to the same definitions.
    let back: vangogh_schema::ComponentData = serde_json::from_value(json.clone()).unwrap();
    back.validate().unwrap();
    assert_eq!(serde_json::to_value(&back).unwrap(), json);
    assert_eq!(t.doc.get(m).unwrap().name, "Size=Md");
}

// --- 5.7 Swap with override preservation, slots -------------------------------------------------

#[test]
fn swapping_carries_overrides_to_same_named_layers() {
    let mut t = T::new();
    // Primary and secondary buttons: both have Bg, Label and an Icon instance.
    let (icon, ..) = t.main_at("Icon", 600.0, "#000000");
    let (heart, ..) = t.main_at("Heart", 800.0, "#FF0000");
    let (primary, pbg, plabel) = t.main_at("Primary", 0.0, "#1473E6");
    let (secondary, sbg, slabel) = t.main_at("Secondary", 200.0, "#FFFFFF");
    let pi = t.run("instance.create", json!({"component": s(icon), "parent": s(primary), "x": 90, "y": 5}))[0];
    let si = t.run("instance.create", json!({"component": s(icon), "parent": s(secondary), "x": 90, "y": 5}))[0];
    for (inst, name) in [(pi, "Icon"), (si, "Icon")] {
        t.run("node.rename", json!({"id": s(inst), "name": name}));
    }
    let i = t.run("instance.create", json!({"component": s(primary), "x": 0, "y": 300}))[0];
    t.run("text.setContent", json!({"id": s(t.layer_of(i, &[plabel])), "characters": "Save"}));
    t.run("instance.swap", json!({"id": s(t.layer_of(i, &[pi])), "component": s(heart)}));
    t.run("node.setFill", json!({"ids": [s(t.layer_of(i, &[pbg]))], "color": "#123456"}));
    // Golden: primary → secondary keeps the label text, the icon swap and the fill (a swap
    // carries every override on same-named layers).
    t.run("instance.swap", json!({"id": s(i), "component": s(secondary)}));
    assert_eq!(t.doc.main_component(i), Some(secondary));
    assert_eq!(t.chars(t.layer_of(i, &[slabel])), "Save");
    assert_eq!(t.doc.main_component(t.layer_of(i, &[si])), Some(heart));
    assert_eq!(hex(&t, t.layer_of(i, &[sbg])), "#123456");
    // Text only (a drop from the assets panel).
    t.run("instance.swap", json!({"id": s(i), "component": s(primary), "carry": "textOnly"}));
    assert_eq!(t.chars(t.layer_of(i, &[plabel])), "Save");
    assert_eq!(hex(&t, t.layer_of(i, &[pbg])), "#1473E6");
    assert_eq!(t.doc.main_component(t.layer_of(i, &[pi])), Some(icon));
    assert_eq!(t.err("instance.swap", json!({"id": s(i), "component": s(primary)})), "no_op");
}

#[test]
fn slot_content_stays_across_swaps_and_variant_switches() {
    let mut t = T::new();
    let mut variants = vec![];
    for (k, name) in ["Size=Sm", "Size=Lg"].iter().enumerate() {
        let (m, ..) = t.main_at(name, k as f64 * 300.0, "#EEEEEE");
        let content =
            t.run("frame.create", json!({"parent": s(m), "x": 0, "y": 20, "w": 120, "h": 20, "name": "Content"}))[0];
        t.run("component.convertToSlot", json!({"ids": [s(content)], "name": "Content"}));
        variants.push((m, content));
    }
    let set = t
        .run("componentSet.combineAsVariants", json!({"ids": [s(variants[0].0), s(variants[1].0)], "name": "Card"}))[0];
    assert!(t.defs(set).keys().any(|k| k.starts_with("Content#")));
    let i =
        t.run("instance.create", json!({"component": s(variants[0].0), "parent": s(t.page()), "x": 0, "y": 400}))[0];
    let slot = t.layer_of(i, &[variants[0].1]);
    let own =
        t.run("shape.createEllipse", json!({"parent": s(slot), "x": 2, "y": 2, "w": 10, "h": 10, "name": "Mine"}))[0];
    assert!(t.doc.get(own).unwrap().instance_source.is_none(), "the instance's own");
    t.run("instance.setProperties", json!({"id": s(i), "properties": {"Size": "Lg"}}));
    assert_eq!(t.doc.get(own).unwrap().parent, Some(t.layer_of(i, &[variants[1].1])), "moved to the new slot");
    // The main changes: the content stays.
    t.run("node.setFill", json!({"ids": [s(variants[1].1)], "color": "#00FF00"}));
    assert!(t.doc.get(own).is_some());
    // Not on the main itself.
    assert_eq!(t.err("component.convertToSlot", json!({"ids": [s(variants[0].0)]})), "invalid_args");
}

#[test]
fn renaming_a_variant_renames_its_values() {
    // Figma: a variant's name is its values; renaming one to a new value adds it to the property
    // (and a value no variant has any more goes), a new property in the name is declared.
    let mut t = T::new();
    let (a, ..) = t.main_at("Size=Sm", 0.0, "#111111");
    let (b, ..) = t.main_at("Size=Lg", 200.0, "#222222");
    let set = t.run("componentSet.combineAsVariants", json!({"ids": [s(a), s(b)]}))[0];
    t.run("node.rename", json!({"id": s(b), "name": "Size=Xl"}));
    assert_eq!(t.defs(set)["Size"].variant_options, vec!["Sm", "Xl"]);
    let i = t.run("instance.create", json!({"component": s(set)}))[0];
    t.run("instance.setProperties", json!({"id": s(i), "properties": {"Size": "Xl"}}));
    assert_eq!(t.doc.main_component(i), Some(b));
    t.run("node.rename", json!({"id": s(a), "name": "Size=Sm, Tone=Dark"}));
    let d = t.defs(set);
    assert_eq!(d["Tone"].variant_options, vec!["Dark"]);
    assert_eq!(d["Tone"].default_value, Some(ComponentPropertyValue::String("Dark".into())));
}
