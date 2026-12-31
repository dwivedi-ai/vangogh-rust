//! Design tokens in, as variables (P5.7.2's import half; PLAN 5.2/5.10): a token file — DTCG
//! JSON (one file, or a file per mode), Figma REST variables JSON, or CSS custom properties /
//! Tailwind v4 `@theme` — read by `vangogh-tokens` into a [`TokenSet`], then created as collections
//! and variables in **one transaction**: fresh ids for collections, modes and variables, aliases
//! pointed at the new ids, so a file can be imported into any document (even twice).
//!
//! Types follow Figma's four: a dimension is a
//! number in px (rem × 16), a font weight a number, a duration a number in ms, a font family a
//! string (its first family). Composite tokens aren't variables: typography becomes a text style
//! and a shadow an effect style (5.3), each field that aliases a token bound to its variable (a
//! unitless line height is a percentage, and a number bound to it reads as a multiple). Unsaid
//! scopes mean every scope (Figma's default); an empty list means none (plumbing tokens that
//! pickers never offer). Scope names may be Figma's (`FRAME_FILL`) or vanGogh's (`frameFill`).

use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use vangogh_doc::Op;
use vangogh_schema::{
    CodeSyntax, CollectionData, Color, Effect, FractionalIndex, ModeId, Node, NodeId, NodeKind, StyleData, StyleType,
    TextData, TextLength, TypeStyle, VariableAlias, VariableData, VariableMode, VariableScope, VariableType,
    VariableValue,
};
use vangogh_tokens::{self as tk, TokenSet};

pub fn register(r: &mut Registry) {
    r.register(
        "variable.import",
        "Import variables",
        "Import design tokens as new variable collections, in one undo step: `format` \"dtcg\" (W3C Design Tokens \
         JSON in `text`, or a file per mode in `files` with each file's collection and mode), \"figma\" (Figma REST \
         GET /v1/files/:key/variables/local JSON) or \"css\" (custom properties, :root and mode blocks, Tailwind v4 \
         @theme). Aliases keep pointing at the imported tokens.",
        import,
    );
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
enum Format {
    Dtcg,
    Figma,
    Css,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ModeFile {
    collection: String,
    mode: String,
    json: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Import {
    format: Format,
    /// The file's text (every format but DTCG file-per-mode).
    text: Option<String>,
    /// DTCG, a file per mode: a collection's first file is its default mode.
    files: Option<Vec<ModeFile>>,
}

fn import(ctx: &mut CommandCtx, a: Import) -> CommandResult {
    let fail =
        |e: Vec<tk::Error>| CommandError::invalid(format!("the token file has problems:\n{}", tk::join_errors(&e)));
    let set = match (a.format, a.text, a.files) {
        (Format::Dtcg, None, Some(files)) => {
            let files: Vec<tk::DtcgFile> = files
                .iter()
                .map(|f| tk::DtcgFile { collection: &f.collection, mode: &f.mode, json: &f.json })
                .collect();
            tk::from_dtcg_files(&files).map_err(fail)?
        }
        (Format::Dtcg, Some(text), None) => tk::from_dtcg(&text).map_err(fail)?,
        (Format::Figma, Some(text), None) => tk::from_figma_variables(&text).map_err(fail)?,
        (Format::Css, Some(text), None) => tk::from_css(&text).map_err(fail)?,
        _ => return Err(CommandError::invalid("give `text`, or (DTCG only) `files`; not both")),
    };
    let imported = import_token_set(ctx, &set)?;
    let n: usize = imported.variables;
    let mut out = CommandOutput::ops(imported.ops).select(imported.collections).label(match imported.styles {
        0 => format!("Import {n} variable{}", if n == 1 { "" } else { "s" }),
        k => format!("Import {n} variables and {k} style{}", if k == 1 { "" } else { "s" }),
    });
    out.warnings = imported.warnings;
    Ok(out)
}

/// What [`import_token_set`] made.
pub struct Imported {
    pub ops: Vec<Op>,
    /// The new collections, in file order.
    pub collections: Vec<NodeId>,
    /// How many variables.
    pub variables: usize,
    /// How many styles (typography → text styles, shadows → effect styles).
    pub styles: usize,
    /// Tokens left out, and why.
    pub warnings: Vec<String>,
    /// Token variable id → the new variable (for what comes after: styles, bindings).
    pub ids: HashMap<String, NodeId>,
    /// Token collection id → (the new collection, token mode id → new mode).
    pub modes: HashMap<String, (NodeId, HashMap<String, ModeId>)>,
}

/// The ops that create `set`'s collections and variables in `ctx`'s document (with a
/// `Definitions` node if it has none).
pub fn import_token_set(ctx: &mut CommandCtx, set: &TokenSet) -> Result<Imported, CommandError> {
    let mut out = Imported {
        ops: vec![],
        collections: vec![],
        variables: 0,
        styles: 0,
        warnings: vec![],
        ids: HashMap::new(),
        modes: HashMap::new(),
    };
    let defs = crate::variables::definitions(ctx, &mut out.ops);
    let importable = |v: &tk::Variable| !matches!(v.kind, tk::Kind::Shadow | tk::Kind::Typography);
    // Ids first: aliases may point forward and across collections.
    for c in &set.collections {
        for v in c.variables.iter().filter(|v| importable(v)) {
            out.ids.insert(v.id.clone(), ctx.ids.next_id());
        }
    }
    let mut col_index = ctx.doc.children(defs).last().and_then(|l| ctx.doc.get(*l)).map(|n| n.index.clone());
    for c in &set.collections {
        if c.variables.iter().all(|v| !importable(v)) {
            continue;
        }
        let modes: Vec<VariableMode> =
            c.modes.iter().map(|m| VariableMode { mode_id: ctx.ids.next_id(), name: m.name.clone() }).collect();
        let mode_of: HashMap<String, ModeId> =
            c.modes.iter().zip(&modes).map(|(t, m)| (t.id.clone(), m.mode_id)).collect();
        let data = CollectionData { default_mode_id: mode_of[&c.default_mode], modes, hidden_from_publishing: false };
        data.validate().map_err(|e| CommandError::invalid(format!("collection {:?}: {e}", c.name)))?;
        let index = match &col_index {
            Some(i) => FractionalIndex::after(i),
            None => FractionalIndex::first(),
        };
        col_index = Some(index.clone());
        let mut col = Node::new(ctx.ids.next_id(), NodeKind::VariableCollection, Some(defs), index, c.name.clone());
        col.variable_collection = Some(Box::new(data));
        let col_id = col.id;
        out.ops.push(Op::create(col));
        out.collections.push(col_id);
        let mut var_index: Option<FractionalIndex> = None;
        for v in c.variables.iter().filter(|v| importable(v)) {
            let at = |m: &str| format!("{} ({m})", v.name);
            let mut values = BTreeMap::new();
            for (mode, value) in &v.values_by_mode {
                let value = match value {
                    tk::Value::Alias(target) => {
                        let id = out.ids.get(target).ok_or_else(|| {
                            CommandError::invalid(format!("{}: alias to {target:?}, which isn't a variable", at(mode)))
                        })?;
                        VariableValue::Alias(VariableAlias::to(*id))
                    }
                    tk::Value::Literal(l) => {
                        literal(l).ok_or_else(|| CommandError::invalid(format!("{}: unsupported value", at(mode))))?
                    }
                };
                values.insert(mode_of[mode], value);
            }
            let data = VariableData {
                resolved_type: variable_type(v.kind),
                values_by_mode: values,
                description: v.description.clone(),
                scopes: scopes(v.scopes.as_deref()).map_err(|e| CommandError::invalid(format!("{}: {e}", v.name)))?,
                code_syntax: CodeSyntax {
                    web: v.code_syntax.get(&tk::Platform::Web).cloned(),
                    android: v.code_syntax.get(&tk::Platform::Android).cloned(),
                    ios: v.code_syntax.get(&tk::Platform::Ios).cloned(),
                },
                hidden_from_publishing: false,
            };
            data.validate().map_err(|e| CommandError::invalid(format!("{}: {e}", v.name)))?;
            let index = match &var_index {
                Some(i) => FractionalIndex::after(i),
                None => FractionalIndex::first(),
            };
            var_index = Some(index.clone());
            let mut n = Node::new(out.ids[&v.id], NodeKind::Variable, Some(col_id), index, v.name.clone());
            n.variable = Some(Box::new(data));
            out.ops.push(Op::create(n));
            out.variables += 1;
        }
        out.modes.insert(c.id.clone(), (col_id, mode_of));
    }
    // Typography and shadows: text and effect styles, their aliases bound to the new variables.
    let resolver = set.resolver();
    let mut style_index = col_index;
    for v in set.variables().map(|(_, v)| v).filter(|v| !importable(v)) {
        let lit = match &v.values_by_mode.values().next() {
            Some(tk::Value::Literal(l)) => l,
            _ => return Err(CommandError::invalid(format!("{}: a composite token is a value, not an alias", v.name))),
        };
        let mut bindings = BTreeMap::new();
        let mut field = |value: &tk::Value, path: String| -> Result<tk::Literal, CommandError> {
            match value {
                tk::Value::Literal(l) => Ok(l.clone()),
                tk::Value::Alias(target) => {
                    bindings.insert(path, out.ids[target]);
                    resolver
                        .resolve(target, &tk::ModeSelection::new())
                        .map_err(|e| CommandError::invalid(format!("{}: {e}", v.name)))
                }
            }
        };
        let number = |l: &tk::Literal| match literal(l) {
            Some(VariableValue::Float(x)) => Some(x),
            _ => None,
        };
        let bad = || CommandError::invalid(format!("{}: unsupported value in a composite token", v.name));
        let data = match lit {
            tk::Literal::Typography(t) => {
                let mut ts = TypeStyle::of(&TextData::default());
                match literal(&field(&t.font_family, "style.text.fontFamily".into())?) {
                    Some(VariableValue::String(f)) => ts.font_family = f,
                    _ => return Err(bad()),
                }
                ts.font_size = number(&field(&t.font_size, "style.text.fontSize".into())?).ok_or_else(bad)?;
                ts.font_weight =
                    number(&field(&t.font_weight, "style.text.fontWeight".into())?).ok_or_else(bad)?.round() as u16;
                ts.letter_spacing = TextLength::Px(
                    number(&field(&t.letter_spacing, "style.text.letterSpacing".into())?).ok_or_else(bad)?,
                );
                // A unitless line height is a multiple of the size: percent (bound numbers read so too).
                let lh = number(&field(&t.line_height, "style.text.lineHeight".into())?).ok_or_else(bad)?;
                ts.line_height = Some(TextLength::Percent(lh * 100.0));
                StyleData {
                    hidden_from_publishing: false,
                    style_type: StyleType::Text,
                    description: v.description.clone(),
                    paints: None,
                    text: Some(ts),
                    effects: None,
                    layout_grids: None,
                }
            }
            tk::Literal::Shadow(list) => {
                let mut effects = vec![];
                for (i, sh) in list.iter().enumerate() {
                    let at = |f: &str| format!("style.effects.{i}.{f}");
                    let color = match literal(&field(&sh.color, at("color"))?) {
                        Some(VariableValue::Color(c)) => c,
                        _ => return Err(bad()),
                    };
                    let mut n = |value: &tk::Value, f: &str| -> Result<f64, CommandError> {
                        number(&field(value, at(f))?).ok_or_else(bad)
                    };
                    let (x, y, blur, spread) =
                        (n(&sh.offset_x, "x")?, n(&sh.offset_y, "y")?, n(&sh.blur, "blur")?, n(&sh.spread, "spread")?);
                    let kind = if sh.inset { "innerShadow" } else { "dropShadow" };
                    let e: Effect = serde_json::from_value(serde_json::json!({"type": kind, "color": color, "x": x, "y": y, "blur": blur, "spread": spread}))
                        .map_err(|_| bad())?;
                    effects.push(e);
                }
                StyleData {
                    hidden_from_publishing: false,
                    style_type: StyleType::Effect,
                    description: v.description.clone(),
                    paints: None,
                    text: None,
                    effects: Some(effects),
                    layout_grids: None,
                }
            }
            _ => return Err(bad()),
        };
        data.validate().map_err(|e| CommandError::invalid(format!("{}: {e}", v.name)))?;
        let index = match &style_index {
            Some(i) => FractionalIndex::after(i),
            None => FractionalIndex::first(),
        };
        style_index = Some(index.clone());
        let mut n = Node::new(ctx.ids.next_id(), NodeKind::Style, Some(defs), index, v.name.clone());
        n.style = Some(Box::new(data));
        n.bound_variables = (!bindings.is_empty()).then_some(bindings);
        out.ops.push(Op::create(n));
        out.styles += 1;
    }
    if out.variables == 0 && out.styles == 0 {
        return Err(CommandError::invalid("the token file has no variables or styles to import"));
    }
    Ok(out)
}

/// Figma's type for a token kind (composites have none).
fn variable_type(kind: tk::Kind) -> VariableType {
    match kind {
        tk::Kind::Color => VariableType::Color,
        tk::Kind::Number | tk::Kind::Dimension | tk::Kind::FontWeight | tk::Kind::Duration => VariableType::Float,
        tk::Kind::String | tk::Kind::FontFamily => VariableType::String,
        tk::Kind::Boolean => VariableType::Boolean,
        tk::Kind::Shadow | tk::Kind::Typography => unreachable!("composites are left out"),
    }
}

/// A token literal as a variable value (`None` for composites).
pub fn literal(l: &tk::Literal) -> Option<VariableValue> {
    Some(match l {
        tk::Literal::Color(c) => VariableValue::Color(Color::rgba(c.r, c.g, c.b, c.a)),
        tk::Literal::Number(n) | tk::Literal::FontWeight(n) => VariableValue::Float(*n),
        tk::Literal::Dimension(d) => VariableValue::Float(d.to_px()),
        tk::Literal::Duration(d) => VariableValue::Float(match d.unit {
            tk::DurationUnit::Ms => d.value,
            tk::DurationUnit::S => d.value * 1000.0,
        }),
        tk::Literal::String(s) => VariableValue::String(s.clone()),
        tk::Literal::FontFamily(f) => VariableValue::String(f.first()?.clone()),
        tk::Literal::Boolean(b) => VariableValue::Boolean(*b),
        tk::Literal::Shadow(_) | tk::Literal::Typography(_) => return None,
    })
}

/// Token scope names (Figma's `FRAME_FILL` or vanGogh's `frameFill`) as scopes; unsaid = every scope
/// (Figma's default), an empty list = none (never offered in pickers).
fn scopes(names: Option<&[String]>) -> Result<Vec<VariableScope>, String> {
    let Some(names) = names else { return Ok(vec![VariableScope::AllScopes]) };
    names
        .iter()
        .map(|n| {
            let camel = if n.contains('_') || n.chars().all(|c| !c.is_lowercase()) {
                let mut out = String::new();
                for (i, w) in n.split('_').enumerate() {
                    let w = w.to_lowercase();
                    if i == 0 {
                        out.push_str(&w);
                    } else {
                        let mut cs = w.chars();
                        out.extend(cs.next().map(|c| c.to_ascii_uppercase()));
                        out.push_str(cs.as_str());
                    }
                }
                out
            } else {
                n.clone()
            };
            serde_json::from_value(serde_json::Value::String(camel)).map_err(|_| format!("unknown scope {n:?}"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_names_from_figma_or_vangogh() {
        let s = |v: &[&str]| scopes(Some(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>()));
        assert_eq!(scopes(None).unwrap(), vec![VariableScope::AllScopes]);
        assert_eq!(s(&[]).unwrap(), vec![], "an empty list stays empty");
        assert_eq!(
            s(&["FRAME_FILL", "gap", "ALL_FILLS"]).unwrap(),
            vec![VariableScope::FrameFill, VariableScope::Gap, VariableScope::AllFills]
        );
        assert_eq!(s(&["OPACITY"]).unwrap(), vec![VariableScope::Opacity]);
        assert!(s(&["SHAPE"]).is_err());
    }
}
