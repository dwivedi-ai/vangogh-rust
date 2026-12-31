//! The Phase 5 node fields (5.1): JSON round trips (property test), what may carry what, and
//! which properties variables bind to.

use proptest::prelude::*;
use std::collections::BTreeMap;
use vangogh_schema::*;

fn id() -> impl Strategy<Value = NodeId> {
    (1u32..50, 1u32..500).prop_map(|(s, c)| NodeId::new(s, c))
}

fn name() -> impl Strategy<Value = String> {
    "[A-Za-z][A-Za-z0-9 ]{0,8}(/[A-Za-z0-9]{1,6}){0,2}"
}

fn color() -> impl Strategy<Value = Color> {
    (0u8..=255, 0u8..=255, 0u8..=255, 0u8..=255)
        .prop_map(|(r, g, b, a)| Color::rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a as f32 / 255.0))
}

fn value(t: VariableType) -> BoxedStrategy<VariableValue> {
    let lit = match t {
        VariableType::Color => color().prop_map(VariableValue::Color).boxed(),
        VariableType::Float => (-1e6f64..1e6).prop_map(VariableValue::Float).boxed(),
        VariableType::String => "[a-z ]{0,12}".prop_map(VariableValue::String).boxed(),
        VariableType::Boolean => any::<bool>().prop_map(VariableValue::Boolean).boxed(),
    };
    prop_oneof![3 => lit, 1 => id().prop_map(|i| VariableValue::Alias(VariableAlias::to(i)))].boxed()
}

fn variable() -> impl Strategy<Value = VariableData> {
    prop_oneof![
        Just(VariableType::Color),
        Just(VariableType::Float),
        Just(VariableType::String),
        Just(VariableType::Boolean)
    ]
    .prop_flat_map(|t| {
        (
            Just(t),
            prop::collection::btree_map(id(), value(t), 1..4),
            "[a-z ]{0,10}",
            any::<bool>(),
            prop::option::of("--[a-z]{1,8}"),
        )
    })
    .prop_map(|(t, values_by_mode, description, hidden, web)| VariableData {
        resolved_type: t,
        values_by_mode,
        description,
        scopes: if hidden { vec![] } else { vec![VariableScope::AllScopes] },
        code_syntax: CodeSyntax { web, ..Default::default() },
        hidden_from_publishing: hidden,
    })
}

fn property_value() -> impl Strategy<Value = ComponentPropertyValue> {
    prop_oneof![
        any::<bool>().prop_map(ComponentPropertyValue::Boolean),
        "[a-z]{0,6}".prop_map(ComponentPropertyValue::String)
    ]
}

/// A scene node with any of the design-system fields that suit it.
fn scene_node() -> impl Strategy<Value = Node> {
    (
        id(),
        prop::option::of(prop::collection::vec(id(), 1..4)),
        prop::option::of(prop::collection::btree_map(
            prop::sample::select(vec![
                "fills.0.color",
                "cornerRadius",
                "opacity",
                "autoLayout.gap",
                "visible",
                "size.w",
            ]),
            id(),
            1..4,
        )),
        prop::option::of((prop::option::of(id()), prop::option::of(id()))),
        prop::option::of(prop::collection::btree_map(id(), id(), 1..3)),
        prop::option::of((prop::option::of("[a-z ]{1,10}"), prop::option::of("[a-z ]{0,10}"))),
        prop::option::of(prop_oneof![Just(LayoutDirection::Ltr), Just(LayoutDirection::Rtl)]),
        prop::option::of((id(), prop::collection::btree_map("[A-Z][a-z]{0,5}#1:[0-9]", property_value(), 0..3))),
    )
        .prop_map(|(id, source, bound, styles, modes, semantics, dir, instance)| {
            let kind = if instance.is_some() { NodeKind::Instance } else { NodeKind::Frame };
            let mut n = Node::new(id, kind, Some(NodeId::new(0, 1)), FractionalIndex::first(), "Layer");
            n.instance_source = source;
            n.bound_variables = bound.map(|b| b.into_iter().map(|(k, v)| (k.to_string(), v)).collect());
            n.styles = styles
                .filter(|(f, e)| f.is_some() || e.is_some())
                .map(|(fill, effect)| Box::new(StyleRefs { fill, effect, ..Default::default() }));
            n.explicit_variable_modes = modes;
            n.semantics = semantics
                .map(|(label, alt)| Box::new(Semantics { role: Some(Role::Button), label, alt, ..Default::default() }));
            n.layout_direction = dir;
            n.instance = instance.map(|(component_id, component_properties)| {
                Box::new(InstanceData {
                    component_id,
                    component_properties,
                    overrides: BTreeMap::from([("2:5;3:7".to_string(), vec!["fills".to_string()])]),
                    is_exposed_instance: false,
                })
            });
            n
        })
}

proptest! {
    #[test]
    fn scene_fields_round_trip(n in scene_node()) {
        prop_assert!(n.validate().is_ok(), "{:?}", n.validate());
        let json = serde_json::to_value(&n).unwrap();
        prop_assert_eq!(serde_json::from_value::<Node>(json).unwrap(), n);
    }

    #[test]
    fn variables_round_trip(v in variable(), name in name()) {
        let mut n = Node::new(NodeId::new(1, 1), NodeKind::Variable, Some(NodeId::new(1, 2)), FractionalIndex::first(), name);
        n.variable = Some(Box::new(v));
        prop_assert!(n.validate().is_ok(), "{:?}", n.validate());
        let json = serde_json::to_value(&n).unwrap();
        prop_assert_eq!(serde_json::from_value::<Node>(json).unwrap(), n);
    }
}

#[test]
fn data_blocks_belong_to_their_kinds() {
    let n = |kind| Node::new(NodeId::new(1, 1), kind, Some(NodeId::new(0, 1)), FractionalIndex::first(), "X");
    // A component and a set get an (empty) component block; a variable needs its data.
    assert!(n(NodeKind::Component).validate().is_ok());
    assert!(n(NodeKind::ComponentSet).validate().is_ok());
    assert!(n(NodeKind::Variable).validate().unwrap_err().contains("variable"));
    assert!(n(NodeKind::Instance).validate().unwrap_err().contains("instance"));
    let mut r = n(NodeKind::Rectangle);
    r.component = Some(Box::default());
    assert!(r.validate().is_err());
    // Definitions carry no scene properties.
    let mut s = n(NodeKind::Definitions);
    assert!(s.validate().is_ok());
    s.semantics = Some(Box::default());
    assert!(s.validate().is_err());
    s.semantics = None;
    s.fills = vec![Paint::solid(Color::WHITE)];
    assert!(s.validate().is_err());
    // Explicit modes: on pages and layers.
    let mut p = n(NodeKind::Page);
    p.explicit_variable_modes = Some(BTreeMap::from([(NodeId::new(1, 2), NodeId::new(1, 3))]));
    assert!(p.validate().is_ok());
    // Grid and text styles only where they apply; empty blocks are written as null.
    let mut r = n(NodeKind::Rectangle);
    r.styles = Some(Box::new(StyleRefs { text: Some(NodeId::new(1, 4)), ..Default::default() }));
    assert!(r.validate().is_err());
    r.styles = Some(Box::default());
    assert!(r.validate().unwrap_err().contains("null"));
    // Group names on definitions.
    let mut v = n(NodeKind::Style);
    v.name = "a//b".into();
    v.style = Some(Box::new(StyleData {
        hidden_from_publishing: false,
        style_type: StyleType::Effect,
        description: String::new(),
        paints: None,
        text: None,
        effects: Some(vec![]),
        layout_grids: None,
    }));
    assert!(v.validate().unwrap_err().contains("empty group"));
    v.name = "Shadow/Large".into();
    assert!(v.validate().is_ok());
    // Components, sets and instances are frames: auto layout, clipping, grids.
    let mut c = n(NodeKind::Instance);
    c.instance = Some(Box::new(InstanceData {
        component_id: NodeId::new(1, 9),
        component_properties: BTreeMap::new(),
        overrides: BTreeMap::new(),
        is_exposed_instance: false,
    }));
    c.auto_layout = Some(AutoLayout::default());
    c.corner_smoothing = Some(0.6);
    assert!(c.validate().is_ok());
}

#[test]
fn bindable_properties_and_their_types() {
    use VariableType::*;
    for (path, want) in [
        ("fills.0.color", vec![Color]),
        ("strokes.2.color", vec![Color]),
        ("effects.0.color", vec![Color]),
        ("effects.0.spread", vec![Float]),
        ("cornerRadius", vec![Float]),
        ("opacity", vec![Float]),
        ("visible", vec![Boolean]),
        ("size.w", vec![Float]),
        ("autoLayout.gap", vec![Float]),
        ("autoLayout.padding.top", vec![Float]),
        ("text.characters", vec![String]),
        ("text.fontSize", vec![Float]),
        ("text.fontFamily", vec![String]),
        ("text.lineHeight", vec![Float]),
        ("style.text.fontSize", vec![Float]),
        ("style.paints.0.color", vec![Color]),
        ("layoutGrids.0.gutter", vec![Float]),
    ] {
        let got = Node::bindable_types(path);
        assert!(want.iter().all(|t| got.contains(t)), "{path}: {got:?}");
    }
    let prop = Node::bindable_types("instance.componentProperties.Label#1:2");
    assert!(prop.contains(&Boolean) && prop.contains(&String));
    for path in [
        "fill",
        "fills",
        "fills.x.color",
        "id",
        "kind",
        "parent",
        "boundVariables.x",
        "text",
        "blendMode",
        "instance.componentId",
        "layoutDirection",
    ] {
        assert!(Node::bindable_types(path).is_empty(), "{path}");
    }
}

#[test]
fn per_key_sets_reach_id_keyed_maps() {
    for p in [
        "variable.valuesByMode.1:2",
        "explicitVariableModes.3:4",
        "instance.overrides.2:5;3:7",
        "boundVariables.cornerRadius",
    ] {
        assert!(Node::is_settable_path(p), "{p}");
    }
}

/// `Node::remap_ids` reaches every reference a node holds: after remapping, none of the old ids
/// is left anywhere in its JSON but its own id and parent (and mode ids, which aren't nodes).
#[test]
fn remap_reaches_every_reference() {
    use std::collections::BTreeMap;
    use vangogh_schema::*;
    let old = |c: u32| NodeId::new(9, c);
    let mode = NodeId::new(7, 1);
    let mut n = Node::new(old(1), NodeKind::Frame, Some(old(2)), FractionalIndex::first(), "All");
    n.instance_source = Some(vec![old(3), old(4)]);
    n.bound_variables = Some(BTreeMap::from([("opacity".to_string(), old(5))]));
    n.explicit_variable_modes = Some(BTreeMap::from([(old(6), mode)]));
    n.styles = Some(Box::new(StyleRefs {
        fill: Some(old(7)),
        stroke: Some(old(8)),
        text: Some(old(9)),
        effect: Some(old(10)),
        grid: Some(old(11)),
    }));
    n.screen = Some(ScreenMeta { device: Device::Phone, preset_id: None, variant_of: Some(old(12)), route: None });
    n.detached_from = Some(Box::new(DetachedFrom { component_id: old(13), component_key: None }));
    n.instance = Some(Box::new(InstanceData {
        component_id: old(14),
        component_properties: BTreeMap::from([
            ("Icon#1:1".to_string(), ComponentPropertyValue::String(old(15).to_string())),
            // A text that reads like an id stays as it is.
            ("Time#1:2".to_string(), ComponentPropertyValue::String("9:30".to_string())),
        ]),
        overrides: BTreeMap::from([(override_key(&[old(16), old(17)]), vec!["fills".to_string()])]),
        is_exposed_instance: false,
    }));
    let mut c = ComponentData::default();
    c.component_property_definitions.insert(
        "Icon#1:1".into(),
        ComponentPropertyDefinition {
            kind: ComponentPropertyType::InstanceSwap,
            default_value: Some(ComponentPropertyValue::String(old(18).to_string())),
            variant_options: vec![],
            preferred_values: vec![PreferredValue { kind: PreferredValueType::Component, key: old(19).to_string() }],
            slot_settings: None,
        },
    );
    n.component = Some(Box::new(c));
    n.variable = Some(Box::new(VariableData {
        resolved_type: VariableType::Color,
        values_by_mode: BTreeMap::from([(mode, VariableValue::Alias(VariableAlias::to(old(20))))]),
        description: String::new(),
        scopes: vec![],
        code_syntax: Default::default(),
        hidden_from_publishing: false,
    }));
    n.remap_ids(&|id| if id.session == 9 { NodeId::new(8, id.counter) } else { id }, &|k| k == "Icon#1:1");
    let time = n.instance.as_mut().unwrap().component_properties.remove("Time#1:2");
    assert_eq!(time, Some(ComponentPropertyValue::String("9:30".into())));
    let mut json = serde_json::to_value(&n).unwrap();
    let o = json.as_object_mut().unwrap();
    o.remove("id");
    o.remove("parent");
    let text = json.to_string();
    assert!(!text.contains("9:"), "an old id is left: {text}");
    assert!(text.contains("7:1"), "mode ids stay");
}
