//! CSS custom properties and Tailwind (v4 `@theme` CSS, v3 JS config) exports.
//!
//! Every collection's default mode is declared on `:root`; with more than one mode, each mode is
//! a `[data-theme~="<mode>"]` block (the mode name in kebab case) that redeclares all of the
//! collection's variables, the default included so a subtree can switch back. `~=` lets one
//! element pick a mode per collection: `<html data-theme="brand-b dark">`. Aliases are `var()`
//! references, so switching a primitive's mode reaches the semantic tokens that alias it.
//! As always with custom properties, a `var()` is resolved on the element that declares it: set
//! every collection's mode on the same element (`<html>`), or a nested element switching only
//! the primitives' mode keeps the aliases resolved above it.
//!
//! Values: colors are hex (6 or 8 digits, see [`Color`]), dimensions `16px` / `1rem`, durations
//! `200ms`, strings quoted, booleans `true` / `false`, font families a list (generic families
//! unquoted), shadows `box-shadow` syntax. A typography token becomes five properties:
//! `--type-body-font-family`, `-font-size`, `-font-weight`, `-letter-spacing`, `-line-height`.

use std::collections::HashMap;

use crate::model::*;
use crate::names::{css_name, kebab, platform_view};
use crate::{Error, Resolver};

/// CSS custom properties: `:root` plus a `[data-theme~=…]` block per mode.
pub fn to_css(set: &TokenSet) -> Result<String, Vec<Error>> {
    let set = &*platform_view(set);
    check(set)?;
    let r = set.resolver();
    let mut blocks = Vec::new();
    for c in set.collections.iter().filter(|c| !c.variables.is_empty()) {
        if c.modes.len() == 1 {
            blocks.push(block(":root", &collection_decls(&r, c, &c.default_mode)));
            continue;
        }
        for m in &c.modes {
            let selector =
                if m.id == c.default_mode { format!(":root, {}", mode_selector(m)) } else { mode_selector(m) };
            blocks.push(block(&selector, &collection_decls(&r, c, &m.id)));
        }
    }
    Ok(blocks.join("\n"))
}

/// Tailwind v4: theme variables (the names in a Tailwind namespace, see
/// [`tailwind_namespace`]) in `@theme`, the other variables on `:root`, and the
/// `[data-theme~=…]` mode blocks of [`to_css`].
pub fn to_tailwind_v4(set: &TokenSet) -> Result<String, Vec<Error>> {
    let set = &*platform_view(set);
    check(set)?;
    let r = set.resolver();
    let (mut theme, mut other) = (Vec::new(), Vec::new());
    for c in &set.collections {
        for v in &c.variables {
            for d in decls(&r, v, &v.values_by_mode[&c.default_mode]) {
                if tailwind_namespace(&d.0, v.kind).is_some() { theme.push(d) } else { other.push(d) }
            }
        }
    }
    let mut blocks = Vec::new();
    if !theme.is_empty() {
        blocks.push(block("@theme", &theme));
    }
    if !other.is_empty() {
        blocks.push(block(":root", &other));
    }
    for c in set.collections.iter().filter(|c| c.modes.len() > 1 && !c.variables.is_empty()) {
        for m in &c.modes {
            blocks.push(block(&mode_selector(m), &collection_decls(&r, c, &m.id)));
        }
    }
    Ok(blocks.join("\n"))
}

/// Tailwind v3: a `tailwind.config.js` whose `theme.extend` maps the namespaced variables (as
/// in v4) to `var(--…)`, so use it with [`to_css`] (which supplies the values and the modes).
/// `--color-action-primary` becomes `colors["action-primary"]` (`bg-action-primary`).
pub fn to_tailwind_v3(set: &TokenSet) -> Result<String, Vec<Error>> {
    let set = &*platform_view(set);
    check(set)?;
    let mut sections: Vec<(&str, Vec<String>)> = NAMESPACES.iter().map(|n| (n.v3, Vec::new())).collect();
    for (_, v) in set.variables() {
        let name = css_name(v);
        if let Some(ns) = tailwind_namespace(&name, v.kind) {
            let key = &name[ns.v4.len() + 3..];
            let entry = format!("        {}: \"var({name})\",", serde_json::to_string(key).expect("strings serialize"));
            sections.iter_mut().find(|(k, _)| *k == ns.v3).expect("every namespace has a section").1.push(entry);
        }
    }
    let mut out =
        String::from("/** @type {import('tailwindcss').Config} */\nmodule.exports = {\n  theme: {\n    extend: {\n");
    for (key, entries) in sections.iter().filter(|(_, e)| !e.is_empty()) {
        out.push_str(&format!("      {key}: {{\n{}\n      }},\n", entries.join("\n")));
    }
    out.push_str("    },\n  },\n};\n");
    Ok(out)
}

/// A Tailwind theme namespace: the v4 variable prefix and the v3 `theme` key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Namespace {
    pub v4: &'static str,
    pub v3: &'static str,
    kinds: &'static [Kind],
}

const NAMESPACES: &[Namespace] = &[
    Namespace { v4: "color", v3: "colors", kinds: &[Kind::Color] },
    Namespace { v4: "spacing", v3: "spacing", kinds: &[Kind::Dimension, Kind::Number] },
    Namespace { v4: "radius", v3: "borderRadius", kinds: &[Kind::Dimension] },
    Namespace { v4: "text", v3: "fontSize", kinds: &[Kind::Dimension] },
    Namespace { v4: "font-weight", v3: "fontWeight", kinds: &[Kind::FontWeight, Kind::Number] },
    Namespace { v4: "font", v3: "fontFamily", kinds: &[Kind::FontFamily] },
    Namespace { v4: "leading", v3: "lineHeight", kinds: &[Kind::Dimension, Kind::Number] },
    Namespace { v4: "tracking", v3: "letterSpacing", kinds: &[Kind::Dimension] },
    Namespace { v4: "shadow", v3: "boxShadow", kinds: &[Kind::Shadow] },
    Namespace { v4: "breakpoint", v3: "screens", kinds: &[Kind::Dimension] },
];

/// The Tailwind namespace of a custom property (`--color-action-primary`, a color → `color`):
/// the name starts with `--<namespace>-` and the kind fits it. Name tokens `color/…`,
/// `spacing/…`, `radius/…`, `text/…`, `font-weight/…`, `font/…`, `leading/…`, `tracking/…`,
/// `shadow/…` or `breakpoint/…` to get Tailwind utilities; other tokens are plain variables.
pub fn tailwind_namespace(css_name: &str, kind: Kind) -> Option<Namespace> {
    let rest = css_name.strip_prefix("--")?;
    NAMESPACES.iter().copied().find(|ns| {
        rest.strip_prefix(ns.v4).and_then(|r| r.strip_prefix('-')).is_some_and(|r| !r.is_empty())
            && ns.kinds.contains(&kind)
    })
}

/// `[data-theme~="dark"]`.
fn mode_selector(m: &Mode) -> String {
    format!("[data-theme~=\"{}\"]", kebab(&m.name))
}

/// Valid, with unique CSS names and mode selectors.
fn check(set: &TokenSet) -> Result<(), Vec<Error>> {
    set.validate()?;
    let mut errs = Vec::new();
    let mut seen: HashMap<String, &str> = HashMap::new();
    for (_, v) in set.variables() {
        for name in css_names(v) {
            if let Some(first) = seen.insert(name.clone(), &v.name) {
                errs.push(Error::NameClash { platform: "CSS", name, first: first.into(), second: v.name.clone() });
            }
        }
    }
    for c in &set.collections {
        let mut modes: HashMap<String, &str> = HashMap::new();
        for m in &c.modes {
            let attr = kebab(&m.name);
            if attr.is_empty() {
                errs.push(Error::Collection {
                    collection: c.name.clone(),
                    message: format!("mode {:?} has no letters or digits for a CSS selector", m.name),
                });
            } else if let Some(first) = modes.insert(attr.clone(), &m.name) {
                errs.push(Error::NameClash {
                    platform: "CSS mode",
                    name: attr,
                    first: first.into(),
                    second: m.name.clone(),
                });
            }
        }
    }
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

const TYPOGRAPHY_SUFFIXES: [&str; 5] = ["font-family", "font-size", "font-weight", "letter-spacing", "line-height"];

/// The custom properties a variable declares.
fn css_names(v: &Variable) -> Vec<String> {
    let name = css_name(v);
    match v.kind {
        Kind::Typography => TYPOGRAPHY_SUFFIXES.iter().map(|s| format!("{name}-{s}")).collect(),
        _ => vec![name],
    }
}

fn collection_decls(r: &Resolver, c: &Collection, mode: &str) -> Vec<(String, String)> {
    c.variables.iter().flat_map(|v| decls(r, v, &v.values_by_mode[mode])).collect()
}

/// `(property, value)` pairs of a variable's value.
fn decls(r: &Resolver, v: &Variable, value: &Value) -> Vec<(String, String)> {
    let names = css_names(v);
    if v.kind != Kind::Typography {
        return vec![(names[0].clone(), css_value(r, value))];
    }
    let values: Vec<String> = match value {
        Value::Alias(id) => {
            let target = r.get(id).expect("validated alias").1;
            css_names(target).iter().map(|n| format!("var({n})")).collect()
        }
        Value::Literal(Literal::Typography(t)) => t.fields().iter().map(|(_, f, _)| css_value(r, f)).collect(),
        Value::Literal(_) => unreachable!("validated kind"),
    };
    names.into_iter().zip(values).collect()
}

fn css_value(r: &Resolver, value: &Value) -> String {
    match value {
        Value::Alias(id) => format!("var({})", css_name(r.get(id).expect("validated alias").1)),
        Value::Literal(l) => match l {
            Literal::Color(c) => c.to_hex(),
            Literal::Dimension(d) => format!("{}{}", num(d.value), d.unit.as_str()),
            Literal::Number(n) | Literal::FontWeight(n) => num(*n),
            Literal::String(s) => css_string(s),
            Literal::Boolean(b) => b.to_string(),
            Literal::FontFamily(f) => f.iter().map(|s| font_family(s)).collect::<Vec<_>>().join(", "),
            Literal::Duration(d) => format!("{}{}", num(d.value), d.unit.as_str()),
            Literal::Shadow(list) => list
                .iter()
                .map(|s| {
                    let parts: Vec<String> = [&s.offset_x, &s.offset_y, &s.blur, &s.spread, &s.color]
                        .into_iter()
                        .map(|f| css_value(r, f))
                        .collect();
                    format!("{}{}", if s.inset { "inset " } else { "" }, parts.join(" "))
                })
                .collect::<Vec<_>>()
                .join(", "),
            Literal::Typography(_) => unreachable!("typography expands to one value per field"),
        },
    }
}

fn block(selector: &str, decls: &[(String, String)]) -> String {
    let mut out = format!("{selector} {{\n");
    for (k, v) in decls {
        out.push_str(&format!("  {k}: {v};\n"));
    }
    out.push_str("}\n");
    out
}

/// A number as written in code: the shortest exact decimal, never `-0`.
pub(crate) fn num(v: f64) -> String {
    let s = v.to_string();
    if s == "-0" { "0".into() } else { s }
}

pub(crate) const GENERIC_FAMILIES: &[&str] = &[
    "serif",
    "sans-serif",
    "monospace",
    "cursive",
    "fantasy",
    "system-ui",
    "ui-serif",
    "ui-sans-serif",
    "ui-monospace",
    "ui-rounded",
    "math",
    "emoji",
    "fangsong",
];

fn font_family(s: &str) -> String {
    if GENERIC_FAMILIES.contains(&s) { s.into() } else { css_string(s) }
}

/// A double-quoted CSS string.
pub fn css_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\a "),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namespaces() {
        let ns = |n: &str, k: Kind| tailwind_namespace(n, k).map(|ns| ns.v3);
        assert_eq!(ns("--color-action-primary", Kind::Color), Some("colors"));
        assert_eq!(ns("--color-action-primary", Kind::Number), None);
        assert_eq!(ns("--font-weight-bold", Kind::FontWeight), Some("fontWeight"));
        assert_eq!(ns("--font-sans", Kind::FontFamily), Some("fontFamily"));
        assert_eq!(ns("--font-size-md", Kind::Dimension), None);
        assert_eq!(ns("--text-greeting", Kind::String), None);
        assert_eq!(ns("--color", Kind::Color), None);
        assert_eq!(ns("--colors-x", Kind::Color), None);
        assert_eq!(ns("--blue-500", Kind::Color), None);
    }

    #[test]
    fn values() {
        assert_eq!(num(16.0), "16");
        assert_eq!(num(-0.0), "0");
        assert_eq!(num(0.1), "0.1");
        assert_eq!(font_family("sans-serif"), "sans-serif");
        assert_eq!(font_family("Geist \"Sans\""), "\"Geist \\\"Sans\\\"\"");
    }
}
