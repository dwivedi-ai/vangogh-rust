//! A document's design tokens: its variables, and the styles that have a token form, as a
//! `vangogh_tokens::TokenSet` — which `vangogh-tokens` writes as DTCG, Figma REST variables JSON, CSS,
//! Tailwind, SwiftUI or Compose (`vangogh_commands::token_export`), and through whose platform view
//! (`vangogh_tokens::platform_view`) generated code names the tokens it uses (`vangogh-codegen`). The
//! inverse of `vangogh_commands::tokens`' import: importing the export gives the same collections,
//! modes, values, aliases, scopes, code syntax, descriptions and styles.
//!
//! **Token kinds.** vanGogh's variables have Figma's four types; a token file has richer kinds, which
//! the export reads from what each variable is for. A number scoped to sizes (`FONT_SIZE`, `GAP`,
//! `CORNER_RADIUS`, …) is a `dimension` in px, one scoped to `FONT_WEIGHT` a `fontWeight`, and a
//! string scoped to `FONT_FAMILY` a `fontFamily`; the field of a typography or shadow style a
//! variable is bound to says the same. Aliases join kinds (an alias has its target's kind), so a
//! primitive that every scoped semantic token aliases takes their kind. A variable whose uses say
//! nothing takes the kind the rest of its group agrees on (DTCG's group `$type`); one whose uses
//! disagree, or with nothing to go on, stays a plain `number` / `string`.
//!
//! **Styles** (the `Styles` collection, one mode): a text style is a `typography` token, an effect
//! style of shadows a `shadow` token, a fill style of one solid paint a `color` token; a field
//! bound to a variable is an alias of it. What a token can't hold is listed in the warnings (grid
//! styles, gradient and image fills, blurs, and text style fields DTCG typography has no place
//! for).
//!

use std::collections::{BTreeMap, HashMap};
use vangogh_schema::{
    Color, Document, Effect, Node, NodeId, NodeKind, Paint, ROOT_ID, StyleData, StyleType, TextLength, VariableData,
    VariableScope, VariableType, VariableValue,
};
use vangogh_tokens as tk;

/// What [`export_token_set`] made.
#[derive(Debug, Clone)]
pub struct Exported {
    pub set: tk::TokenSet,
    /// What the set leaves out, and why (one line each, naming the style or field).
    pub warnings: Vec<String>,
}

/// The name of the collection that holds the exported styles (the reference DS's own name for it).
pub const STYLES_COLLECTION: &str = "Styles";
const STYLES_MODE: &str = "Value";

/// The document's variables (every collection, in order) and token-shaped styles as a token set.
/// The set is not validated here: `vangogh_tokens`' writers validate, and say what's wrong (two
/// variables in different collections with the same name, which a token file can't tell apart).
pub fn export_token_set(doc: &Document) -> Exported {
    let mut warnings = vec![];
    let defs = doc.nodes.values().find(|n| n.kind == NodeKind::Definitions && n.parent == Some(ROOT_ID));
    // The definitions and the collections' variables, by parent, in order.
    let mut children: HashMap<NodeId, Vec<&Node>> = HashMap::new();
    for n in doc.nodes.values() {
        let Some(p) = n.parent else { continue };
        let listed = Some(p) == defs.map(|d| d.id)
            || n.kind == NodeKind::Variable
                && doc.nodes.get(&p).is_some_and(|p| p.kind == NodeKind::VariableCollection);
        if listed {
            children.entry(p).or_default().push(n);
        }
    }
    for list in children.values_mut() {
        list.sort_by(|a, b| (&a.index, a.id).cmp(&(&b.index, b.id)));
    }
    let of_kind = |kind: NodeKind| -> Vec<&Node> {
        defs.and_then(|d| children.get(&d.id)).into_iter().flatten().copied().filter(|n| n.kind == kind).collect()
    };
    let collections = of_kind(NodeKind::VariableCollection);
    let styles = of_kind(NodeKind::Style);
    let variables: Vec<(&Node, &VariableData)> = collections
        .iter()
        .flat_map(|c| children.get(&c.id).into_iter().flatten().copied())
        .filter_map(|n| n.variable.as_deref().map(|v| (n, v)))
        .collect();
    let kinds = infer_kinds(&variables, &styles);
    let kind_of = |id: NodeId| kinds.get(&id).copied();

    let mut set = tk::TokenSet::default();
    for c in &collections {
        let Some(data) = c.variable_collection.as_deref() else { continue };
        let modes: Vec<tk::Mode> =
            data.modes.iter().map(|m| tk::Mode { id: m.mode_id.to_string(), name: m.name.clone() }).collect();
        let mut out = vec![];
        for (n, v) in variables.iter().filter(|(n, _)| n.parent == Some(c.id)) {
            let kind = kinds[&n.id];
            let values_by_mode = v
                .values_by_mode
                .iter()
                .map(|(mode, value)| {
                    let value = match value {
                        VariableValue::Alias(a) => tk::Value::Alias(a.id.to_string()),
                        literal => tk::Value::Literal(token_literal(literal, kind)),
                    };
                    (mode.to_string(), value)
                })
                .collect();
            out.push(tk::Variable {
                id: n.id.to_string(),
                name: n.name.clone(),
                kind,
                values_by_mode,
                scopes: figma_scopes(&v.scopes),
                code_syntax: [
                    (tk::Platform::Web, &v.code_syntax.web),
                    (tk::Platform::Ios, &v.code_syntax.ios),
                    (tk::Platform::Android, &v.code_syntax.android),
                ]
                .into_iter()
                .filter_map(|(p, s)| s.clone().map(|s| (p, s)))
                .collect(),
                description: v.description.clone(),
            });
        }
        set.collections.push(tk::Collection {
            id: c.id.to_string(),
            name: c.name.clone(),
            modes,
            default_mode: data.default_mode_id.to_string(),
            variables: out,
        });
    }

    let mut style_tokens = vec![];
    for s in &styles {
        let Some(data) = s.style.as_deref() else { continue };
        let bound = s.bound_variables.clone().unwrap_or_default();
        if let Some((kind, value)) = style_token(s, data, &bound, &kind_of, &mut warnings) {
            style_tokens.push(tk::Variable {
                id: s.id.to_string(),
                name: s.name.clone(),
                kind,
                values_by_mode: BTreeMap::from([(STYLES_MODE.to_string(), value)]),
                // A style is never offered where variables are (the token files' `scopes: []`).
                scopes: Some(vec![]),
                code_syntax: BTreeMap::new(),
                description: data.description.clone(),
            });
        }
    }
    if !style_tokens.is_empty() {
        let taken: Vec<&str> = set.collections.iter().map(|c| c.name.as_str()).collect();
        let name = (1..)
            .map(|i| if i == 1 { STYLES_COLLECTION.to_string() } else { format!("{STYLES_COLLECTION} {i}") })
            .find(|n| !taken.contains(&n.as_str()))
            .expect("some name is free");
        set.collections.push(tk::Collection {
            id: "styles".into(),
            name,
            modes: vec![tk::Mode { id: STYLES_MODE.into(), name: STYLES_MODE.into() }],
            default_mode: STYLES_MODE.into(),
            variables: style_tokens,
        });
    }
    Exported { set, warnings }
}

/// What a scope says a variable's token kind is (`None`: nothing).
fn scope_kind(scope: VariableScope) -> Option<tk::Kind> {
    use VariableScope::*;
    Some(match scope {
        CornerRadius | WidthHeight | Gap | StrokeFloat | EffectFloat | FontSize | LetterSpacing | ParagraphSpacing
        | ParagraphIndent => tk::Kind::Dimension,
        FontWeight => tk::Kind::FontWeight,
        FontFamily => tk::Kind::FontFamily,
        LineHeight | Opacity | ColorOpacity => tk::Kind::Number,
        _ => return None,
    })
}

/// The token kind each style field binds (text and shadow fields; see [`style_token`]).
fn field_kind(path: &str) -> Option<tk::Kind> {
    let field = path.rsplit('.').next()?;
    Some(match field {
        "fontFamily" => tk::Kind::FontFamily,
        "fontWeight" => tk::Kind::FontWeight,
        "lineHeight" => tk::Kind::Number,
        "fontSize" | "letterSpacing" | "x" | "y" | "blur" | "spread" => tk::Kind::Dimension,
        _ => return None,
    })
}

/// Each variable's token kind: its type's plain kind, unless its scopes and the style fields bound
/// to it — over every variable joined to it by aliases — agree on a richer one, or, with no hint
/// of its own, the variables of its group do.
fn infer_kinds(variables: &[(&Node, &VariableData)], styles: &[&Node]) -> HashMap<NodeId, tk::Kind> {
    // Union-find over alias edges.
    let index: HashMap<NodeId, usize> = variables.iter().enumerate().map(|(i, (n, _))| (n.id, i)).collect();
    let mut parent: Vec<usize> = (0..variables.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for (i, (_, v)) in variables.iter().enumerate() {
        for target in v.values_by_mode.values().filter_map(VariableValue::alias) {
            if let Some(&j) = index.get(&target) {
                let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                parent[a] = b;
            }
        }
    }
    let mut hints: HashMap<usize, Vec<tk::Kind>> = HashMap::new();
    for (i, (_, v)) in variables.iter().enumerate() {
        let r = root(&mut parent, i);
        hints.entry(r).or_default().extend(v.scopes.iter().filter_map(|s| scope_kind(*s)));
    }
    for s in styles {
        for (path, var) in s.bound_variables.iter().flatten() {
            if let (Some(kind), Some(&i)) = (field_kind(path), index.get(var)) {
                let r = root(&mut parent, i);
                hints.entry(r).or_default().push(kind);
            }
        }
    }
    // A variable's own hint (its alias group's, when they agree and fit its type).
    let own: Vec<Option<tk::Kind>> = variables
        .iter()
        .enumerate()
        .map(|(i, (_, v))| {
            let r = root(&mut parent, i);
            let h = hints.get(&r)?;
            let first = *h.first()?;
            (h.iter().all(|k| *k == first) && fits(first, v.resolved_type)).then_some(first)
        })
        .collect();
    // Without one, the kind its group agrees on (DTCG's group `$type`): `scale/space/0` is a
    // dimension when the other `scale/space/*` variables with a kind are.
    let group = |n: &Node| (n.parent, n.name.rsplit_once('/').map(|(g, _)| g.to_string()));
    let mut by_group: HashMap<(Option<NodeId>, Option<String>), Vec<tk::Kind>> = HashMap::new();
    for ((n, _), k) in variables.iter().zip(&own) {
        if let Some(k) = k {
            by_group.entry(group(n)).or_default().push(*k);
        }
    }
    variables
        .iter()
        .zip(&own)
        .map(|((n, v), k)| {
            let agreed = || {
                let ks = by_group.get(&group(n)).filter(|_| group(n).1.is_some())?;
                let first = *ks.first()?;
                (ks.iter().all(|k| *k == first) && fits(first, v.resolved_type)).then_some(first)
            };
            (n.id, k.or_else(agreed).unwrap_or_else(|| plain_kind(v.resolved_type)))
        })
        .collect()
}

fn plain_kind(t: VariableType) -> tk::Kind {
    match t {
        VariableType::Color => tk::Kind::Color,
        VariableType::Float => tk::Kind::Number,
        VariableType::String => tk::Kind::String,
        VariableType::Boolean => tk::Kind::Boolean,
    }
}

fn fits(kind: tk::Kind, t: VariableType) -> bool {
    match t {
        VariableType::Float => matches!(kind, tk::Kind::Number | tk::Kind::Dimension | tk::Kind::FontWeight),
        VariableType::String => matches!(kind, tk::Kind::String | tk::Kind::FontFamily),
        _ => kind == plain_kind(t),
    }
}

fn token_color(c: Color) -> tk::Color {
    tk::Color::rgba(c.r, c.g, c.b, c.a)
}

fn token_literal(v: &VariableValue, kind: tk::Kind) -> tk::Literal {
    match v {
        VariableValue::Color(c) => tk::Literal::Color(token_color(*c)),
        VariableValue::Boolean(b) => tk::Literal::Boolean(*b),
        VariableValue::Float(x) => number(*x, kind),
        VariableValue::String(s) if kind == tk::Kind::FontFamily => tk::Literal::FontFamily(vec![s.clone()]),
        VariableValue::String(s) => tk::Literal::String(s.clone()),
        VariableValue::Alias(_) => unreachable!("aliases are values, not literals"),
    }
}

fn number(x: f64, kind: tk::Kind) -> tk::Literal {
    match kind {
        tk::Kind::Dimension => tk::Literal::Dimension(tk::Dimension::px(x)),
        tk::Kind::FontWeight => tk::Literal::FontWeight(x),
        _ => tk::Literal::Number(x),
    }
}

/// Figma's scope names (`FRAME_FILL`); every scope is left unsaid (Figma's default), and no scope
/// at all is the empty list.
fn figma_scopes(scopes: &[VariableScope]) -> Option<Vec<String>> {
    if scopes.contains(&VariableScope::AllScopes) {
        return None;
    }
    Some(scopes.iter().map(enum_name).collect())
}

/// A style's token kind and value, or `None` with a warning saying why it has none.
fn style_token(
    s: &Node,
    data: &StyleData,
    bound: &BTreeMap<String, NodeId>,
    kind_of: &dyn Fn(NodeId) -> Option<tk::Kind>,
    warnings: &mut Vec<String>,
) -> Option<(tk::Kind, tk::Value)> {
    let name = &s.name;
    // A field: the variable bound to it when its kind fits, else the value.
    let field = |path: &str, literal: tk::Literal| -> tk::Value {
        match bound.get(path) {
            Some(var) if kind_of(*var) == Some(literal.kind()) => tk::Value::Alias(var.to_string()),
            _ => tk::Value::Literal(literal),
        }
    };
    match data.style_type {
        StyleType::Text => {
            let t = data.text.as_ref()?;
            let size = t.font_size;
            let letter = match t.letter_spacing {
                TextLength::Px(v) => v,
                TextLength::Percent(p) => p / 100.0 * size,
            };
            let line = match t.line_height {
                Some(TextLength::Percent(p)) => p / 100.0,
                Some(TextLength::Px(v)) => v / size,
                None => {
                    warnings.push(format!("{name}: line height Auto is written as 1.2 (a typography token needs one)"));
                    1.2
                }
            };
            let mut lost = vec![];
            if t.italic {
                lost.push("italic");
            }
            if t.paragraph_spacing != 0.0 {
                lost.push("paragraph spacing");
            }
            if t.paragraph_indent != 0.0 {
                lost.push("paragraph indent");
            }
            if t.case != Default::default() {
                lost.push("case");
            }
            if t.decoration != Default::default() {
                lost.push("decoration");
            }
            if !lost.is_empty() {
                warnings.push(format!("{name}: a typography token has no {}", lost.join(", ")));
            }
            let typography = tk::Typography {
                font_family: field("style.text.fontFamily", tk::Literal::FontFamily(vec![t.font_family.clone()])),
                font_size: field("style.text.fontSize", tk::Literal::Dimension(tk::Dimension::px(size))),
                font_weight: field("style.text.fontWeight", tk::Literal::FontWeight(f64::from(t.font_weight))),
                letter_spacing: field("style.text.letterSpacing", tk::Literal::Dimension(tk::Dimension::px(letter))),
                line_height: field("style.text.lineHeight", tk::Literal::Number(line)),
            };
            Some((tk::Kind::Typography, tk::Value::Literal(tk::Literal::Typography(Box::new(typography)))))
        }
        StyleType::Effect => {
            let mut shadows = vec![];
            let mut skipped = false;
            for (i, e) in data.effects.iter().flatten().enumerate() {
                let (color, x, y, blur, spread, inset) = match e {
                    Effect::DropShadow { color, x, y, blur, spread, visible: true, .. } => {
                        (color, x, y, blur, spread, false)
                    }
                    Effect::InnerShadow { color, x, y, blur, spread, visible: true, .. } => {
                        (color, x, y, blur, spread, true)
                    }
                    _ => {
                        skipped = true;
                        continue;
                    }
                };
                let at = |f: &str| format!("style.effects.{i}.{f}");
                let px = |f: &str, v: f64| field(&at(f), tk::Literal::Dimension(tk::Dimension::px(v)));
                shadows.push(tk::Shadow {
                    color: field(&at("color"), tk::Literal::Color(token_color(*color))),
                    offset_x: px("x", *x),
                    offset_y: px("y", *y),
                    blur: px("blur", *blur),
                    spread: px("spread", *spread),
                    inset,
                });
            }
            if skipped {
                warnings.push(format!(
                    "{name}: only visible shadows are tokens; its blurs and hidden effects are left out"
                ));
            }
            if shadows.is_empty() {
                return None;
            }
            Some((tk::Kind::Shadow, tk::Value::Literal(tk::Literal::Shadow(shadows))))
        }
        StyleType::Fill => match data.paints.as_deref() {
            // Bound and opaque: an alias of the variable; a paint opacity makes it a colour of its own.
            Some([Paint::Solid { color, opacity, .. }]) if *opacity == 1.0 => {
                Some((tk::Kind::Color, field("style.paints.0.color", tk::Literal::Color(token_color(*color)))))
            }
            Some([Paint::Solid { color, opacity, .. }]) => Some((
                tk::Kind::Color,
                tk::Value::Literal(tk::Literal::Color(token_color(Color { a: color.a * opacity, ..*color }))),
            )),
            _ => {
                warnings.push(format!("{name}: only a fill style of one solid colour is a token; left out"));
                None
            }
        },
        StyleType::Grid => {
            warnings.push(format!("{name}: layout guide styles have no token form; left out"));
            None
        }
    }
}

/// Figma's name of an enum value vanGogh writes in camelCase (`frameFill` → `FRAME_FILL`).
fn screaming(camel: &str) -> String {
    let mut out = String::new();
    for ch in camel.chars() {
        if ch.is_uppercase() {
            out.push('_');
        }
        out.push(ch.to_ascii_uppercase());
    }
    out
}

pub fn enum_name<T: serde::Serialize>(v: &T) -> String {
    screaming(serde_json::to_value(v).expect("enums serialize").as_str().expect("enums are strings"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figma_enum_names() {
        assert_eq!(enum_name(&VariableScope::FrameFill), "FRAME_FILL");
        assert_eq!(enum_name(&VariableScope::AllScopes), "ALL_SCOPES");
        assert_eq!(enum_name(&VariableType::Float), "FLOAT");
        assert_eq!(figma_scopes(&[VariableScope::AllScopes]), None);
        assert_eq!(figma_scopes(&[]), Some(vec![]));
        assert_eq!(
            figma_scopes(&[VariableScope::Gap, VariableScope::CornerRadius]),
            Some(vec!["GAP".to_string(), "CORNER_RADIUS".to_string()])
        );
    }
}
