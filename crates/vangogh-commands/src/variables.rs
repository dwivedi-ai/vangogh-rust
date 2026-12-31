//! Variables (package 5.2; docs/08 § Variables, decisions D27/D29; Figma parity:
//! `docs/research/figma-design-system-parity.md` §§ 7–9). Collections with modes, variables with a
//! value per mode (a literal or an alias), scopes, code syntax; binding them to layers'
//! properties and choosing modes on pages and layers. The stored values follow in the same
//! transaction (`vangogh_doc::Doc::apply`'s variable pass); a raw edit of a bound property unbinds it
//! ([`crate::bindings`]).

use crate::bindings::{SLOTS, bindings_for_layer, link, refs_value, set_link, styled_by};
use crate::helpers::*;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use vangogh_doc::{Doc, Op, Ref};
use vangogh_schema::{
    CodeSyntax, CollectionData, Color, LayoutMode, MAX_MODE_NAME, MAX_MODES, MainAlign, ModeId, Node, NodeId, NodeKind,
    ROOT_ID, VariableData, VariableMode, VariableScope, VariableType, VariableValue, bindable_field,
};

pub fn register(r: &mut Registry) {
    r.register(
        "variable.createCollection",
        "New variable collection",
        "Create a variable collection (Figma's Local variables ▸ Create collection) with one mode, \"Mode 1\", or \
         the modes named in `modes` (the first is the default).",
        create_collection,
    );
    r.register("variable.renameCollection", "Rename collection", "Rename a variable collection.", rename_collection);
    r.register(
        "variable.deleteCollection",
        "Delete collection",
        "Delete a variable collection and its variables. Layers bound to them keep their current values, unbound; \
         variables elsewhere that alias them get the values they resolved to; mode choices for it are removed.",
        delete_collection,
    );
    r.register(
        "variable.addMode",
        "New mode",
        "Add a mode (a column of values: Light/Dark, Brand A/B, Compact/Comfortable…) to a collection. Every \
         variable copies its value from the first mode, or from `copyFrom` (Figma's Duplicate mode).",
        add_mode,
    );
    r.register("variable.renameMode", "Rename mode", "Rename a mode of a collection.", rename_mode);
    r.register(
        "variable.removeMode",
        "Delete mode",
        "Delete a mode and its values. A collection keeps at least one mode; layers set to it go back to Auto; if \
         it was the default, the next mode becomes the default.",
        remove_mode,
    );
    r.register(
        "variable.setDefaultMode",
        "Set as default",
        "Make a mode the collection's default (it moves to the first column). Layers on Auto follow it; layers set \
         to a mode keep theirs.",
        set_default_mode,
    );
    r.register(
        "variable.create",
        "New variable",
        "Create a variable of a type (color, float, string, boolean) in a collection — the first one, or a new \
         \"Collection\" when the file has none. `value` sets every mode; `values` sets modes by id; other modes get \
         the type's default (white, 0, \"\", true). Names use / for groups (\"color/bg/surface\").",
        create_variable,
    );
    r.register(
        "variable.rename",
        "Rename variable",
        "Rename a variable (slashes make groups; no '.', '{' or '}'; unique in its collection).",
        rename_variable,
    );
    r.register(
        "variable.setValue",
        "Set variable value",
        "Set a variable's value in one mode (or every mode when `mode` is omitted): a literal of its type (colour as \
         hex or {r,g,b,a} 0–1, number, string, boolean) or an alias {\"type\": \"variableAlias\", \"id\": <variable \
         of the same type, in any collection>}. In any one mode, aliases can't lead back to the variable.",
        set_value,
    );
    r.register(
        "variable.setScopes",
        "Set variable scopes",
        "Set where variables are offered (Figma's scopes): [\"allScopes\"] (everywhere their type fits), or any of \
         frameFill, shapeFill, textFill, allFills, strokeColor, effectColor (colours); cornerRadius, widthHeight, \
         gap, strokeFloat, opacity, effectFloat, fontSize, fontWeight, lineHeight, letterSpacing, paragraphSpacing, \
         paragraphIndent, textContent (numbers); fontFamily, fontStyle, textContent (strings); [] = nowhere. \
         `variable.bind` only binds a variable where its scopes offer it.",
        set_scopes,
    );
    r.register(
        "variable.setCodeSyntax",
        "Set code syntax",
        "Set a variable's name in code per platform (web, android, ios); \"\" removes one.",
        set_code_syntax,
    );
    r.register("variable.setDescription", "Set variable description", "Set a variable's description.", set_description);
    r.register(
        "variable.setHidden",
        "Hide from publishing",
        "Hide variables or whole collections from publishing (they stay usable in this file), or show them again.",
        set_hidden,
    );
    r.register(
        "variable.delete",
        "Delete variables",
        "Delete variables. Layers bound to them keep their current values, unbound; variables that alias them get \
         the values they resolved to.",
        delete_variables,
    );
    r.register(
        "variable.bind",
        "Apply variable",
        "Bind a variable to a property of layers (or of a style's value), which then holds the variable's value \
         in the layer's mode. Paths: fills.N.color, fills.N.stops.M.color, strokes.N.color, strokeWeight, \
         strokeStyle.weights.top|right|bottom|left, cornerRadius, opacity, visible, size.w|h, layout.minW|maxW|minH|\
         maxH, autoLayout.gap|crossGap (stacks), autoLayout.grid.columnGap|rowGap, autoLayout.padding.top|right|bottom|left, effects.N.color|x|y|blur|spread, \
         layoutGrids.N.count|size|gutter|margin|color, text.characters|fontFamily|fontWeight|fontSize|lineHeight|\
         letterSpacing|paragraphSpacing|paragraphIndent; on styles style.paints.N.color, style.text.*, style.effects.N.*, \
         style.layoutGrids.N.*. The variable's type must fit and its scopes must offer it there. Binding a width or \
         height makes that axis fixed.",
        bind,
    );
    r.register(
        "variable.unbind",
        "Detach variable",
        "Detach variables from layers' properties (all of them, or those at `paths`). The properties keep their \
         current values.",
        unbind,
    );
    r.register(
        "node.setMode",
        "Set variable mode",
        "Choose the mode of a collection for pages or layers and everything inside them (Figma's Appearance ▸ \
         variable mode); `mode` null = Auto (the nearest parent's choice, else the collection's default).",
        set_mode,
    );
}

// --- Lookups -----------------------------------------------------------------------------------

fn collection(doc: &Doc, id: NodeId) -> Result<(&Node, &CollectionData), CommandError> {
    let n = node(doc, id)?;
    let c = n
        .variable_collection
        .as_deref()
        .ok_or_else(|| CommandError::invalid(format!("{id} is a {:?}, not a variable collection", n.kind)))?;
    Ok((n, c))
}

fn variable(doc: &Doc, id: NodeId) -> Result<(&Node, &VariableData), CommandError> {
    let n = node(doc, id)?;
    let v = n
        .variable
        .as_deref()
        .ok_or_else(|| CommandError::invalid(format!("{id} is a {:?}, not a variable", n.kind)))?;
    Ok((n, v))
}

fn mode_of(c: &CollectionData, col: NodeId, mode: ModeId) -> Result<usize, CommandError> {
    c.modes
        .iter()
        .position(|m| m.mode_id == mode)
        .ok_or_else(|| CommandError::invalid(format!("collection {col} has no mode {mode}")))
}

/// The file's `Definitions` node, made (into `ops`) if it has none.
pub(crate) fn definitions(ctx: &mut CommandCtx, ops: &mut Vec<Op>) -> NodeId {
    if let Some(d) = ctx.doc.definitions() {
        return d;
    }
    let d = Node::new(
        ctx.ids.next_id(),
        NodeKind::Definitions,
        Some(ROOT_ID),
        ctx.doc.index_for_append(ROOT_ID),
        "Definitions",
    );
    let id = d.id;
    ops.push(Op::create(d));
    id
}

/// `base`, or "`base` N" with the first N no name in `taken` has (Figma: "Collection 2").
fn fresh_name<'a>(base: &str, taken: impl Iterator<Item = &'a str> + Clone) -> String {
    std::iter::once(base.to_string())
        .chain((2..).map(|i| format!("{base} {i}")))
        .find(|n| !taken.clone().any(|t| t == n))
        .expect("infinite")
}

fn check_name(name: &str, variable: bool) -> Result<String, CommandError> {
    let name = name.trim();
    vangogh_schema::check_group_name(name, variable).map_err(CommandError::invalid)?;
    Ok(name.to_string())
}

fn check_mode_name(name: &str) -> Result<String, CommandError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_MODE_NAME {
        return Err(CommandError::invalid(format!("mode names are 1–{MAX_MODE_NAME} characters")));
    }
    Ok(name.to_string())
}

/// A value for a variable of type `t` from JSON: an alias object, or a literal of the type
/// (colours also as hex).
fn parse_value(doc: &Doc, t: VariableType, v: &Value) -> Result<VariableValue, CommandError> {
    let bad = || CommandError::invalid(format!("{v} isn't a {} value or an alias", type_name(t)));
    if v.get("type").is_some() || v.get("id").is_some() {
        let parsed: VariableValue = serde_json::from_value(v.clone()).map_err(|_| bad())?;
        let VariableValue::Alias(a) = parsed else { return Err(bad()) };
        let (_, target) = variable(doc, a.id)?;
        if target.resolved_type != t {
            return Err(CommandError::invalid(format!(
                "a {} variable can't alias the {} variable {}",
                type_name(t),
                type_name(target.resolved_type),
                a.id
            )));
        }
        return Ok(parsed);
    }
    let value = match (t, v) {
        (VariableType::Color, Value::String(hex)) => VariableValue::Color(parse_color(hex)?),
        (VariableType::Color, Value::Object(_)) => {
            VariableValue::Color(serde_json::from_value::<Color>(v.clone()).map_err(|_| bad())?)
        }
        (VariableType::Float, Value::Number(n)) => VariableValue::Float(n.as_f64().ok_or_else(bad)?),
        (VariableType::String, Value::String(s)) => VariableValue::String(s.clone()),
        (VariableType::Boolean, Value::Bool(b)) => VariableValue::Boolean(*b),
        _ => return Err(bad()),
    };
    // The type's own limits (finite numbers, colour channels 0–1, string length).
    let probe = VariableData {
        resolved_type: t,
        values_by_mode: BTreeMap::from([(NodeId::new(0, 1), value.clone())]),
        description: String::new(),
        scopes: vec![],
        code_syntax: CodeSyntax::default(),
        hidden_from_publishing: false,
    };
    probe.validate().map_err(CommandError::invalid)?;
    Ok(value)
}

pub(crate) fn type_name(t: VariableType) -> &'static str {
    match t {
        VariableType::Boolean => "boolean",
        VariableType::Float => "number",
        VariableType::String => "string",
        VariableType::Color => "colour",
    }
}

fn default_value(t: VariableType) -> VariableValue {
    match t {
        VariableType::Color => VariableValue::Color(Color::WHITE),
        VariableType::Float => VariableValue::Float(0.0),
        VariableType::String => VariableValue::String(String::new()),
        VariableType::Boolean => VariableValue::Boolean(true),
    }
}

/// The literal `var` resolves to with `modes` chosen (collection → mode; others at their
/// default): what an alias to a deleted variable becomes.
fn resolve_with(doc: &Doc, var: NodeId, modes: &BTreeMap<NodeId, ModeId>) -> Option<VariableValue> {
    let mut seen = vec![];
    let mut cur = var;
    loop {
        if seen.contains(&cur) {
            return None;
        }
        seen.push(cur);
        let n = doc.get(cur)?;
        let col = n.parent?;
        let c = doc.get(col)?.variable_collection.as_ref()?;
        let mode = modes.get(&col).copied().filter(|m| c.has_mode(*m)).unwrap_or(c.default_mode_id);
        match n.variable.as_ref()?.values_by_mode.get(&mode)? {
            VariableValue::Alias(a) => cur = a.id,
            lit => return Some(lit.clone()),
        }
    }
}

/// Ops that let `gone` (variables) and `gone_collections` disappear: layers bound to them keep
/// their values unbound, variables aliasing them get the literal they resolved to (in their own
/// collection's mode where the target shares it, else the target collection's default), and mode
/// choices for the collections go.
fn release(doc: &Doc, gone: &[NodeId], gone_collections: &[NodeId]) -> Vec<Op> {
    let mut ops = vec![];
    let is_gone = |id: NodeId| gone.contains(&id);
    let mut users: Vec<NodeId> = gone.iter().flat_map(|v| doc.users_of(&Ref::Variable(*v))).collect();
    users.sort_unstable();
    users.dedup();
    for u in users {
        if is_gone(u) {
            continue;
        }
        let Some(n) = doc.get(u) else { continue };
        if let Some(b) = &n.bound_variables
            && b.values().any(|v| is_gone(*v))
            && !doc.inherits(u, "boundVariables")
        {
            let kept: BTreeMap<String, NodeId> =
                b.iter().filter(|(_, v)| !is_gone(**v)).map(|(p, v)| (p.clone(), *v)).collect();
            ops.push(Op::set(u, "boundVariables", (!kept.is_empty()).then_some(kept)));
        }
        if let Some(v) = &n.variable
            && v.aliases().any(is_gone)
        {
            let col = n.parent.expect("variables have a collection");
            let mut values = v.values_by_mode.clone();
            for (mode, value) in values.iter_mut() {
                if let VariableValue::Alias(a) = value
                    && is_gone(a.id)
                    && let Some(lit) = resolve_with(doc, a.id, &BTreeMap::from([(col, *mode)]))
                {
                    *value = lit;
                }
            }
            ops.push(Op::set(u, "variable.valuesByMode", values));
        }
    }
    let mut choosers: Vec<NodeId> = gone_collections.iter().flat_map(|c| doc.users_of(&Ref::Collection(*c))).collect();
    choosers.sort_unstable();
    choosers.dedup();
    for u in choosers {
        if doc.inherits(u, "explicitVariableModes") {
            continue;
        }
        let Some(modes) = doc.get(u).and_then(|n| n.explicit_variable_modes.as_ref()) else { continue };
        let kept: BTreeMap<NodeId, ModeId> =
            modes.iter().filter(|(c, _)| !gone_collections.contains(c)).map(|(c, m)| (*c, *m)).collect();
        ops.push(Op::set(u, "explicitVariableModes", (!kept.is_empty()).then_some(kept)));
    }
    ops
}

// --- Collections and modes ---------------------------------------------------------------------

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateCollection {
    /// Name; defaults to "Collection" (then "Collection 2", …).
    name: Option<String>,
    /// Mode names, the first the default; defaults to ["Mode 1"].
    modes: Option<Vec<String>>,
}

fn create_collection(ctx: &mut CommandCtx, a: CreateCollection) -> CommandResult {
    let mut ops = vec![];
    let (col, _) = new_collection(ctx, a.name, a.modes, &mut ops)?;
    Ok(CommandOutput::ops(ops).select(vec![col]))
}

/// A new collection (and `Definitions` if needed) into `ops`; its id and modes.
fn new_collection(
    ctx: &mut CommandCtx,
    name: Option<String>,
    modes: Option<Vec<String>>,
    ops: &mut Vec<Op>,
) -> Result<(NodeId, Vec<ModeId>), CommandError> {
    let defs = definitions(ctx, ops);
    let taken: Vec<&str> =
        ctx.doc.children(defs).iter().filter_map(|c| ctx.doc.get(*c)).map(|n| n.name.as_str()).collect();
    let name = match name {
        Some(n) => check_name(&n, false)?,
        None => fresh_name("Collection", taken.iter().copied()),
    };
    let names = modes.unwrap_or_else(|| vec!["Mode 1".into()]);
    if names.is_empty() || names.len() > MAX_MODES {
        return Err(CommandError::invalid(format!("a collection has 1–{MAX_MODES} modes")));
    }
    let modes: Vec<VariableMode> = names
        .iter()
        .map(|n| Ok(VariableMode { mode_id: ctx.ids.next_id(), name: check_mode_name(n)? }))
        .collect::<Result<_, CommandError>>()?;
    let data = CollectionData { default_mode_id: modes[0].mode_id, modes, hidden_from_publishing: false };
    data.validate().map_err(CommandError::invalid)?;
    let index = match ops.last() {
        // Definitions made just now: the collection is its first child.
        Some(Op::Create { node }) if node.id == defs => vangogh_schema::FractionalIndex::first(),
        _ => ctx.doc.index_for_append(defs),
    };
    let mut c = Node::new(ctx.ids.next_id(), NodeKind::VariableCollection, Some(defs), index, name);
    let ids = data.modes.iter().map(|m| m.mode_id).collect();
    c.variable_collection = Some(Box::new(data));
    let id = c.id;
    ops.push(Op::create(c));
    Ok((id, ids))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RenameCollection {
    id: NodeId,
    name: String,
}

fn rename_collection(ctx: &mut CommandCtx, a: RenameCollection) -> CommandResult {
    collection(ctx.doc, a.id)?;
    Ok(CommandOutput::ops(vec![Op::set(a.id, "name", check_name(&a.name, false)?)]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CollectionId {
    id: NodeId,
}

fn delete_collection(ctx: &mut CommandCtx, a: CollectionId) -> CommandResult {
    collection(ctx.doc, a.id)?;
    let vars = ctx.doc.children(a.id).to_vec();
    let mut ops = release(ctx.doc, &vars, &[a.id]);
    ops.push(Op::Delete { id: a.id });
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AddMode {
    collection: NodeId,
    /// Name; defaults to "Mode N".
    name: Option<String>,
    /// The mode whose values the new one copies (Figma's Duplicate mode); defaults to the first.
    copy_from: Option<ModeId>,
}

fn add_mode(ctx: &mut CommandCtx, a: AddMode) -> CommandResult {
    let (_, c) = collection(ctx.doc, a.collection)?;
    if c.modes.len() >= MAX_MODES {
        return Err(CommandError::invalid(format!("a collection has at most {MAX_MODES} modes")));
    }
    let from = match a.copy_from {
        Some(m) => m,
        None => c.modes[0].mode_id,
    };
    let at = mode_of(c, a.collection, from)?;
    let name = match a.name {
        Some(n) => check_mode_name(&n)?,
        None => (1..).map(|i| format!("Mode {i}")).find(|n| !c.modes.iter().any(|m| &m.name == n)).expect("infinite"),
    };
    let mode = ctx.ids.next_id();
    let mut data = c.clone();
    // A duplicate goes right after its original; a new mode at the end (Figma).
    let pos = if a.copy_from.is_some() { at + 1 } else { data.modes.len() };
    data.modes.insert(pos, VariableMode { mode_id: mode, name });
    data.validate().map_err(CommandError::invalid)?;
    let mut ops = vec![Op::set(a.collection, "variableCollection", data)];
    for v in ctx.doc.children(a.collection) {
        let (_, var) = variable(ctx.doc, *v)?;
        let value = var.values_by_mode.get(&from).cloned().unwrap_or_else(|| default_value(var.resolved_type));
        ops.push(Op::set(*v, format!("variable.valuesByMode.{mode}"), value));
    }
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RenameMode {
    collection: NodeId,
    mode: ModeId,
    name: String,
}

fn rename_mode(ctx: &mut CommandCtx, a: RenameMode) -> CommandResult {
    let (_, c) = collection(ctx.doc, a.collection)?;
    let at = mode_of(c, a.collection, a.mode)?;
    let mut data = c.clone();
    data.modes[at].name = check_mode_name(&a.name)?;
    data.validate().map_err(CommandError::invalid)?;
    Ok(CommandOutput::ops(vec![Op::set(a.collection, "variableCollection", data)]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ModeRef {
    collection: NodeId,
    mode: ModeId,
}

fn remove_mode(ctx: &mut CommandCtx, a: ModeRef) -> CommandResult {
    let (_, c) = collection(ctx.doc, a.collection)?;
    let at = mode_of(c, a.collection, a.mode)?;
    if c.modes.len() == 1 {
        return Err(CommandError::new("forbidden", "a collection keeps at least one mode"));
    }
    let mut data = c.clone();
    data.modes.remove(at);
    if data.default_mode_id == a.mode {
        data.default_mode_id = data.modes[0].mode_id;
    }
    let mut ops = vec![Op::set(a.collection, "variableCollection", data)];
    for v in ctx.doc.children(a.collection) {
        let (_, var) = variable(ctx.doc, *v)?;
        let mut values = var.values_by_mode.clone();
        values.remove(&a.mode);
        ops.push(Op::set(*v, "variable.valuesByMode", values));
    }
    // Layers set to it go back to Auto.
    ops.extend(back_to_auto(ctx.doc, &BTreeMap::from([(a.collection, BTreeSet::from([a.mode]))]), &|_| false));
    Ok(CommandOutput::ops(ops))
}

/// Set the layers that choose a mode which is going (`gone`, by collection) back to Auto; not
/// those `skip` names.
pub(crate) fn back_to_auto(
    doc: &Doc,
    gone: &BTreeMap<NodeId, BTreeSet<ModeId>>,
    skip: &dyn Fn(NodeId) -> bool,
) -> Vec<Op> {
    let mut choosers: BTreeSet<NodeId> = BTreeSet::new();
    for (collection, modes) in gone {
        if !modes.is_empty() {
            choosers.extend(doc.users_of(&Ref::Collection(*collection)));
        }
    }
    let mut ops = vec![];
    for u in choosers.into_iter().filter(|u| !doc.inherits(*u, "explicitVariableModes") && !skip(*u)) {
        let modes = doc.get(u).and_then(|n| n.explicit_variable_modes.as_ref()).expect("indexed users choose");
        let mut kept = modes.clone();
        kept.retain(|c, m| !gone.get(c).is_some_and(|gone| gone.contains(m)));
        if kept.len() != modes.len() {
            ops.push(Op::set(u, "explicitVariableModes", (!kept.is_empty()).then_some(kept)));
        }
    }
    ops
}

fn set_default_mode(ctx: &mut CommandCtx, a: ModeRef) -> CommandResult {
    let (_, c) = collection(ctx.doc, a.collection)?;
    let at = mode_of(c, a.collection, a.mode)?;
    if at == 0 && c.default_mode_id == a.mode {
        return Ok(CommandOutput::default());
    }
    let mut data = c.clone();
    let m = data.modes.remove(at);
    data.modes.insert(0, m);
    data.default_mode_id = a.mode;
    Ok(CommandOutput::ops(vec![Op::set(a.collection, "variableCollection", data)]))
}

// --- Variables ---------------------------------------------------------------------------------

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateVariable {
    /// The collection; defaults to the file's first, or a new "Collection".
    collection: Option<NodeId>,
    /// Name with / groups ("color/bg/surface"); defaults to the type ("Color", "Color 2", …).
    name: Option<String>,
    /// color, float, string or boolean.
    #[serde(rename = "type")]
    resolved_type: VariableType,
    /// The value in every mode (see variable.setValue for the forms).
    value: Option<Value>,
    /// Values by mode id (override `value` for those modes).
    #[serde(default)]
    values: BTreeMap<ModeId, Value>,
    #[serde(default)]
    description: String,
    /// Where it is offered (default ["allScopes"]).
    scopes: Option<Vec<VariableScope>>,
}

fn create_variable(ctx: &mut CommandCtx, a: CreateVariable) -> CommandResult {
    let mut ops = vec![];
    let first = ctx.doc.definitions().and_then(|d| {
        ctx.doc
            .children(d)
            .iter()
            .copied()
            .find(|c| ctx.doc.get(*c).is_some_and(|n| n.kind == NodeKind::VariableCollection))
    });
    let (col, modes, siblings): (NodeId, Vec<ModeId>, Vec<String>) = match a.collection.or(first) {
        Some(col) => {
            let (_, c) = collection(ctx.doc, col)?;
            let names = ctx.doc.children(col).iter().filter_map(|v| ctx.doc.get(*v)).map(|n| n.name.clone()).collect();
            (col, c.modes.iter().map(|m| m.mode_id).collect(), names)
        }
        None => {
            let (col, modes) = new_collection(ctx, None, None, &mut ops)?;
            (col, modes, vec![])
        }
    };
    let t = a.resolved_type;
    let name = match a.name {
        Some(n) => check_name(&n, true)?,
        None => fresh_name(
            match t {
                VariableType::Color => "Color",
                VariableType::Float => "Number",
                VariableType::String => "String",
                VariableType::Boolean => "Boolean",
            },
            siblings.iter().map(String::as_str),
        ),
    };
    if let Some(m) = a.values.keys().find(|m| !modes.contains(m)) {
        return Err(CommandError::invalid(format!("collection {col} has no mode {m}")));
    }
    let all = a.value.as_ref().map(|v| parse_value(ctx.doc, t, v)).transpose()?;
    let mut values = BTreeMap::new();
    for m in &modes {
        let v = match a.values.get(m) {
            Some(v) => parse_value(ctx.doc, t, v)?,
            None => all.clone().unwrap_or_else(|| default_value(t)),
        };
        values.insert(*m, v);
    }
    let data = VariableData {
        resolved_type: t,
        values_by_mode: values,
        description: a.description,
        scopes: a.scopes.unwrap_or_else(|| vec![VariableScope::AllScopes]),
        code_syntax: CodeSyntax::default(),
        hidden_from_publishing: false,
    };
    data.validate().map_err(CommandError::invalid)?;
    let index = if ops.is_empty() { ctx.doc.index_for_append(col) } else { vangogh_schema::FractionalIndex::first() };
    let mut v = Node::new(ctx.ids.next_id(), NodeKind::Variable, Some(col), index, name);
    v.variable = Some(Box::new(data));
    let id = v.id;
    ops.push(Op::create(v));
    Ok(CommandOutput::ops(ops).select(vec![id]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RenameVariable {
    id: NodeId,
    name: String,
}

fn rename_variable(ctx: &mut CommandCtx, a: RenameVariable) -> CommandResult {
    variable(ctx.doc, a.id)?;
    Ok(CommandOutput::ops(vec![Op::set(a.id, "name", check_name(&a.name, true)?)]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetValue {
    id: NodeId,
    /// The mode; omitted = every mode.
    mode: Option<ModeId>,
    /// A literal of the variable's type, or an alias {"type": "variableAlias", "id": …}.
    value: Value,
}

fn set_value(ctx: &mut CommandCtx, a: SetValue) -> CommandResult {
    let (n, v) = variable(ctx.doc, a.id)?;
    let col = n.parent.expect("variables have a collection");
    let value = parse_value(ctx.doc, v.resolved_type, &a.value)?;
    if value.alias() == Some(a.id) {
        return Err(CommandError::invalid("a variable can't alias itself"));
    }
    let modes: Vec<ModeId> = match a.mode {
        Some(m) => {
            let (_, c) = collection(ctx.doc, col)?;
            mode_of(c, col, m)?;
            vec![m]
        }
        None => v.values_by_mode.keys().copied().collect(),
    };
    let ops = modes
        .into_iter()
        .filter(|m| v.values_by_mode.get(m) != Some(&value))
        .map(|m| Op::set(a.id, format!("variable.valuesByMode.{m}"), value.clone()))
        .collect();
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetScopes {
    ids: Vec<NodeId>,
    scopes: Vec<VariableScope>,
}

fn set_scopes(ctx: &mut CommandCtx, a: SetScopes) -> CommandResult {
    require_ids(&a.ids)?;
    let mut ops = vec![];
    for id in &a.ids {
        let (_, v) = variable(ctx.doc, *id)?;
        let mut data = v.clone();
        data.scopes = a.scopes.clone();
        data.validate().map_err(|e| CommandError::invalid(format!("{id}: {e}")))?;
        ops.push(Op::set(*id, "variable.scopes", &a.scopes));
    }
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetCodeSyntax {
    id: NodeId,
    /// Web name, e.g. "var(--color-bg)"; "" removes it.
    web: Option<String>,
    android: Option<String>,
    ios: Option<String>,
}

fn set_code_syntax(ctx: &mut CommandCtx, a: SetCodeSyntax) -> CommandResult {
    let (_, v) = variable(ctx.doc, a.id)?;
    let mut cs = v.code_syntax.clone();
    for (slot, new) in [(&mut cs.web, a.web), (&mut cs.android, a.android), (&mut cs.ios, a.ios)] {
        if let Some(name) = new {
            *slot = (!name.trim().is_empty()).then(|| name.trim().to_string());
        }
    }
    let mut data = v.clone();
    data.code_syntax = cs.clone();
    data.validate().map_err(CommandError::invalid)?;
    Ok(CommandOutput::ops(vec![Op::set(a.id, "variable.codeSyntax", cs)]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetDescription {
    id: NodeId,
    description: String,
}

fn set_description(ctx: &mut CommandCtx, a: SetDescription) -> CommandResult {
    variable(ctx.doc, a.id)?;
    if a.description.len() > 4096 {
        return Err(CommandError::invalid("descriptions are at most 4096 bytes"));
    }
    Ok(CommandOutput::ops(vec![Op::set(a.id, "variable.description", a.description)]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetHidden {
    /// Variables and/or collections.
    ids: Vec<NodeId>,
    hidden: bool,
}

fn set_hidden(ctx: &mut CommandCtx, a: SetHidden) -> CommandResult {
    require_ids(&a.ids)?;
    let mut ops = vec![];
    for id in &a.ids {
        let n = node(ctx.doc, *id)?;
        let path = match n.kind {
            NodeKind::Variable => "variable.hiddenFromPublishing",
            NodeKind::VariableCollection => "variableCollection.hiddenFromPublishing",
            k => return Err(CommandError::invalid(format!("{id} is a {k:?}, not a variable or collection"))),
        };
        ops.push(Op::set(*id, path, a.hidden));
    }
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Ids {
    ids: Vec<NodeId>,
}

fn delete_variables(ctx: &mut CommandCtx, a: Ids) -> CommandResult {
    require_ids(&a.ids)?;
    let mut ids = a.ids.clone();
    ids.sort_unstable();
    ids.dedup();
    for id in &ids {
        variable(ctx.doc, *id)?;
    }
    let mut ops = release(ctx.doc, &ids, &[]);
    ops.extend(ids.iter().map(|id| Op::Delete { id: *id }));
    let n = ids.len();
    Ok(CommandOutput::ops(ops).label(if n == 1 { "Delete variable".into() } else { format!("Delete {n} variables") }))
}

// --- Bindings and modes on layers --------------------------------------------------------------

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Bind {
    /// Layers (or styles).
    ids: Vec<NodeId>,
    /// The property, e.g. "fills.0.color", "cornerRadius", "autoLayout.padding.left", "text.fontSize".
    path: String,
    variable: NodeId,
    /// Bind the minimum of a wrapped spaceBetween gap instead of switching to fixed spacing.
    as_minimum: Option<bool>,
    /// Apply a suggested binding only if the unbound minimum and resolved token still match.
    expected_minimum: Option<ExpectedMinimum>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ExpectedMinimum {
    mode: LayoutMode,
    gap: f64,
    token: f64,
}

fn bind(ctx: &mut CommandCtx, a: Bind) -> CommandResult {
    require_ids(&a.ids)?;
    variable(ctx.doc, a.variable)?;
    let minimum = a.as_minimum.unwrap_or(a.expected_minimum.is_some());
    if !minimum && a.expected_minimum.is_some() {
        return Err(CommandError::invalid("expectedMinimum requires a minimum binding. Remove asMinimum=false."));
    }
    let cross = a.path == "autoLayout.crossGap";
    let mut ops = vec![];
    for id in &a.ids {
        let n = node(ctx.doc, *id)?;
        let distribution = vangogh_doc::layout::gap_distribution(n, &a.path);
        if minimum {
            let Some(al) = n.auto_layout.as_ref().filter(|al| al.wrap && distribution.is_some()) else {
                if a.expected_minimum.is_some() {
                    return Err(CommandError::new(
                        "conflict",
                        "This gap is no longer a wrapped minimum. Check spacing again.",
                    ));
                }
                return Err(CommandError::invalid(format!(
                    "asMinimum on {id} requires a wrapped stack with spaceBetween on the requested gap axis."
                )));
            };
            if vangogh_doc::layout::spacing_locked(ctx.doc, *id) {
                return Err(CommandError::new("forbidden", "The spacing edit would change a locked layer."));
            }
            if let Some(expected) = &a.expected_minimum
                && (al.mode != expected.mode
                    || (if cross { al.cross_gap } else { al.gap }) != expected.gap
                    || n.bound_variables.as_ref().is_some_and(|b| b.contains_key(&a.path))
                    || ctx.doc.resolve_variable(a.variable, *id) != Some(VariableValue::Float(expected.token)))
            {
                return Err(CommandError::new("conflict", "The gap or variable changed. Check spacing again."));
            }
        }
        ops.extend(bind_ops(ctx.doc, n, &[(a.path.clone(), a.variable)])?);
        if let Some(path) = distribution.filter(|_| !minimum) {
            ops.push(Op::set(*id, path, MainAlign::Start));
        }
    }
    let mut out = CommandOutput::ops(ops);
    if minimum {
        out.spacing = Some(vangogh_doc::layout::SpacingCheck::Minimum { cross, variable: a.variable });
    }
    Ok(out)
}

/// The ops that bind `wanted` (property path → variable) on layer `n` — as it is, or as a
/// command is about to create it — after the checks `variable.bind` makes: the property takes
/// the variable's type, its scopes offer it there, the layer has the property. A variable on a
/// styled property detaches that style (its other variables stay bound); a bound width or
/// height becomes fixed.
pub(crate) fn bind_ops(doc: &Doc, n: &Node, wanted: &[(String, NodeId)]) -> Result<Vec<Op>, CommandError> {
    let id = n.id;
    let json = serde_json::to_value(n).expect("nodes serialize");
    let mut b = n.bound_variables.clone().unwrap_or_default();
    let mut refs = n.styles.as_deref().cloned();
    let mut ops = vec![];
    for (path, var) in wanted {
        if let Some(al) = &n.auto_layout {
            match path.as_str() {
                "autoLayout.gap" | "autoLayout.crossGap" if al.mode == LayoutMode::Grid => {
                    return Err(CommandError::invalid(format!(
                        "{id} is a grid. Bind autoLayout.grid.columnGap or autoLayout.grid.rowGap instead of {path}."
                    )));
                }
                "autoLayout.grid.columnGap" | "autoLayout.grid.rowGap" if al.mode != LayoutMode::Grid => {
                    return Err(CommandError::invalid(format!("{path} requires a grid. Bind autoLayout.gap on {id}.")));
                }
                "autoLayout.crossGap" if !al.wrap => {
                    return Err(CommandError::invalid(format!("{path} requires wrapped lines. Enable wrap on {id}.")));
                }
                _ => {}
            }
        }
        let (vn, v) = variable(doc, *var)?;
        let field = bindable_field(n.kind, path).ok_or_else(|| {
            let whole = if path.starts_with("text.runs.") {
                ": part of a text can't follow a variable. Bind the whole layer (fills.0.color), or give this part \
                 its own text layer"
            } else {
                ""
            };
            CommandError::invalid(format!("a variable can't be bound to {path:?} of a {:?} ({id}){whole}", n.kind))
        })?;
        if field.resolved_type != v.resolved_type {
            return Err(CommandError::invalid(format!(
                "{path:?} takes a {} variable; {:?} is a {}",
                type_name(field.resolved_type),
                vn.name,
                type_name(v.resolved_type)
            )));
        }
        if !field.offers(&v.scopes) {
            return Err(CommandError::invalid(format!(
                "{:?}'s scopes {:?} don't offer it for {path:?} (needs {:?}; change its scopes with variable.setScopes)",
                vn.name,
                v.scopes,
                field.scope.expect("unscoped fields offer every variable")
            )));
        }
        let parent = path.rsplit_once('.').map(|(p, _)| p);
        let there = match parent {
            None => true,
            Some(p) => vangogh_doc::path::lookup(&json, p).is_some_and(|v| v.is_object()),
        };
        let optional_leaf = path.starts_with("layout.") || path.ends_with("text.lineHeight");
        if !there || (!optional_leaf && vangogh_doc::path::lookup(&json, path).is_none()) {
            return Err(CommandError::invalid(format!("{id} has no {path:?} to bind (add it first)")));
        }
        if b.get(path) == Some(var) {
            continue;
        }
        if let Some(r) = refs.as_mut()
            && let Some((slot, ..)) = SLOTS.iter().find(|(slot, ..)| link(r, slot).is_some() && styled_by(slot, path))
        {
            if let Some(style) = link(r, slot).and_then(|s| doc.get(s)) {
                b.extend(bindings_for_layer(style, slot));
            }
            set_link(r, slot, None);
        }
        b.insert(path.clone(), *var);
        ops.extend(fix_axis(n, path));
    }
    if refs.as_ref() != n.styles.as_deref() {
        ops.insert(0, Op::set(id, "styles", refs_value(refs.unwrap_or_default())));
    }
    if Some(&b) != n.bound_variables.as_ref() && !b.is_empty() {
        ops.insert(0, Op::set(id, "boundVariables", b));
    }
    Ok(ops)
}

/// A bound width or height is a fixed size (Figma): hug / fill and text auto-sizing on that
/// axis give way.
fn fix_axis(n: &Node, path: &str) -> Vec<Op> {
    use vangogh_schema::{Sizing, TextResize};
    let (w, h) = match path {
        "size.w" => (true, false),
        "size.h" => (false, true),
        _ => return vec![],
    };
    let mut ops = vec![];
    if let Some(l) = &n.layout {
        if w && l.sizing_h != Sizing::Fixed {
            ops.push(Op::set(n.id, "layout.sizingH", Sizing::Fixed));
        }
        if h && l.sizing_v != Sizing::Fixed {
            ops.push(Op::set(n.id, "layout.sizingV", Sizing::Fixed));
        }
    }
    if let Some(t) = &n.text {
        let auto = match t.resize {
            TextResize::AutoWidth => true,
            TextResize::AutoHeight => h,
            TextResize::Fixed => false,
        };
        if auto {
            ops.push(Op::set(n.id, "text.resize", TextResize::Fixed));
        }
    }
    ops
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Unbind {
    ids: Vec<NodeId>,
    /// The properties to detach; omitted = all.
    paths: Option<Vec<String>>,
}

fn unbind(ctx: &mut CommandCtx, a: Unbind) -> CommandResult {
    require_ids(&a.ids)?;
    let mut ops = vec![];
    for id in &a.ids {
        let Some(b) = &node(ctx.doc, *id)?.bound_variables else { continue };
        let kept: BTreeMap<String, NodeId> = match &a.paths {
            None => BTreeMap::new(),
            Some(paths) => b.iter().filter(|(p, _)| !paths.contains(p)).map(|(p, v)| (p.clone(), *v)).collect(),
        };
        if &kept != b {
            ops.push(Op::set(*id, "boundVariables", (!kept.is_empty()).then_some(kept)));
        }
    }
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetMode {
    /// Pages and/or layers.
    ids: Vec<NodeId>,
    collection: NodeId,
    /// A mode of the collection; null = Auto.
    mode: Option<ModeId>,
}

fn set_mode(ctx: &mut CommandCtx, a: SetMode) -> CommandResult {
    require_ids(&a.ids)?;
    let (_, c) = collection(ctx.doc, a.collection)?;
    if let Some(m) = a.mode {
        mode_of(c, a.collection, m)?;
    }
    let mut ops = vec![];
    for id in &a.ids {
        let n = node(ctx.doc, *id)?;
        if !(n.kind.is_scene() || n.kind == NodeKind::Page) {
            return Err(CommandError::invalid(format!("{id} is a {:?}; modes are chosen on pages and layers", n.kind)));
        }
        let mut modes = n.explicit_variable_modes.clone().unwrap_or_default();
        let changed = match a.mode {
            Some(m) => modes.insert(a.collection, m) != Some(m),
            None => modes.remove(&a.collection).is_some(),
        };
        if changed {
            ops.push(Op::set(*id, "explicitVariableModes", (!modes.is_empty()).then_some(modes)));
        }
    }
    Ok(CommandOutput::ops(ops))
}
