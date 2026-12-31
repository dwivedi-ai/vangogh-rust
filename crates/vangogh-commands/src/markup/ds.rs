//! The design system in markup (P5 5.11), as the outline writes it:
//!
//! - **bindings**: `fill="{color/action/primary}"` binds a variable by name (or id; a name several
//!   collections share is written `Collection/name`). Bindable attributes: fill, stroke (one
//!   solid paint), font, size, weight, lineHeight, letterSpacing, paragraphSpacing,
//!   paragraphIndent, strokeWeight, radius, opacity, w, h, gap, crossGap, columnGap, rowGap, and each side of padding
//!   (`padding="{space/4} {space/6}"`);
//! - **styles**: `style="Body"` (text), `fillStyle`, `strokeStyle`, `effectStyle`, `gridStyle`;
//! - **instances**: `<Instance component="Button" variant="primary" Label="Save"/>` — the
//!   component by label (`Button`, `Icon[Glyph=plus]`, or an id), its properties as attributes
//!   (the property's name without spaces: `Leading icon` → `LeadingIcon`; variant properties
//!   pick the variant).
//!
//! [`prepare`] runs over the parsed markup before anything is built: it takes these attributes
//! out of each element into [`Ds`] (names checked against the file, errors at their position)
//! and leaves a plain value in place of each bound one — the layer's current value when it
//! exists (so an echoed outline changes nothing), else the variable's value — which the building
//! code reads like any attribute. The links and bindings then go onto the layer with the checks
//! `style.apply` and `variable.bind` make ([`super::Builder`]).

use super::{Element, Pos, Value, err};
use crate::CommandError;
use crate::ds_names::{find_style, find_variable};
use vangogh_doc::Doc;
use vangogh_schema::{NodeId, StyleType, VariableType, VariableValue};

/// What an element says about the design system.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Ds {
    /// Bound properties: (binding path, variable).
    pub bindings: Vec<(String, NodeId)>,
    /// Style links: (slot, style).
    pub links: Vec<(&'static str, NodeId)>,
    /// `<Instance>`: its property attributes (attribute name, value, position).
    pub props: Vec<(String, Value, Pos)>,
}

impl Element {
    /// Lower the gap shorthand against the final mode, including when an
    /// instance inherits it. A separately named axis always takes precedence.
    pub(super) fn bindings(&self, n: &vangogh_schema::Node) -> std::borrow::Cow<'_, [(String, NodeId)]> {
        let mut bindings = std::borrow::Cow::Borrowed(self.ds.bindings.as_slice());
        if n.auto_layout.as_ref().is_some_and(|a| a.mode == vangogh_schema::LayoutMode::Grid)
            && let Some(i) = bindings.iter().position(|(path, _)| path == "autoLayout.gap")
        {
            let attrs = super::Attrs { el: self };
            let (_, id) = bindings.to_mut().remove(i);
            for axis in ["columnGap", "rowGap"] {
                if !attrs.has(axis) {
                    bindings.to_mut().push((format!("autoLayout.grid.{axis}"), id));
                }
            }
        }
        bindings
    }
}

/// Attribute → the property path a `{variable}` value binds.
const BINDABLE: &[(&str, &str)] = &[
    ("fill", "fills.0.color"),
    ("stroke", "strokes.0.color"),
    ("font", "text.fontFamily"),
    ("size", "text.fontSize"),
    ("weight", "text.fontWeight"),
    ("lineHeight", "text.lineHeight"),
    ("letterSpacing", "text.letterSpacing"),
    ("paragraphSpacing", "text.paragraphSpacing"),
    ("paragraphIndent", "text.paragraphIndent"),
    ("strokeWeight", "strokeWeight"),
    ("radius", "cornerRadius"),
    ("opacity", "opacity"),
    ("w", "size.w"),
    ("h", "size.h"),
    ("gap", "autoLayout.gap"),
    ("crossGap", "autoLayout.crossGap"),
    ("columnGap", "autoLayout.grid.columnGap"),
    ("rowGap", "autoLayout.grid.rowGap"),
];

/// Style attribute → (slot, the style type it takes).
const STYLE_ATTRS: &[(&str, &str, StyleType)] = &[
    ("style", "text", StyleType::Text),
    ("fillStyle", "fill", StyleType::Fill),
    ("strokeStyle", "stroke", StyleType::Fill),
    ("effectStyle", "effect", StyleType::Effect),
    ("gridStyle", "grid", StyleType::Grid),
];

/// Attributes an `<Instance>` takes besides its properties.
fn instance_attr(name: &str) -> bool {
    super::COMMON.contains(&name)
        || crate::layout_markup::ITEM_ATTRS.contains(&name)
        || crate::layout_markup::FRAME_ATTRS.contains(&name)
        || matches!(name, "component" | "clip" | "smoothing" | "layoutGrid" | "parent")
}

/// `{name}` → `name`.
fn braced(s: &str) -> Option<&str> {
    s.trim().strip_prefix('{')?.strip_suffix('}').map(str::trim).filter(|n| !n.is_empty() && !n.contains(['{', '}']))
}

/// Take the design-system attributes out of `els` (and their children) into each one's `ds`;
/// `at` is where new layers go (the variables' modes there give their placeholder values).
pub(super) fn prepare(doc: &Doc, els: &mut [Element], at: NodeId) -> Result<(), CommandError> {
    for el in els {
        let existing = el
            .attrs
            .iter()
            .find(|(n, ..)| n == "id")
            .and_then(|(_, v, _)| match v {
                Value::Str(s) => s.parse::<NodeId>().ok(),
                _ => None,
            })
            .filter(|id| doc.get(*id).is_some());
        let current = existing.and_then(|id| doc.get(id)).map(|n| serde_json::to_value(n).expect("nodes serialize"));
        let mut ds = Ds::default();
        let mut kept = Vec::with_capacity(el.attrs.len());
        for (name, value, pos) in std::mem::take(&mut el.attrs) {
            if let Some((_, slot, t)) = STYLE_ATTRS.iter().find(|(a, ..)| *a == name) {
                let Value::Str(s) = &value else { return Err(err(pos, format!("{name} is a style's name"))) };
                ds.links.push((slot, find_style(doc, s, *t).map_err(|e| err(pos, e.message))?));
                continue;
            }
            if el.tag == "Instance" && !instance_attr(&name) {
                ds.props.push((name, value, pos));
                continue;
            }
            let Value::Str(s) = &value else {
                kept.push((name, value, pos));
                continue;
            };
            if name == "padding" && s.contains('{') {
                let text = padding(doc, s, pos, current.as_ref(), at, &mut ds)?;
                kept.push((name, Value::Str(text), pos));
                continue;
            }
            let (Some(var), Some((_, path))) = (braced(s), BINDABLE.iter().find(|(a, _)| *a == name)) else {
                kept.push((name, value, pos));
                continue;
            };
            let var = find_variable(doc, var).map_err(|e| err(pos, e.message))?;
            check_type(doc, &name, var, pos)?;
            ds.bindings.push((path.to_string(), var));
            let have = current.as_ref().and_then(|c| vangogh_doc::path::lookup(c, path));
            let literal = match have.filter(|v| !v.is_null()) {
                Some(v) => json_literal(v),
                None => doc.resolve_variable(var, at).as_ref().and_then(value_literal),
            }
            .ok_or_else(|| err(pos, format!("{s} has no value to show here")))?;
            kept.push((name, literal, pos));
        }
        el.attrs = kept;
        el.ds = ds;
        prepare(doc, &mut el.children, existing.unwrap_or(at))?;
    }
    Ok(())
}

/// `padding` with `{variable}` sides (CSS shorthand: top, right, bottom, left): the sides' bindings
/// into `ds`, the shorthand with plain numbers in their place.
fn padding(
    doc: &Doc,
    s: &str,
    pos: Pos,
    current: Option<&serde_json::Value>,
    at: NodeId,
    ds: &mut Ds,
) -> Result<String, CommandError> {
    let tokens: Vec<&str> = s.split_whitespace().collect();
    if tokens.is_empty() || tokens.len() > 4 {
        return Err(err(pos, "padding is \"16\", \"12 24\", \"8 16 12\" or \"8 16 12 16\" (px or {variable})"));
    }
    // Which token each side takes.
    let of = |side: usize| match (tokens.len(), side) {
        (1, _) => 0,
        (2, s) => s % 2,
        (3, 3) => 1,
        (3, s) => s,
        (_, s) => s,
    };
    let mut out = vec![];
    for (side, name) in ["top", "right", "bottom", "left"].iter().enumerate() {
        let token = tokens[of(side)];
        let Some(var) = braced(token) else {
            out.push(token.to_string());
            continue;
        };
        let var = find_variable(doc, var).map_err(|e| err(pos, e.message))?;
        check_type(doc, "padding", var, pos)?;
        let path = format!("autoLayout.padding.{name}");
        ds.bindings.push((path.clone(), var));
        let have = current.and_then(|c| vangogh_doc::path::lookup(c, &path)).and_then(serde_json::Value::as_f64);
        let v = match have {
            Some(v) => v,
            None => match doc.resolve_variable(var, at) {
                Some(VariableValue::Float(v)) => v,
                _ => return Err(err(pos, format!("{token} isn't a number variable with a value here"))),
            },
        };
        out.push(v.to_string());
    }
    Ok(out.join(" "))
}

/// That `var` is of the type attribute `attr` takes (a colour for fill and stroke, a string for
/// font, else a number).
fn check_type(doc: &Doc, attr: &str, var: NodeId, pos: Pos) -> Result<(), CommandError> {
    let want = match attr {
        "fill" | "stroke" => VariableType::Color,
        "font" => VariableType::String,
        _ => VariableType::Float,
    };
    let v = doc.get(var).expect("found");
    let have = v.variable.as_ref().map(|d| d.resolved_type);
    if have == Some(want) {
        return Ok(());
    }
    let name = |t: Option<VariableType>| t.map_or("?", crate::variables::type_name);
    Err(err(pos, format!("{attr} takes a {} variable; {:?} is a {}", name(Some(want)), v.name, name(have))))
}

/// A stored value as the attribute that sets it: a colour as `#RRGGBB(AA)`, a number, a string.
fn json_literal(v: &serde_json::Value) -> Option<Value> {
    match v {
        serde_json::Value::Number(n) => n.as_f64().map(Value::Num),
        serde_json::Value::String(s) => Some(Value::Str(s.clone())),
        serde_json::Value::Object(_) => {
            // A colour, or a line height / letter spacing ({unit, value}).
            if let Ok(c) = serde_json::from_value::<vangogh_schema::Color>(v.clone()) {
                return Some(Value::Str(c.to_hex()));
            }
            serde_json::from_value::<vangogh_schema::TextLength>(v.clone()).ok().map(|l| Value::Str(l.to_string()))
        }
        _ => None,
    }
}

fn value_literal(v: &VariableValue) -> Option<Value> {
    match v {
        VariableValue::Color(c) => Some(Value::Str(c.to_hex())),
        VariableValue::Float(f) => Some(Value::Num(*f)),
        VariableValue::String(s) => Some(Value::Str(s.clone())),
        VariableValue::Boolean(_) | VariableValue::Alias(_) => None,
    }
}
