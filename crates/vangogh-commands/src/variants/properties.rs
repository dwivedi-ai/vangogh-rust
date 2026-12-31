use super::*;

pub(super) fn register(r: &mut Registry) {
    r.register(
        "component.addProperty",
        "Create component property",
        "Declare a property on a main component or set: boolean (shows/hides layers), text (a text's content), \
         instanceSwap (a nested instance's component, with preferred values), variant (makes a lone main a set; \
         on a set every variant gets the default), slot (a frame instances fill themselves). Wire layers to it with \
         component.bindProperty.",
        add_property,
    );
    r.register(
        "component.editProperty",
        "Edit component property",
        "Rename a property, change its default (instances that didn't set it follow), preferred values or slot \
         settings; for a variant property, rename a value (`renameValue`) or reorder its values (`variantOptions`).",
        edit_property,
    );
    r.register(
        "component.removeProperty",
        "Delete property",
        "Delete a component property: wired layers keep what they show, instances lose their value for it.",
        remove_property,
    );
    r.register(
        "component.bindProperty",
        "Apply property",
        "Wire a layer of a main to a property (Figma's apply-property icon): `field` visible (boolean), characters \
         (text), mainComponent (instanceSwap, a nested instance) or slot (a frame, not the main itself). The layer \
         takes the property's default. `key: null` unwires it.",
        bind_property,
    );
    r.register(
        "component.convertToSlot",
        "Convert to slot",
        "Make a layer of a main a slot (Figma's ⇧⌘S / Wrap in new slot): a frame instances fill with layers of their \
         own. A frame becomes the slot; other layers are wrapped in a new frame first. Not the main itself, nor a \
         layer in a nested instance.",
        convert_to_slot,
    );
    r.register(
        "component.setDescription",
        "Component description",
        "Set a main component's or set's description and documentation links (shown with its instances, given to \
         the AI).",
        set_description,
    );
    r.register(
        "component.setExposed",
        "Expose nested instances",
        "Show (or stop showing) the properties of nested instances of a main on its instances' panel (Figma's \
         Expose properties from ▸ Nested instances).",
        set_exposed,
    );
}

#[derive(Deserialize, JsonSchema, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum PropType {
    Boolean,
    Text,
    InstanceSwap,
    Variant,
    Slot,
}

impl PropType {
    fn kind(self) -> ComponentPropertyType {
        match self {
            PropType::Boolean => ComponentPropertyType::Boolean,
            PropType::Text => ComponentPropertyType::Text,
            PropType::InstanceSwap => ComponentPropertyType::InstanceSwap,
            PropType::Variant => ComponentPropertyType::Variant,
            PropType::Slot => ComponentPropertyType::Slot,
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AddProperty {
    /// A main component or a component set (a variant's set declares its properties).
    id: NodeId,
    name: String,
    #[serde(rename = "type")]
    kind: PropType,
    /// boolean: true/false; text: a string; instanceSwap: a component id; variant: the value every
    /// variant gets. Slots have none.
    default_value: Option<serde_json::Value>,
    /// instanceSwap / slot: components offered first.
    #[serde(default)]
    preferred_values: Vec<PreferredValue>,
    /// slot: limits and defaults.
    slot_settings: Option<SlotSettings>,
}

pub(super) fn property_value(
    kind: ComponentPropertyType,
    v: Option<&serde_json::Value>,
) -> Result<Option<ComponentPropertyValue>, CommandError> {
    use ComponentPropertyType::*;
    Ok(match (kind, v) {
        (Slot, _) => None,
        (Boolean, None) => Some(ComponentPropertyValue::Boolean(true)),
        (Text, None) => Some(ComponentPropertyValue::String(String::new())),
        (_, None) => return Err(CommandError::invalid("this property type needs a defaultValue")),
        (Boolean, Some(serde_json::Value::Bool(b))) => Some(ComponentPropertyValue::Boolean(*b)),
        (_, Some(serde_json::Value::String(s))) if kind != Boolean => Some(ComponentPropertyValue::String(s.clone())),
        _ => return Err(CommandError::invalid("defaultValue doesn't fit the property's type")),
    })
}

fn add_property(ctx: &mut CommandCtx, a: AddProperty) -> CommandResult {
    let n = node(ctx.doc, a.id)?;
    let target = if n.kind == NodeKind::Component { owner(ctx.doc, a.id) } else { a.id };
    let mut data = component_data(ctx.doc, target)?;
    let kind = a.kind.kind();
    let name = a.name.trim().to_string();
    let default = property_value(kind, a.default_value.as_ref())?;
    if kind == ComponentPropertyType::Variant {
        let value = match &default {
            Some(ComponentPropertyValue::String(s)) => clean_value(s),
            _ => return Err(CommandError::invalid("a variant property's defaultValue is its value")),
        };
        if data.component_property_definitions.contains_key(&name) {
            return Err(CommandError::invalid(format!("the set already has a property {name:?}")));
        }
        let mut ops = vec![];
        if ctx.doc.get(target).unwrap().kind == NodeKind::Component {
            // A lone main becomes a set (Figma).
            let values = vec![(name, value)];
            let label = ctx.doc.get(target).unwrap().name.clone();
            let set = make_set(ctx, &[target], label, &[values], &mut ops)?;
            return Ok(CommandOutput::ops(ops).select(vec![set]));
        }
        for v in variants(ctx.doc, target) {
            let mut values = values_of(ctx.doc, v);
            values.push((name.clone(), value.clone()));
            ops.push(Op::set(v, "name", variant_name(values.iter().map(|(k, v)| (k.as_str(), v.as_str())))));
        }
        let def = ComponentPropertyDefinition {
            kind,
            default_value: Some(ComponentPropertyValue::String(value.clone())),
            variant_options: vec![value],
            preferred_values: vec![],
            slot_settings: None,
        };
        def.validate(&name).map_err(CommandError::invalid)?;
        data.component_property_definitions.insert(name, def);
        ops.push(Op::set(target, "component", data));
        return Ok(CommandOutput::ops(ops));
    }
    // `Name#<id>`: a fresh id keeps two properties of one name apart (Figma).
    let key = format!("{name}#{}", ctx.ids.next_id());
    let def = ComponentPropertyDefinition {
        kind,
        default_value: default,
        variant_options: vec![],
        preferred_values: a.preferred_values,
        slot_settings: a.slot_settings,
    };
    def.validate(&key).map_err(CommandError::invalid)?;
    data.component_property_definitions.insert(key, def);
    Ok(CommandOutput::ops(vec![Op::set(target, "component", data)]))
}

/// The declaring node and key of property `key_or_name` of main/set/variant `id`.
pub(super) fn find_property(
    doc: &Doc,
    id: NodeId,
    key_or_name: &str,
) -> Result<(NodeId, String, ComponentPropertyDefinition), CommandError> {
    let n = node(doc, id)?;
    let target = if n.kind == NodeKind::Component { owner(doc, id) } else { id };
    let defs = defs(doc, target);
    let hit = defs
        .get_key_value(key_or_name)
        .or_else(|| {
            let mut by_name = defs.iter().filter(|(k, _)| split_property_key(k).0 == key_or_name);
            let first = by_name.next()?;
            by_name.next().is_none().then_some(first)
        })
        .ok_or_else(|| CommandError::invalid(format!("{target} has no property {key_or_name:?}")))?;
    Ok((target, hit.0.clone(), hit.1.clone()))
}

/// The mains a declaring node covers: a set's variants, or the main itself.
fn mains_of(doc: &Doc, target: NodeId) -> Vec<NodeId> {
    if doc.get(target).is_some_and(|n| n.kind == NodeKind::ComponentSet) { variants(doc, target) } else { vec![target] }
}

/// The layers of `mains` wired to `key` (field, layer).
fn wired_layers(doc: &Doc, mains: &[NodeId], key: &str) -> Vec<(&'static str, NodeId)> {
    let mut out = vec![];
    for m in mains {
        for d in doc.subtree(*m) {
            let Some(n) = doc.get(d).filter(|n| n.instance_source.is_none()) else { continue };
            for (field, k, _) in n.component_property_references.iter().flat_map(|r| r.links()) {
                if k == key {
                    out.push((field, d));
                }
            }
        }
    }
    out
}

/// The ops that make wired layer `layer` show `value` (the property's default: what the main shows).
fn show_default(doc: &Doc, field: &str, layer: NodeId, value: &ComponentPropertyValue) -> Vec<Op> {
    let Some(n) = doc.get(layer) else { return vec![] };
    match (field, value) {
        ("visible", ComponentPropertyValue::Boolean(b)) if n.visible != *b => vec![Op::set(layer, "visible", *b)],
        ("characters", ComponentPropertyValue::String(s)) if n.text.as_ref().is_some_and(|t| t.characters != *s) => {
            vec![Op::set(layer, "text.characters", s), Op::set(layer, "text.runs", serde_json::json!([]))]
        }
        ("mainComponent", ComponentPropertyValue::String(s)) => match (s.parse::<NodeId>(), &n.instance) {
            (Ok(c), Some(i)) if i.component_id != c && doc.get(c).is_some_and(|m| m.kind == NodeKind::Component) => {
                vec![Op::set(layer, "instance.componentId", c)]
            }
            _ => vec![],
        },
        _ => vec![],
    }
}

/// The instances of `mains` whose values name `key`: those placed by hand, and those nested in
/// another instance that sets them there (an override of the outer one; those that have the
/// value from their main follow it).
fn instances_setting(doc: &Doc, mains: &[NodeId], key: &str) -> Vec<NodeId> {
    let mut out = vec![];
    for m in mains {
        for u in doc.users_of(&vangogh_doc::Ref::Component(*m)) {
            let n = doc.get(u).unwrap();
            if (n.instance_source.is_none() || !doc.inherits(u, "instance.componentProperties"))
                && n.instance.as_ref().is_some_and(|i| i.component_properties.contains_key(key))
            {
                out.push(u);
            }
        }
    }
    out.sort();
    out
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RenameValue {
    from: String,
    to: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct EditProperty {
    /// The main component or set.
    id: NodeId,
    /// The property's key (`Label#1:2`, a variant's name) or its name.
    key: String,
    /// A new name.
    name: Option<String>,
    /// A new default (see component.addProperty).
    default_value: Option<serde_json::Value>,
    preferred_values: Option<Vec<PreferredValue>>,
    slot_settings: Option<SlotSettings>,
    /// Variant properties: rename one value (in every variant and instance).
    rename_value: Option<RenameValue>,
    /// Variant properties: the values in a new order.
    variant_options: Option<Vec<String>>,
}

fn edit_property(ctx: &mut CommandCtx, a: EditProperty) -> CommandResult {
    let doc = ctx.doc;
    let (target, key, mut def) = find_property(doc, a.id, &a.key)?;
    let mut data = component_data(doc, target)?;
    let mains = mains_of(doc, target);
    let mut ops = vec![];
    let variant = def.kind == ComponentPropertyType::Variant;
    if let Some(v) = &a.default_value {
        def.default_value = property_value(def.kind, Some(v))?;
        if !variant && let Some(value) = &def.default_value {
            for (field, layer) in wired_layers(doc, &mains, &key) {
                ops.extend(show_default(doc, field, layer, value));
            }
        }
    }
    assign(&mut def.preferred_values, a.preferred_values);
    if let Some(s) = a.slot_settings {
        def.slot_settings = Some(s);
    }
    // Variant values: renamed in every variant name; reordered in the list.
    let mut renamed_value: Option<(String, String)> = None;
    if let Some(r) = a.rename_value {
        if !variant {
            return Err(CommandError::invalid("only variant properties have values to rename"));
        }
        let to = clean_value(&r.to);
        let Some(at) = def.variant_options.iter().position(|v| *v == r.from) else {
            return Err(CommandError::invalid(format!("{key:?} has no value {:?}", r.from)));
        };
        def.variant_options[at] = to.clone();
        if def.default_value == Some(ComponentPropertyValue::String(r.from.clone())) {
            def.default_value = Some(ComponentPropertyValue::String(to.clone()));
        }
        renamed_value = Some((r.from, to));
    }
    if let Some(order) = a.variant_options {
        let mut sorted = order.clone();
        sorted.sort();
        let mut have = def.variant_options.clone();
        have.sort();
        if sorted != have {
            return Err(CommandError::invalid("variantOptions must list the property's values, reordered"));
        }
        def.variant_options = order;
    }
    let new_key = match &a.name {
        Some(name) if variant => name.trim().to_string(),
        Some(name) => match split_property_key(&key).1 {
            Some(id) => format!("{}#{id}", name.trim()),
            None => name.trim().to_string(),
        },
        None => key.clone(),
    };
    def.validate(&new_key).map_err(CommandError::invalid)?;
    if new_key != key && data.component_property_definitions.contains_key(&new_key) {
        return Err(CommandError::invalid(format!("there is a property {new_key:?} already")));
    }
    data.component_property_definitions.remove(&key);
    data.component_property_definitions.insert(new_key.clone(), def);
    if variant {
        for v in &mains {
            let values: Vec<(String, String)> = values_of(doc, *v)
                .into_iter()
                .map(|(k, val)| {
                    let val = match &renamed_value {
                        Some((from, to)) if k == key && val == *from => to.clone(),
                        _ => val,
                    };
                    (if k == key { new_key.clone() } else { k }, val)
                })
                .collect();
            let name = variant_name(values.iter().map(|(k, v)| (k.as_str(), v.as_str())));
            if doc.get(*v).unwrap().name != name {
                ops.push(Op::set(*v, "name", name));
            }
        }
    } else if new_key != key {
        update_references(doc, &mains, &key, Some(&new_key), &mut ops);
    }
    ops.push(Op::set(target, "component", data));
    Ok(CommandOutput::ops(ops))
}

/// A renamed or deleted property affects both the main's wired layers and
/// every instance with an explicit value. Keep that operation order stable.
fn update_references(doc: &Doc, mains: &[NodeId], key: &str, new_key: Option<&str>, ops: &mut Vec<Op>) {
    for (field, layer) in wired_layers(doc, mains, key) {
        let mut refs = doc.get(layer).unwrap().component_property_references.as_deref().cloned().unwrap_or_default();
        set_ref(&mut refs, field, new_key.map(str::to_owned));
        ops.push(Op::set(layer, "componentPropertyReferences", (!refs.is_empty()).then_some(refs)));
    }
    for id in instances_setting(doc, mains, key) {
        let mut data = doc.get(id).unwrap().instance.as_deref().unwrap().clone();
        if let (Some(value), Some(name)) = (data.component_properties.remove(key), new_key) {
            data.component_properties.insert(name.to_owned(), value);
        }
        ops.push(Op::set(id, "instance", data));
    }
}

fn set_ref(refs: &mut ComponentPropertyReferences, field: &str, key: Option<String>) {
    match field {
        "visible" => refs.visible = key,
        "characters" => refs.characters = key,
        "mainComponent" => refs.main_component = key,
        _ => refs.slot = key,
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RemoveProperty {
    id: NodeId,
    /// The key or name.
    key: String,
}

fn remove_property(ctx: &mut CommandCtx, a: RemoveProperty) -> CommandResult {
    let doc = ctx.doc;
    let (target, key, def) = find_property(doc, a.id, &a.key)?;
    let mut data = component_data(doc, target)?;
    let mains = mains_of(doc, target);
    let mut ops = vec![];
    if def.kind == ComponentPropertyType::Variant {
        let left =
            data.component_property_definitions.values().filter(|d| d.kind == ComponentPropertyType::Variant).count();
        if left <= 1 {
            // Figma deletes the set with its last variant property; vanGogh asks for that explicitly.
            return Err(CommandError::invalid(
                "this is the set's only variant property: delete the set (or its variants) instead",
            ));
        }
        for v in &mains {
            let values: Vec<(String, String)> = values_of(doc, *v).into_iter().filter(|(k, _)| *k != key).collect();
            ops.push(Op::set(*v, "name", variant_name(values.iter().map(|(k, v)| (k.as_str(), v.as_str())))));
        }
    } else {
        update_references(doc, &mains, &key, None, &mut ops);
    }
    data.component_property_definitions.remove(&key);
    ops.push(Op::set(target, "component", data));
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "camelCase")]
enum Field {
    Visible,
    Characters,
    MainComponent,
    Slot,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BindProperty {
    /// A layer of a main component (not inside a nested instance).
    layer: NodeId,
    field: Field,
    /// The property's key or name; null unwires the field.
    key: Option<String>,
}

fn bind_property(ctx: &mut CommandCtx, a: BindProperty) -> CommandResult {
    let doc = ctx.doc;
    let n = node(doc, a.layer)?;
    let main = doc
        .enclosing_component(a.layer)
        .ok_or_else(|| CommandError::invalid(format!("{} isn't a layer of a main component", a.layer)))?;
    if n.instance_source.is_some() {
        return Err(CommandError::invalid(format!(
            "{} is inside a nested instance: wire the instance itself",
            a.layer
        )));
    }
    // Not inside a slot (Figma: properties can't be bound to layers in a slot).
    if doc
        .ancestors(a.layer)
        .take_while(|x| *x != main)
        .any(|x| doc.get(x).and_then(|p| p.component_property_references.as_ref()).is_some_and(|r| r.slot.is_some()))
    {
        return Err(CommandError::invalid("layers inside a slot can't be wired to properties"));
    }
    let (field, kind) = match a.field {
        Field::Visible => ("visible", ComponentPropertyType::Boolean),
        Field::Characters => ("characters", ComponentPropertyType::Text),
        Field::MainComponent => ("mainComponent", ComponentPropertyType::InstanceSwap),
        Field::Slot => ("slot", ComponentPropertyType::Slot),
    };
    let fits = match a.field {
        Field::Visible => a.layer != main,
        Field::Characters => n.text.is_some(),
        Field::MainComponent => n.kind == NodeKind::Instance,
        Field::Slot => {
            n.kind.is_frame_like() && n.kind != NodeKind::Instance && a.layer != main && n.layout_grids.is_none()
        }
    };
    if !fits {
        return Err(CommandError::invalid(format!("{field} can't be wired on this layer ({:?})", n.kind)));
    }
    let mut refs = n.component_property_references.as_deref().cloned().unwrap_or_default();
    let mut ops = vec![];
    match &a.key {
        None => set_ref(&mut refs, field, None),
        Some(k) => {
            let (_, key, def) = find_property(doc, main, k)?;
            if def.kind != kind {
                return Err(CommandError::invalid(format!(
                    "{key:?} is a {:?} property; {field} takes a {kind:?} one",
                    def.kind
                )));
            }
            set_ref(&mut refs, field, Some(key));
            if let Some(v) = &def.default_value {
                ops.extend(show_default(doc, field, a.layer, v));
            }
        }
    }
    ops.push(Op::set(a.layer, "componentPropertyReferences", (!refs.is_empty()).then_some(refs)));
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetDescription {
    id: NodeId,
    description: Option<String>,
    documentation_links: Option<Vec<String>>,
}

fn set_description(ctx: &mut CommandCtx, a: SetDescription) -> CommandResult {
    let mut data = component_data(ctx.doc, a.id)?;
    assign(&mut data.description, a.description);
    if let Some(links) = a.documentation_links {
        data.documentation_links = links.into_iter().map(|uri| DocumentationLink { uri }).collect();
    }
    data.validate().map_err(CommandError::invalid)?;
    Ok(CommandOutput::ops(vec![Op::set(a.id, "component", data)]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetExposed {
    /// Instances nested in main components (placed there by hand).
    ids: Vec<NodeId>,
    exposed: bool,
}

fn set_exposed(ctx: &mut CommandCtx, a: SetExposed) -> CommandResult {
    require_ids(&a.ids)?;
    let mut ops = vec![];
    for id in a.ids {
        let n = node(ctx.doc, id)?;
        let ok =
            n.kind == NodeKind::Instance && n.instance_source.is_none() && ctx.doc.enclosing_component(id).is_some();
        if !ok {
            return Err(CommandError::invalid(format!("{id} isn't an instance nested in a main component")));
        }
        let mut d = n.instance.as_deref().unwrap().clone();
        if d.is_exposed_instance != a.exposed {
            d.is_exposed_instance = a.exposed;
            ops.push(Op::set(id, "instance", d));
        }
    }
    Ok(CommandOutput::ops(ops))
}

// --- Slots -------------------------------------------------------------------------------------

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ConvertToSlot {
    /// Layers of one main component sharing a parent (one frame: it becomes the slot).
    ids: Vec<NodeId>,
    /// The slot property's name (default "Slot", or "Slot N").
    name: Option<String>,
}

fn convert_to_slot(ctx: &mut CommandCtx, a: ConvertToSlot) -> CommandResult {
    let ids = paint_selection(ctx.doc, &a.ids)?;
    let main = ctx
        .doc
        .enclosing_component(ids[0])
        .ok_or_else(|| CommandError::invalid(format!("{} isn't a layer of a main component", ids[0])))?;
    for id in &ids {
        let n = node(ctx.doc, *id)?;
        if *id == main || n.instance_source.is_some() || ctx.doc.enclosing_component(*id) != Some(main) {
            return Err(CommandError::invalid(format!("{id} can't be a slot (a main's own layer below its top)")));
        }
    }
    let owner_id = owner(ctx.doc, main);
    let mut data = component_data(ctx.doc, owner_id)?;
    let taken = |n: &str| data.component_property_definitions.keys().any(|k| split_property_key(k).0 == n);
    let name = a.name.unwrap_or_else(|| {
        std::iter::once("Slot".to_string())
            .chain((2..).map(|i| format!("Slot {i}")))
            .find(|n| !taken(n))
            .expect("a name")
    });
    let key = format!("{name}#{}", ctx.ids.next_id());
    let def = ComponentPropertyDefinition {
        kind: ComponentPropertyType::Slot,
        default_value: None,
        variant_options: vec![],
        preferred_values: vec![],
        slot_settings: Some(SlotSettings::default()),
    };
    def.validate(&key).map_err(CommandError::invalid)?;
    data.component_property_definitions.insert(key.clone(), def);
    let mut ops = vec![Op::set(owner_id, "component", data)];
    let one = ctx.doc.get(ids[0]).unwrap();
    let frame = if ids.len() == 1 && one.kind == NodeKind::Frame && one.layout_grids.is_none() {
        ids[0]
    } else {
        let (f, _) = frame_around(ctx, &ids, Some(name.clone()), "wrap in a slot")?;
        wrap_stack(ctx.doc, f, &ids, &mut ops)
    };
    let mut refs =
        ctx.doc.get(frame).and_then(|n| n.component_property_references.as_deref().cloned()).unwrap_or_default();
    refs.slot = Some(key);
    ops.push(Op::set(frame, "componentPropertyReferences", refs));
    Ok(CommandOutput::ops(ops).select(vec![frame]))
}
