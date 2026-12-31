use super::properties::{find_property, property_value};
use super::*;

pub(super) fn register(r: &mut Registry) {
    r.register(
        "instance.setProperties",
        "Instance properties",
        "Set an instance's component properties by name or key: variant values switch its variant (custom text and \
         overrides on layers with the same name carry over, Figma's rules), booleans, texts, instance swaps (a \
         component id). Works on nested instances too (an override of the outer instance).",
        set_properties,
    );
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetProperties {
    /// An instance (on the canvas or nested in one).
    id: NodeId,
    /// Property name or key → value (variant: a value; boolean: true/false; text: a string; instance swap: a
    /// component id; null: back to the default).
    properties: BTreeMap<String, serde_json::Value>,
}

fn set_properties(ctx: &mut CommandCtx, a: SetProperties) -> CommandResult {
    let doc = ctx.doc;
    let n = node(doc, a.id)?;
    let data =
        n.instance.as_deref().cloned().ok_or_else(|| CommandError::invalid(format!("{} is not an instance", a.id)))?;
    let main = doc
        .main_component(a.id)
        .ok_or_else(|| CommandError::invalid(format!("the main component of {} is missing", a.id)))?;
    let (target, props) = choose(doc, main, &data.component_properties, &a.properties)?;
    if target == main {
        if props == data.component_properties {
            return Err(CommandError::new("no_op", "the instance has these values already"));
        }
        let mut d = data;
        d.component_properties = props;
        return Ok(CommandOutput::ops(property_swaps(ctx, a.id, main, d)?));
    }
    // A variant switch.
    let ops = swap_ops(ctx, a.id, target, props, Carry::Variant)?;
    Ok(CommandOutput::ops(ops))
}

/// The ops that give instance `id` (of `main`) the instance data `data` (new property values).
/// An instance-swap value that swaps a nested instance carries its overrides to the new
/// component's layers with the same names, as a swap does (Figma, research § 4).
pub(crate) fn property_swaps(
    ctx: &mut CommandCtx,
    id: NodeId,
    main: NodeId,
    data: vangogh_schema::InstanceData,
) -> Result<Vec<Op>, CommandError> {
    let doc = ctx.doc;
    let outer = doc.outer_instance(id).expect("an instance");
    let mut od = doc.get(outer).and_then(|n| n.instance.as_deref()).cloned().expect("an instance");
    // The nested instances that change component: the main's own layers wired to a swap value.
    let mut carried = vec![];
    for c in doc.subtree(id).into_iter().skip(1) {
        let Some(n) = doc.get(c).filter(|n| n.kind == NodeKind::Instance) else { continue };
        let Some(path) = n.instance_source.as_deref() else { continue };
        let Some(src) = path.last().and_then(|s| doc.get(*s)) else { continue };
        if doc.enclosing_component(src.id) != Some(main) || doc.outer_instance(c) != Some(outer) {
            continue;
        }
        let Some(key) = src.component_property_references.as_ref().and_then(|r| r.main_component.as_ref()) else {
            continue;
        };
        // The value, or (none set) what the main's layer shows.
        let to = match data.component_properties.get(key) {
            Some(ComponentPropertyValue::String(v)) => v.parse::<NodeId>().ok(),
            _ => src.instance.as_ref().map(|i| i.component_id),
        };
        let Some(to) = to.filter(|t| doc.get(*t).is_some_and(|m| m.kind == NodeKind::Component)) else { continue };
        let now = n.instance.as_ref().map(|i| i.component_id);
        if now == Some(to) || !doc.inherits(c, "instance.componentId") {
            continue;
        }
        let c_carried = crate::instances::carry_overrides(doc, c, to, Carry::Swap)?;
        crate::instances::rekey(&mut od, path, &c_carried);
        carried.push((id, path.to_vec(), c_carried));
    }
    if carried.is_empty() {
        return Ok(vec![Op::set(id, "instance", data)]);
    }
    let first = if outer == id {
        od.component_properties = data.component_properties;
        vec![Op::set(id, "instance", od)]
    } else {
        // Values set on a nested instance are an override of the outer one.
        let at = doc.get(id).and_then(|n| n.instance_source.clone()).unwrap_or_default();
        let list = od.overrides.entry(vangogh_schema::override_key(&at)).or_default();
        list.push("instance.componentProperties".into());
        list.sort();
        list.dedup();
        vec![Op::set(id, "instance", data), Op::set(outer, "instance", od)]
    };
    crate::instances::build_swapped(ctx, &[id], first, &carried)
}

/// An instance of `main` with property values `current` given `properties` (name or key →
/// value, as `instance.setProperties` takes them): the main it shows — the variant with the
/// values asked for, `main` itself when no variant property changes — and its property values.
pub(crate) fn choose(
    doc: &Doc,
    main: NodeId,
    current: &BTreeMap<String, ComponentPropertyValue>,
    properties: &BTreeMap<String, serde_json::Value>,
) -> Result<(NodeId, BTreeMap<String, ComponentPropertyValue>), CommandError> {
    let set = owner(doc, main);
    let mut values = values_of(doc, main);
    let mut props = current.clone();
    let mut variant_changed = false;
    for (k, v) in properties {
        let (_, key, def) = find_property(doc, set, k)?;
        if def.kind == ComponentPropertyType::Variant {
            let value = match v {
                serde_json::Value::String(s) => s.clone(),
                serde_json::Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
                serde_json::Value::Null => match &def.default_value {
                    Some(ComponentPropertyValue::String(s)) => s.clone(),
                    _ => continue,
                },
                _ => return Err(CommandError::invalid(format!("{key:?} takes one of {:?}", def.variant_options))),
            };
            if !def.variant_options.contains(&value) {
                return Err(CommandError::invalid(format!(
                    "{key:?} takes one of {:?}, not {value:?}",
                    def.variant_options
                )));
            }
            if let Some(slot) = values.iter_mut().find(|(x, _)| *x == key) {
                variant_changed |= slot.1 != value;
                slot.1 = value;
            }
            continue;
        }
        if def.kind == ComponentPropertyType::Slot {
            return Err(CommandError::invalid(format!("{key:?} is a slot: put layers in it instead")));
        }
        match v {
            serde_json::Value::Null => {
                props.remove(&key);
            }
            v => {
                let value = property_value(def.kind, Some(v))?.expect("not a slot");
                if def.kind == ComponentPropertyType::InstanceSwap
                    && let ComponentPropertyValue::String(c) = &value
                    && !c.parse::<NodeId>().ok().and_then(|c| doc.get(c)).is_some_and(|m| m.kind == NodeKind::Component)
                {
                    return Err(CommandError::invalid(format!("{c:?} isn't a main component")));
                }
                props.insert(key, value);
            }
        }
    }
    if !variant_changed {
        return Ok((main, props));
    }
    // The variant with exactly these values.
    let mut want = values.clone();
    want.sort();
    let target = variants(doc, set)
        .into_iter()
        .find(|v| {
            let mut have = values_of(doc, *v);
            have.sort();
            want == have
        })
        .ok_or_else(|| {
            let wanted = variant_name(values.iter().map(|(k, v)| (k.as_str(), v.as_str())));
            CommandError::invalid(format!("the set has no variant {wanted}"))
        })?;
    Ok((target, props))
}
