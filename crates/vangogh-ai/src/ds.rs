//! The file's design system as the model sees it (P5 5.11, D27–D31): a **digest** of its
//! components, variables and styles for the system prompt, and the names the outline uses for
//! them (component properties as attributes, bound values as `{variable}`).
//!
//! The digest is part of the cached prompt prefix: it is a pure function of the file's
//! definitions and mains (no ids that change between runs, no counts of uses, nothing from the
//! run), written in a fixed order, so consecutive runs on a file re-read it from the cache. It
//! lists only what a design may use: variables whose scopes offer them somewhere (plumbing with
//! no scopes — primitives, a brand's raw colours — is left out, as Figma's pickers do), styles,
//! and the main components (with their properties, defaults and the components an instance swap
//! offers first).

use std::collections::BTreeMap;
use std::fmt::Write;
use vangogh_doc::Doc;
use vangogh_schema::{
    ComponentPropertyDefinition, ComponentPropertyType, ComponentPropertyValue, NodeId, NodeKind, StyleType,
    VariableScope, VariableType,
};

// Component labels and property attributes: markup reads what the outline writes.
pub use vangogh_commands::ds_names::{Prop, attr_name, component_label, owner, props};

/// A property value as an attribute value: `true`, `"Save"`, a component by its label.
pub fn value_text(doc: &Doc, def: &ComponentPropertyDefinition, v: &ComponentPropertyValue) -> String {
    match v {
        ComponentPropertyValue::Boolean(b) => b.to_string(),
        ComponentPropertyValue::String(s) if def.kind == ComponentPropertyType::InstanceSwap => {
            let label = s.parse::<NodeId>().ok().filter(|id| doc.get(*id).is_some()).map(|id| component_label(doc, id));
            quote(&label.unwrap_or_else(|| s.clone()))
        }
        ComponentPropertyValue::String(s) => quote(s),
    }
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))
}

/// The main components and sets of the file, in layer order: on the pages (inside `read_roots`
/// only, when given: a project's read policy), then the library copies in `Definitions`. A variant
/// is listed with its set.
pub fn mains(doc: &Doc, read_roots: Option<&[NodeId]>) -> Vec<NodeId> {
    let mut out = vec![];
    let mut roots: Vec<NodeId> = read_roots.map_or_else(|| doc.pages(), <[NodeId]>::to_vec);
    roots.extend(doc.definitions());
    let mut stack: Vec<NodeId> = roots.into_iter().rev().collect();
    while let Some(id) = stack.pop() {
        let Some(n) = doc.get(id) else { continue };
        match n.kind {
            NodeKind::ComponentSet | NodeKind::Component => out.push(id),
            // Instances hold copies, never mains.
            NodeKind::Instance | NodeKind::VariableCollection | NodeKind::Style => {}
            _ => stack.extend(doc.children(id).iter().rev().copied()),
        }
    }
    out
}

/// Longest description shown per component or variable.
const MAX_DESCRIPTION: usize = 90;

fn short(desc: &str) -> String {
    let one = desc.split('\n').next().unwrap_or_default().trim();
    if one.chars().count() <= MAX_DESCRIPTION {
        return one.to_string();
    }
    let cut: String = one.chars().take(MAX_DESCRIPTION - 1).collect();
    format!("{}…", cut.trim_end())
}

/// The design-system digest of `doc`, or `None` when it has no components, usable variables or
/// styles. `read_roots` (a project's read policy) limits the components to those the run may
/// read; variables and styles are the file's definitions and always listed.
pub fn digest(doc: &Doc, read_roots: Option<&[NodeId]>) -> Option<String> {
    let components = components_text(doc, read_roots);
    let variables = variables_text(doc);
    let styles = styles_text(doc);
    if components.is_empty() && variables.is_empty() && styles.is_empty() {
        return None;
    }
    let mut out = format!("\n\n{GUIDE}<design-system>\n");
    out.push_str(&capped([components, variables, styles].concat()));
    out.push_str("</design-system>");
    Some(out)
}

/// The most of the design system the digest lists (≈ 9k tokens): it goes into every run's
/// prompt, and a file that imported a large token set would otherwise pay for all of it.
pub const MAX_DIGEST_CHARS: usize = 32_000;

/// `body` cut at a line end within [`MAX_DIGEST_CHARS`], saying how much was left out.
fn capped(body: String) -> String {
    if body.len() <= MAX_DIGEST_CHARS {
        return body;
    }
    let mut cut = MAX_DIGEST_CHARS;
    while !body.is_char_boundary(cut) {
        cut -= 1;
    }
    let end = body[..cut].rfind('\n').map_or(0, |i| i + 1);
    let left = body[end..].lines().count();
    format!(
        "{}(… {left} more lines of the design system aren't listed here: find components with find_layers, and read a \
         layer's bound variables and styles with get_node.)\n",
        &body[..end]
    )
}

/// How to use what the digest lists (said once, with it, so files without a system pay nothing).
pub const GUIDE: &str = "This file has a design system (the <design-system> block). Build with it: place its components as \
instances and set their properties, bind colours and sizes to its variables, give text its text styles; use a raw \
value only where the system has none. Markup: <Instance component=\"Button\" Kind=\"primary\" Label=\"Save\"/> (an \
instance, its properties as attributes: one listed as Attr(Name) is written Attr; a new instance takes no child \
elements: fill its slots by id once it exists), padding=\"{space/inset/md}\" or \
radius=\"{radius/control}\" (bound to a variable by name), <Text style=\"text/body\"> and effectStyle=\"effect/raised\" \
(styles by name). Names are listed factored: type/{body, ui}/size is type/body/size and type/ui/size. Bind or style \
an existing layer the same way by its id: <Frame id=\"4:2\" fill=\"{color/bg/surface}\"/>. Outlines show the design \
the same way, an instance compactly: its properties, and inside it only the layers it overrides and its slots. \
Commands (run_command): instance_create {component: id} then instance_setProperties (property names have their \
spaces: ShowLabel is \"Show label\"), instance_swap, instance_detach.\n";

fn components_text(doc: &Doc, read_roots: Option<&[NodeId]>) -> String {
    let mut out = String::new();
    for id in mains(doc, read_roots) {
        let n = doc.get(id).expect("listed");
        // Variants are listed with their set.
        if n.kind == NodeKind::Component && owner(doc, id) != id {
            continue;
        }
        if out.is_empty() {
            out.push_str("Components (id, properties: * = default, swap = the components offered first):\n");
        }
        let _ = write!(out, "- {} {id}", n.name);
        let desc = n.component.as_ref().map(|c| short(&c.description)).unwrap_or_default();
        if !desc.is_empty() {
            let _ = write!(out, ": {desc}");
        }
        for p in props(doc, id) {
            out.push(' ');
            out.push_str(&prop_text(doc, &p));
        }
        out.push('\n');
    }
    out
}

/// `Kind=primary|secondary*`, `Label="Save"`, `LeadingIcon=false`, `Icon=swap(Icon[Glyph=plus]|…)`,
/// `Content=slot`, with the property's own name when its attribute differs from it.
fn prop_text(doc: &Doc, p: &Prop) -> String {
    // The name, when the attribute doesn't spell it (a symbol, a clash): commands take names.
    let plain = p.name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-'));
    let named = if plain && attr_name(&p.name) == p.attr { String::new() } else { format!("({})", p.name) };
    let default = p.def.default_value.as_ref();
    let value = match p.def.kind {
        ComponentPropertyType::Variant => {
            let d = default.and_then(|v| if let ComponentPropertyValue::String(s) = v { Some(s) } else { None });
            p.def
                .variant_options
                .iter()
                .map(|o| if Some(o) == d { format!("{o}*") } else { o.clone() })
                .collect::<Vec<_>>()
                .join("|")
        }
        ComponentPropertyType::Slot => "slot".into(),
        ComponentPropertyType::InstanceSwap => {
            let mut offered: Vec<String> = p
                .def
                .preferred_values
                .iter()
                .map(|v| match v.key.parse::<NodeId>().ok().filter(|id| doc.get(*id).is_some()) {
                    Some(id) => component_label(doc, id),
                    None => v.key.clone(),
                })
                .collect();
            let current = default.map(|v| value_text(doc, &p.def, v));
            if offered.is_empty()
                && let Some(c) = &current
            {
                offered.push(c.trim_matches('"').to_string());
            }
            format!("swap({})", offered.join("|"))
        }
        _ => default.map(|v| value_text(doc, &p.def, v)).unwrap_or_default(),
    };
    format!("{}{named}={value}", p.attr)
}

/// The file's collections in layer order, each with its usable variables grouped by scopes.
fn variables_text(doc: &Doc) -> String {
    let Some(defs) = doc.definitions() else { return String::new() };
    let mut out = String::new();
    for c in doc.children(defs) {
        let Some(col) = doc.get(*c).filter(|n| n.kind == NodeKind::VariableCollection) else { continue };
        let Some(cd) = col.variable_collection.as_deref() else { continue };
        // Scopes (as written) → variables (name, description).
        let mut groups: Vec<(String, Vec<(String, String)>)> = vec![];
        let mut stack: Vec<NodeId> = doc.children(col.id).iter().rev().copied().collect();
        while let Some(id) = stack.pop() {
            let Some(n) = doc.get(id) else { continue };
            let Some(v) = n.variable.as_deref() else {
                stack.extend(doc.children(id).iter().rev().copied());
                continue;
            };
            if v.scopes.is_empty() {
                continue;
            }
            let scope = scopes_text(&v.scopes, v.resolved_type);
            // Colours carry their descriptions (which one to pick is the hard choice); sizes and
            // fonts say it in their names.
            let desc = if v.resolved_type == VariableType::Color { short(&v.description) } else { String::new() };
            let item = (n.name.clone(), desc);
            match groups.iter_mut().find(|(s, _)| *s == scope) {
                Some((_, list)) => list.push(item),
                None => groups.push((scope, vec![item])),
            }
        }
        if groups.is_empty() {
            continue;
        }
        if out.is_empty() {
            out.push_str("Variables by collection (modes, * = default) and [where they bind]:\n");
        }
        let modes: Vec<String> = cd
            .modes
            .iter()
            .map(|m| if m.mode_id == cd.default_mode_id { format!("{}*", m.name) } else { m.name.clone() })
            .collect();
        let _ = writeln!(out, "{} ({}):", col.name, modes.join(", "));
        for (scope, list) in groups {
            let _ = writeln!(out, "  [{scope}] {}", factor(&list));
        }
    }
    out
}

/// Slash names written with their shared parts once: `color/bg/{canvas, surface}`,
/// `type/{body, ui}/size` (each name joins the group of the one part it varies in that the most
/// names share; a name alone is written whole). A description follows its name in parentheses.
pub fn factor(items: &[(String, String)]) -> String {
    let split: Vec<Vec<&str>> = items.iter().map(|(n, _)| n.split('/').collect()).collect();
    let key = |segs: &[&str], p: usize| {
        let mut k: Vec<&str> = segs.to_vec();
        k[p] = "{}";
        k.join("/")
    };
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for segs in &split {
        for p in 0..segs.len() {
            *counts.entry(key(segs, p)).or_default() += 1;
        }
    }
    // Each name's group: the key most names share (later parts win ties).
    let mut groups: Vec<(String, Vec<String>)> = vec![];
    for (segs, (_, desc)) in split.iter().zip(items) {
        let p = (0..segs.len()).rev().max_by_key(|p| counts[&key(segs, *p)]).unwrap_or(0);
        let k = if segs.len() > 1 && counts[&key(segs, p)] > 1 { key(segs, p) } else { segs.join("/") };
        let part = if k.contains("{}") { segs[p] } else { "" };
        let item = if desc.is_empty() { part.to_string() } else { format!("{part} ({desc})") };
        match groups.iter_mut().find(|(g, _)| *g == k) {
            Some((_, list)) => list.push(item),
            None => groups.push((k, vec![item])),
        }
    }
    groups
        .into_iter()
        .map(|(k, list)| {
            if !k.contains("{}") {
                return format!("{k}{}", list[0]);
            }
            let sep = if list.iter().any(|i| i.ends_with(')')) { "; " } else { ", " };
            k.replace("{}", &format!("{{{}}}", list.join(sep)))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// `frameFill shapeFill`, or the type for `allScopes` (`any color`).
fn scopes_text(scopes: &[VariableScope], t: VariableType) -> String {
    if scopes.contains(&VariableScope::AllScopes) {
        let ty = serde_json::to_value(t).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        return format!("any {ty}");
    }
    scopes
        .iter()
        .map(|s| serde_json::to_value(s).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Styles by type: text styles with what they set, the others by name.
fn styles_text(doc: &Doc) -> String {
    let Some(defs) = doc.definitions() else { return String::new() };
    let mut by_type: BTreeMap<u8, (&str, Vec<String>)> = BTreeMap::new();
    let mut stack: Vec<NodeId> = doc.children(defs).iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        let Some(n) = doc.get(id) else { continue };
        match (n.kind, n.style.as_deref()) {
            (NodeKind::Style, Some(s)) => {
                let (rank, word) = match s.style_type {
                    StyleType::Text => (0, "text"),
                    StyleType::Fill => (1, "fill"),
                    StyleType::Effect => (2, "effect"),
                    StyleType::Grid => (3, "grid"),
                };
                let item = match &s.text {
                    Some(t) => format!("{} ({} {}/{})", n.name, t.font_family, num(t.font_size), t.font_weight),
                    None => n.name.clone(),
                };
                by_type.entry(rank).or_insert((word, vec![])).1.push(item);
            }
            (NodeKind::VariableCollection, _) => {}
            _ => stack.extend(doc.children(id).iter().rev().copied()),
        }
    }
    if by_type.is_empty() {
        return String::new();
    }
    let mut out = String::from("Styles:\n");
    for (_, (word, list)) in by_type {
        let _ = writeln!(out, "  {word}: {}", list.join(", "));
    }
    out
}

fn num(v: f64) -> String {
    let r = (v * 100.0).round() / 100.0;
    if r.fract() == 0.0 { format!("{}", r as i64) } else { format!("{r}") }
}

/// The tests' conservative token estimate of `text` for prompt budgets: 3.5 bytes per token.
#[cfg(test)]
pub(crate) fn approx_tokens(text: &str) -> usize {
    (text.len() * 2).div_ceil(7)
}

// --- The outline's design-system attributes ----------------------------------------------------

/// `attrs` (a layer's outline attributes) split into `key=value` / bare tokens, quotes kept.
pub fn split_attrs(attrs: &str) -> Vec<&str> {
    let b = attrs.as_bytes();
    let (mut out, mut start, mut quoted, mut i) = (vec![], None, false, 0);
    while i < b.len() {
        match b[i] {
            b'\\' if quoted => i += 1,
            b'"' => quoted = !quoted,
            b' ' if !quoted => {
                if let Some(s) = start.take() {
                    out.push(&attrs[s..i]);
                }
            }
            _ if start.is_none() => start = Some(i),
            _ => {}
        }
        i += 1;
    }
    if let Some(s) = start {
        out.push(&attrs[s..]);
    }
    out
}

/// The key of an attribute token (`fill` of `fill="#FFF"`, `hidden`).
pub fn attr_key(token: &str) -> &str {
    token.split_once('=').map_or(token, |(k, _)| k)
}

/// A variable's or style's name, by id (the id itself if it is gone).
fn name_of(doc: &Doc, id: NodeId) -> String {
    doc.get(id).map_or_else(|| id.to_string(), |n| n.name.clone())
}

/// Text style fields (written by the outline as these attributes).
const TEXT_STYLE_ATTRS: &[&str] = &[
    "font",
    "size",
    "weight",
    "italic",
    "lineHeight",
    "letterSpacing",
    "paragraphSpacing",
    "paragraphIndent",
    "case",
    "decoration",
    "features",
    "variations",
    "verticalTrim",
];
const EFFECT_ATTRS: &[&str] = &["shadow", "innerShadow", "blur", "bgBlur"];

const GAPS: [(vangogh_lint::Prop, &str, &str); 4] = [
    (vangogh_lint::Prop::Gap, "autoLayout.gap", "gap"),
    (vangogh_lint::Prop::CrossGap, "autoLayout.crossGap", "crossGap"),
    (vangogh_lint::Prop::GridColumnGap, "autoLayout.grid.columnGap", "columnGap"),
    (vangogh_lint::Prop::GridRowGap, "autoLayout.grid.rowGap", "rowGap"),
];

pub(crate) fn inactive_gap(n: &vangogh_schema::Node, path: &str) -> bool {
    GAPS.iter().any(|(prop, key, _)| path == *key && prop.spacing_value(n).is_none())
}

/// A layer's outline attributes with its design system showing: bound values as
/// `fill="{color/bg/surface}"` (a colour, a number, a padding side), styles by name instead of
/// the values they set (`style="text/body"` for text, `fillStyle`, `strokeStyle`, `effectStyle`,
/// `gridStyle`).
pub fn rewrite(doc: &Doc, n: &vangogh_schema::Node, attrs: &str) -> String {
    let bound = n.bound_variables.as_ref();
    let styles = n.styles.as_deref();
    if bound.is_none_or(BTreeMap::is_empty) && styles.is_none_or(vangogh_schema::StyleRefs::is_empty) {
        return attrs.to_string();
    }
    let var = |path: &str| bound.and_then(|b| b.get(path)).map(|id| format!("\"{{{}}}\"", name_of(doc, *id)));
    // Attribute → its new value (None: dropped); styles added at the end.
    let mut set: Vec<(&str, Option<String>)> = vec![];
    let mut added: Vec<String> = vec![];
    let solid_one = |paints: &[vangogh_schema::Paint]| matches!(paints, [p @ vangogh_schema::Paint::Solid { .. }] if (p.opacity() - 1.0).abs() < 1e-9);
    match styles.and_then(|s| s.fill) {
        Some(s) => {
            set.push(("fill", None));
            added.push(format!("fillStyle={}", quote(&name_of(doc, s))));
        }
        None if solid_one(&n.fills) => {
            if let Some(v) = var("fills.0.color") {
                set.push(("fill", Some(v)));
            }
        }
        None => {}
    }
    match styles.and_then(|s| s.stroke) {
        Some(s) => {
            set.push(("stroke", None));
            added.push(format!("strokeStyle={}", quote(&name_of(doc, s))));
        }
        None if solid_one(&n.strokes) => {
            if let Some(v) = var("strokes.0.color") {
                set.push(("stroke", Some(v)));
            }
        }
        None => {}
    }
    if let Some(s) = styles.and_then(|s| s.text) {
        set.extend(TEXT_STYLE_ATTRS.iter().map(|a| (*a, None)));
        added.push(format!("style={}", quote(&name_of(doc, s))));
    } else {
        for (path, attr) in [
            ("text.fontFamily", "font"),
            ("text.fontSize", "size"),
            ("text.fontWeight", "weight"),
            ("text.lineHeight", "lineHeight"),
            ("text.letterSpacing", "letterSpacing"),
            ("text.paragraphSpacing", "paragraphSpacing"),
            ("text.paragraphIndent", "paragraphIndent"),
        ] {
            if let Some(v) = var(path) {
                set.push((attr, Some(v)));
            }
        }
    }
    if let Some(s) = styles.and_then(|s| s.effect) {
        set.extend(EFFECT_ATTRS.iter().map(|a| (*a, None)));
        added.push(format!("effectStyle={}", quote(&name_of(doc, s))));
    }
    if let Some(s) = styles.and_then(|s| s.grid) {
        set.push(("layoutGrid", None));
        added.push(format!("gridStyle={}", quote(&name_of(doc, s))));
    }
    for (path, attr) in [
        ("strokeWeight", "strokeWeight"),
        ("cornerRadius", "radius"),
        ("opacity", "opacity"),
        ("size.w", "w"),
        ("size.h", "h"),
    ]
    .into_iter()
    .chain(GAPS.iter().filter(|(prop, _, _)| prop.spacing_value(n).is_some()).map(|(_, path, attr)| (*path, *attr)))
    {
        if let Some(v) = var(path) {
            set.push((attr, Some(v)));
        }
    }
    if let Some(al) = n.auto_layout.as_ref()
        && ["top", "right", "bottom", "left"].iter().any(|s| var(&format!("autoLayout.padding.{s}")).is_some())
    {
        let p = &al.padding;
        let side = |s: &str, v: f64| {
            bound
                .and_then(|b| b.get(&format!("autoLayout.padding.{s}")))
                .map_or_else(|| num(v), |id| format!("{{{}}}", name_of(doc, *id)))
        };
        let (t, r, b, l) = (side("top", p.top), side("right", p.right), side("bottom", p.bottom), side("left", p.left));
        let text = if t == r && t == b && t == l {
            t
        } else if t == b && l == r {
            format!("{t} {r}")
        } else if l == r {
            format!("{t} {r} {b}")
        } else {
            format!("{t} {r} {b} {l}")
        };
        set.push(("padding", Some(quote(&text))));
    }
    let mut out: Vec<String> = vec![];
    let mut seen: Vec<&str> = vec![];
    for tok in split_attrs(attrs) {
        let k = attr_key(tok);
        seen.push(k);
        match set.iter().find(|(a, _)| *a == k) {
            Some((_, None)) => {}
            Some((_, Some(v))) => out.push(format!("{k}={v}")),
            None => out.push(tok.to_string()),
        }
    }
    // A bound value the outline doesn't write by default (a zero gap, an unset padding).
    for (k, v) in &set {
        if let Some(v) = v
            && !seen.contains(k)
        {
            out.push(format!("{k}={v}"));
        }
    }
    out.extend(added);
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A large imported token set doesn't flood every prompt: the digest stops at its cap, at a
    /// line end, and says how much it left out (L6).
    #[test]
    fn the_digest_is_capped_at_a_line_end() {
        let short = "Styles:\n  text: body\n".to_string();
        assert_eq!(capped(short.clone()), short);
        let lines: Vec<String> = (0..5000).map(|i| format!("  color/brand/shade-{i} — a brand colour é\n")).collect();
        let out = capped(lines.concat());
        assert!(out.len() < MAX_DIGEST_CHARS + 300, "{}", out.len());
        let (kept, tail) = out.rsplit_once("(… ").unwrap();
        assert!(kept.ends_with('\n') && kept.lines().all(|l| l.starts_with("  color/brand/shade-")));
        let listed = kept.lines().count();
        assert!(tail.starts_with(&format!("{} more lines", 5000 - listed)), "{tail}");
    }

    #[test]
    fn attribute_names_drop_spaces_and_symbols() {
        assert_eq!(attr_name("Leading icon"), "LeadingIcon");
        assert_eq!(attr_name("Leading icon ▸"), "LeadingIcon");
        assert_eq!(attr_name("Hold to confirm"), "HoldToConfirm");
        assert_eq!(attr_name("size"), "size");
        assert_eq!(attr_name("▸"), "");
    }

    use serde_json::{Value, json};
    use vangogh_commands::Registry;
    use vangogh_doc::{Actor, IdGen};

    fn run(doc: &mut Doc, command: &str, args: Value) -> Vec<NodeId> {
        let mut ids = IdGen::for_session(1, doc);
        let (_, sel) = Registry::standard()
            .exec(doc, &mut ids, Actor::System, command, args)
            .unwrap_or_else(|e| panic!("{command}: {}", e.message));
        sel.unwrap_or_default()
    }

    /// A small system: a colour variable, a text style, a Button main (bound fill, a Label text
    /// property, a slot) and an instance that sets its label and overrides its label's colour.
    fn small() -> (Doc, NodeId, NodeId) {
        let mut doc = Doc::new_with_page("Page 1");
        let col = run(&mut doc, "variable.createCollection", json!({ "name": "Theme", "modes": ["Light", "Dark"] }))[0];
        let accent = run(
            &mut doc,
            "variable.create",
            json!({ "collection": col, "name": "color/bg/accent", "type": "color", "value": "#1473E6", "description": "Primary actions" }),
        )[0];
        run(&mut doc, "variable.setScopes", json!({ "ids": [accent], "scopes": ["frameFill"] }));
        let screen = run(&mut doc, "markup.apply", json!({ "markup": "<Screen name=\"Home\" device=\"phone\"/>" }))[0];
        let frame = run(
            &mut doc,
            "markup.apply",
            json!({ "markup": "<Frame name=\"Button\" x=0 y=900 w=120 h=40 fill=\"#000000\" radius=8><Text name=\"Label\" x=12 y=10 fill=\"#FFFFFF\">Save</Text><Frame name=\"Extra\" x=80 y=8 w=24 h=24/></Frame>" }),
        )[0];
        run(&mut doc, "variable.bind", json!({ "ids": [frame], "path": "fills.0.color", "variable": accent }));
        let main = run(&mut doc, "component.create", json!({ "ids": [frame] }))[0];
        run(&mut doc, "component.setDescription", json!({ "id": main, "description": "Actions." }));
        run(
            &mut doc,
            "component.addProperty",
            json!({ "id": main, "name": "Label", "type": "text", "defaultValue": "Save" }),
        );
        let label = doc.children(main)[0];
        run(&mut doc, "component.bindProperty", json!({ "layer": label, "field": "characters", "key": "Label" }));
        let extra = doc.children(main)[1];
        run(&mut doc, "component.convertToSlot", json!({ "ids": [extra], "name": "Extra" }));
        let inst =
            run(&mut doc, "instance.create", json!({ "component": main, "parent": screen, "x": 24, "y": 100 }))[0];
        run(&mut doc, "instance.setProperties", json!({ "id": inst, "properties": { "Label": "Sign in" } }));
        let copy = doc.children(inst)[0];
        run(&mut doc, "node.setFill", json!({ "ids": [copy], "color": "#FFEEDD" }));
        (doc, screen, inst)
    }

    #[test]
    fn outlines_and_review_follow_active_gaps_across_mode_switches() {
        let mut doc = Doc::new_with_page("Page 1");
        let gutter =
            run(&mut doc, "variable.create", json!({"type":"float","value":13,"name":"gutter","scopes":["gap"]}))[0];
        let initial = doc.clone();
        let mark = r#"<Frame w=300 h=240 layout="horizontal" gap="{gutter}"/>"#;
        let id = run(&mut doc, "markup.apply", json!({"markup":mark}))[0];
        let inspect = |d: &Doc| {
            let outline = crate::outline::outline(d, id, None);
            let facts = crate::verify::evidence::collect(d, &[id], Some((&initial, &[id])));
            (outline, facts.into_iter().map(|f| f.text).collect::<Vec<_>>().join(" / "))
        };
        run(&mut doc, "autoLayout.set", json!({"ids":[id],"mode":"grid","columnGap":16,"rowGap":7}));
        let (outline, evidence) = inspect(&doc);
        assert!(!outline.contains("{gutter}") && !evidence.contains("gutter"), "{outline} {evidence}");
        assert!(
            evidence.contains("Raw autoLayout.grid.columnGap") && evidence.contains("Raw autoLayout.grid.rowGap"),
            "{evidence}"
        );
        run(&mut doc, "markup.apply", json!({"markup":format!(r#"<Frame id="{id}" gap="{{gutter}}" rowGap=17/>"#)}));
        let (outline, evidence) = inspect(&doc);
        assert!(outline.contains(r#"columnGap="{gutter}" rowGap=17"#), "{outline}");
        assert!(
            evidence.contains("gutter")
                && evidence.contains("Raw autoLayout.grid.rowGap")
                && !evidence.contains("columnGap"),
            "{evidence}"
        );
        run(&mut doc, "autoLayout.set", json!({"ids":[id],"mode":"vertical","mainAlign":"spaceBetween"}));
        let (outline, evidence) = inspect(&doc);
        assert!(
            outline.contains(r#"gap="auto""#) && !outline.contains("gutter") && !evidence.contains("gutter"),
            "{outline} {evidence}"
        );
        run(&mut doc, "autoLayout.set", json!({"ids":[id],"wrap":true,"crossGap":19}));
        run(&mut doc, "variable.setValue", json!({"id":gutter,"value":23}));
        let (outline, evidence) = inspect(&doc);
        assert!(outline.contains(r#"gap="{gutter}""#) && outline.contains(r#"mainAlign="spaceBetween""#), "{outline}");
        assert!(
            evidence.contains("gutter · 23")
                && evidence.contains("Raw autoLayout.crossGap")
                && !evidence.contains("rowGap"),
            "{evidence}"
        );
    }

    #[test]
    fn instances_outline_compactly_and_bindings_by_name() {
        let (doc, screen, inst) = small();
        let o = crate::outline::outline(&doc, screen, None);
        let line = o.lines().find(|l| l.contains("<Instance")).unwrap();
        assert!(
            line.contains(&format!(
                "id=\"{inst}\" name=\"Button\" component=\"Button\" Label=\"Sign in\" x=24 y=100 w=120 h=40"
            )),
            "{o}"
        );
        assert!(!line.contains("fill="), "the instance's own fill is its main's: {o}");
        // Inside: only the overridden layer, with only what it overrides, and the slot.
        let label = o.lines().find(|l| l.contains("name=\"Label\"")).unwrap();
        assert!(label.trim_start().starts_with("<Text") && label.contains("fill=\"#FFEEDD\""), "{o}");
        assert!(!label.contains(" x=") && !label.contains("size="), "{label}");
        assert!(o.contains("name=\"Extra\" slot/>"), "{o}");
        assert_eq!(o.lines().count(), 6, "{o}");

        // The page outline shows the main collapsed, its fill by variable name.
        let page = crate::outline::outline(&doc, doc.pages()[0], None);
        let main = page.lines().find(|l| l.contains("<Component")).unwrap();
        assert!(
            main.contains("fill=\"{color/bg/accent}\"") && main.contains("main component; get_outline it"),
            "{page}"
        );
        // Read on its own, the main is all there.
        let id: NodeId = main.split('"').nth(1).unwrap().parse().unwrap();
        assert!(crate::outline::outline(&doc, id, None).contains("name=\"Label\""));
    }

    #[test]
    fn the_digest_lists_components_variables_and_styles() {
        let (doc, _, _) = small();
        let d = digest(&doc, None).unwrap();
        assert!(d.starts_with(&format!("\n\n{GUIDE}<design-system>\n")), "{d}");
        assert!(d.contains("- Button 1:10: Actions. Extra=slot Label=\"Save\"\n"), "{d}");
        assert!(d.contains("Theme (Light*, Dark):\n  [frameFill] color/bg/accent (Primary actions)\n"), "{d}");
        // Under a read policy that excludes the main: variables only.
        let screen = doc.pages()[0];
        let home = doc.children(screen)[0];
        let scoped = digest(&doc, Some(&[home])).unwrap();
        assert!(!scoped.contains("Components") && scoped.contains("color/bg/accent"), "{scoped}");
        // Nothing to say: no digest.
        assert_eq!(digest(&Doc::new_with_page("P"), None), None);
    }

    #[test]
    fn factoring_writes_shared_parts_once() {
        let items = |v: &[&str]| v.iter().map(|n| (n.to_string(), String::new())).collect::<Vec<_>>();
        assert_eq!(
            factor(&items(&[
                "type/body/size",
                "type/ui/size",
                "space/x",
                "space/inset/sm",
                "space/inset/md",
                "radius"
            ])),
            "type/{body, ui}/size, space/x, space/inset/{sm, md}, radius"
        );
        let described =
            vec![("color/a".to_string(), "one".to_string()), ("color/b".to_string(), "two, too".to_string())];
        assert_eq!(factor(&described), "color/{a (one); b (two, too)}");
    }

    /// `items` of a factored list (see [`factor`]) written out: `type/{body, ui}/size, radius` →
    /// `type/body/size`, `type/ui/size`, `radius`; descriptions (in parentheses) dropped.
    fn unfactor(list: &str) -> Vec<String> {
        // Split at `sep` outside braces and parentheses.
        fn split<'a>(s: &'a str, sep: &str) -> Vec<&'a str> {
            let (mut out, mut depth, mut start) = (vec![], 0i32, 0);
            for (i, c) in s.char_indices() {
                match c {
                    '{' | '(' => depth += 1,
                    '}' | ')' => depth -= 1,
                    _ if depth == 0 && s[i..].starts_with(sep) => {
                        out.push(&s[start..i]);
                        start = i + sep.len();
                    }
                    _ => {}
                }
            }
            out.push(&s[start..]);
            out
        }
        let bare = |item: &str| item.split(" (").next().unwrap().trim().to_string();
        let mut out = vec![];
        for group in split(list, ", ") {
            let Some(open) = group.find('{') else {
                out.push(bare(group));
                continue;
            };
            let close = group.rfind('}').unwrap();
            let inner = &group[open + 1..close];
            let sep = if inner.contains("; ") { "; " } else { ", " };
            for part in split(inner, sep) {
                out.push(format!("{}{}{}", &group[..open], bare(part), &group[close + 1..]));
            }
        }
        out
    }

    /// 5.11: the digest teaches exactly what markup reads. On the reference system, every example
    /// of the guide, every component with each of its properties written as the digest lists them
    /// (each variant value, each swap offered, the defaults), every variable by the attribute its
    /// scopes name and every style apply in markup — read back from the digest's own text.
    #[test]
    fn every_example_in_the_digest_is_markup_that_applies() {
        let doc = crate::reference_ds::reference_ds().unwrap();
        let d = digest(&doc, None).unwrap();
        let page = doc.pages()[0];
        let apply = |markup: &str| -> Vec<NodeId> {
            let mut doc = doc.clone();
            let mut ids = IdGen::for_session(1, &doc);
            let (_, sel) = Registry::standard()
                .exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({ "markup": markup, "parent": page }))
                .unwrap_or_else(|e| panic!("{}\n{markup}", e.message));
            let made = sel.unwrap_or_default();
            assert!(!made.is_empty(), "{markup}");
            made
        };

        // The guide: its elements, and its attribute examples on a frame or (styles) a text.
        let guide = GUIDE;
        let mut frame_attrs = vec![];
        for (i, _) in guide.match_indices('<').filter(|(i, _)| guide[i + 1..].starts_with(char::is_uppercase)) {
            let tag: String = guide[i..].chars().take_while(|c| *c != '>').chain(['>']).collect();
            let tag = tag.replace("id=\"4:2\" ", "");
            let el = if tag.ends_with("/>") { tag } else { format!("{tag}x</{}>", &tag[1..tag.find(' ').unwrap()]) };
            apply(&el);
        }
        for (i, _) in guide.match_indices("=\"{") {
            let start = guide[..i].rfind([' ', '(']).unwrap() + 1;
            let end = i + guide[i + 2..].find('"').unwrap() + 3;
            frame_attrs.push(guide[start..end].to_string());
        }
        assert!(frame_attrs.len() >= 3, "{frame_attrs:?}");
        apply(&format!("<Frame layout=\"vertical\" {}/>", frame_attrs.join(" ")));
        let effect = guide.split_whitespace().find(|w| w.starts_with("effectStyle=")).unwrap();
        apply(&format!("<Frame w=10 h=10 {effect}/>"));

        // Components: `- Name id: description Attr=… …` — the properties are the line's tail,
        // parsed from the end (descriptions are free text).
        let block = &d[d.find("<design-system>").unwrap()..];
        let mut instances = 0;
        for id in mains(&doc, None) {
            if owner(&doc, id) != id {
                continue;
            }
            let name = &doc.get(id).unwrap().name;
            let line = block.lines().find(|l| l.starts_with(&format!("- {name} {id}"))).unwrap();
            let mut els = vec![format!("<Instance component=\"{name}\"/>")];
            for p in props(&doc, id) {
                let text = prop_text(&doc, &p);
                assert!(line.contains(&format!(" {text}")), "{line} lacks {text}");
                let (attr, value) = text.split_once('=').unwrap();
                let attr = attr.split('(').next().unwrap();
                let values: Vec<String> = if let Some(list) = value.strip_prefix("swap(") {
                    list.trim_end_matches(')').split('|').map(|c| format!("\"{c}\"")).collect()
                } else if value == "slot" {
                    continue;
                } else if value.starts_with('"') {
                    vec![value.to_string()]
                } else {
                    value.split('|').map(|v| format!("\"{}\"", v.trim_end_matches('*'))).collect()
                };
                for v in values {
                    els.push(format!("<Instance component=\"{name}\" {attr}={v}/>"));
                }
            }
            instances += els.len();
            let made = apply(&format!("<Frame layout=\"vertical\">{}</Frame>", els.concat()));
            assert_eq!(made.len(), 1);
        }
        assert!(instances > 200, "{instances}");

        // Variables: `  [scopes] names`, each bound through the attribute its scopes name.
        let mut bound = 0;
        for line in block.lines().filter(|l| l.starts_with("  [")) {
            let (scopes, list) = line[3..].split_once("] ").unwrap();
            let el = |n: &str| -> Option<String> {
                let v = format!("\"{{{n}}}\"");
                Some(match scopes.split(' ').next().unwrap() {
                    "frameFill" => format!("<Frame w=10 h=10 fill={v}/>"),
                    "shapeFill" => format!("<Rect w=10 h=10 fill={v}/>"),
                    "textFill" => format!("<Text fill={v}>x</Text>"),
                    "strokeColor" => format!("<Frame w=10 h=10 stroke={v}/>"),
                    "fontFamily" => format!("<Text font={v}>x</Text>"),
                    "fontSize" => format!("<Text size={v}>x</Text>"),
                    "lineHeight" => format!("<Text lineHeight={v}>x</Text>"),
                    "fontWeight" => format!("<Text weight={v}>x</Text>"),
                    "letterSpacing" => format!("<Text letterSpacing={v}>x</Text>"),
                    "gap" => format!("<Frame layout=\"horizontal\" gap={v} padding={v}/>"),
                    "widthHeight" => format!("<Frame w={v} h={v}/>"),
                    "cornerRadius" => format!("<Frame w=10 h=10 radius={v}/>"),
                    "strokeFloat" => format!("<Frame w=10 h=10 stroke=\"#000000\" strokeWeight={v}/>"),
                    // Effect colours are set through effect styles (markup has no effect binding).
                    "effectColor" => return None,
                    s => panic!("no markup attribute binds a [{s}] variable"),
                })
            };
            let mut els = String::new();
            for n in unfactor(list) {
                vangogh_commands::ds_names::find_variable(&doc, &n).unwrap_or_else(|e| panic!("{n}: {}", e.message));
                if let Some(el) = el(&n) {
                    els.push_str(&el);
                    bound += 1;
                }
            }
            if !els.is_empty() {
                apply(&format!("<Frame>{els}</Frame>"));
            }
        }
        assert!(bound > 100, "{bound}");

        // Styles: `  text: name (font size/weight), …` and `  effect: name, …`.
        for line in block.lines().filter(|l| l.starts_with("  ") && !l.starts_with("  [")) {
            let (kind, list) = line.trim_start().split_once(": ").unwrap();
            let els: String = unfactor(list)
                .iter()
                .map(|n| match kind {
                    "text" => format!("<Text style=\"{n}\">x</Text>"),
                    "effect" => format!("<Frame w=10 h=10 effectStyle=\"{n}\"/>"),
                    "fill" => format!("<Frame w=10 h=10 fillStyle=\"{n}\"/>"),
                    "grid" => format!("<Frame w=10 h=10 gridStyle=\"{n}\"/>"),
                    k => panic!("{k} styles"),
                })
                .collect();
            apply(&format!("<Frame>{els}</Frame>"));
        }
    }

    #[test]
    fn the_reference_digest_fits_its_budget() {
        let doc = crate::reference_ds::reference_ds().unwrap();
        let d = digest(&doc, None).unwrap();
        eprintln!("{d}\n{} chars ≈ {} tokens", d.len(), approx_tokens(&d));
        // The full reference system (fixtures/ds/reference-ds.vangogh: 34 components with their
        // descriptions, 330 variables, 17 styles) is ≈ 4.2k tokens.
        assert!(approx_tokens(&d) <= 4500, "{} tokens", approx_tokens(&d));
    }
}
