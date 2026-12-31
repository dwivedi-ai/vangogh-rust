//! CSS custom properties and Tailwind v4 `@theme` import: a stylesheet's theme variables become a
//! [`TokenSet`].
//!
//! **Where tokens are read.** Custom properties declared on `:root`, `html` or `:host` and in
//! Tailwind v4 `@theme` blocks (any options, such as `@theme inline`) are the default values. Mode
//! blocks override them:
//! - `[data-theme~="dark"]` or `[data-theme="dark"]` (also after `:root` or `html`),
//! - a class: `.dark`, `:root.dark` or `html.dark` (a lone `.x` rule is a mode only when it
//!   redeclares at least one default variable, so component rules like `.card { --pad: … }` are
//!   not tokens),
//! - `@media (prefers-color-scheme: dark) { :root { … } }`.
//!
//! A rule that lists the root and a mode (`:root, [data-theme~="light"]`, as [`to_css`] writes the
//! default mode) declares that mode as the default. `@layer` blocks are read through; other rules,
//! at-rules and Tailwind's namespace resets (`--color-*: initial`) are skipped. Custom properties
//! for the root inside another at-rule (`@media (min-width: …)`, `@supports`) are an error rather
//! than silently dropped.
//!
//! **Collections.** A variable's modes are the mode blocks that set it. Variables set in no mode go
//! to one collection, "Tokens", with one mode, "Default". Variables with the same modes and the
//! same default go to a collection "Theme" ("Theme 2", …). Its default mode is the one declared
//! together with the root, else the first mode whose value is the root's value, else a mode
//! "Default" holding the root's value (`:root { --bg: #fff } .dark { --bg: #000 }` gives the modes
//! Default and dark). A variable set in a mode block must also have a default value.
//!
//! **Names and kinds.** The kind comes from the value (see [`value`]); `var(--x)` is an alias of
//! `--x`. A property in a Tailwind namespace whose kind fits it becomes a group of that namespace:
//! `--color-blue-500` is `color/blue-500`, `--font-sans` is `font/sans`; any other property keeps
//! its name (`--paper` is `paper`). When [`css_name`](crate::css_name) of that name is not the
//! property (`--Brand_X`), the property is kept as Web code syntax, so export writes it back as it
//! was. Ids are the names. A comment on the same line after a declaration (`--paper: #fffffe;
//! /* page base */`) becomes the description.

use std::collections::HashMap;

use crate::css_syntax::{self, Item, split_top, unquote};
use crate::model::*;
use crate::names::kebab;
use crate::{Error, tailwind_namespace};

/// Import the theme variables of a CSS file (custom properties and Tailwind v4 `@theme`).
/// The result is validated.
pub fn from_css(text: &str) -> Result<TokenSet, Vec<Error>> {
    let items = css_syntax::parse(text).map_err(|e| vec![e])?;
    let mut sheet = Sheet::default();
    let mut errs = Vec::new();
    sheet.walk(&items, &Scope::Top, &mut errs);
    let vars = sheet.group(&mut errs);
    let set = build(vars, &mut errs);
    if errs.is_empty() {
        set.validate()?;
        Ok(set)
    } else {
        Err(errs)
    }
}

fn css_err(at: impl Into<String>, message: impl Into<String>) -> Error {
    Error::Css { at: at.into(), message: message.into() }
}

fn at(prop: &str, line: usize) -> String {
    format!("{prop} (line {line})")
}

// ---------------------------------------------------------------------------------------------
// Reading the stylesheet
// ---------------------------------------------------------------------------------------------

enum Scope {
    /// The top level, or inside `@layer`.
    Top,
    /// Inside `@theme`.
    Theme,
    /// Inside `@media (prefers-color-scheme: <mode>)`.
    Scheme(String),
    /// Inside another at-rule (its prelude).
    Other(String),
}

/// What a selector means for tokens.
#[derive(Debug, PartialEq)]
enum Sel {
    Root,
    Mode(String),
    /// A lone `.x`: a mode if it redeclares a default variable.
    Class(String),
    Other,
}

#[derive(Default)]
struct Sheet {
    root: Vec<RootDecl>,
    root_index: HashMap<String, usize>,
    modes: Vec<ModeBlock>,
}

struct RootDecl {
    prop: String,
    value: String,
    line: usize,
    description: String,
    /// The mode declared together with the root (`:root, [data-theme~="light"]`).
    mode: Option<String>,
}

struct ModeBlock {
    name: String,
    /// Declared as a mode (not only as a lone class).
    explicit: bool,
    decls: Vec<(String, String, usize)>,
    index: HashMap<String, usize>,
}

impl Sheet {
    fn walk(&mut self, items: &[Item], scope: &Scope, errs: &mut Vec<Error>) {
        for item in items {
            match item {
                Item::Decl { name, value, line, comment } => {
                    if matches!(scope, Scope::Theme) && is_token_prop(name) {
                        self.root_decl(name, value, *line, comment.as_deref(), None);
                    }
                }
                Item::Block { prelude, items, .. } if prelude.starts_with('@') => {
                    let keyword = prelude.split(|c: char| c.is_whitespace() || c == '(').next().unwrap_or_default();
                    match (keyword, scope) {
                        ("@theme", Scope::Top) => self.walk(items, &Scope::Theme, errs),
                        ("@layer", _) => self.walk(items, scope, errs),
                        ("@media", Scope::Top) => match color_scheme(prelude) {
                            Some(mode) => self.walk(items, &Scope::Scheme(mode), errs),
                            None => self.walk(items, &Scope::Other(prelude.clone()), errs),
                        },
                        _ => self.walk(items, &Scope::Other(prelude.clone()), errs),
                    }
                }
                Item::Block { prelude, line, items } => self.rule(prelude, *line, items, scope, errs),
            }
        }
    }

    fn rule(&mut self, prelude: &str, line: usize, items: &[Item], scope: &Scope, errs: &mut Vec<Error>) {
        let decls: Vec<(&str, &str, usize, Option<&str>)> = items
            .iter()
            .filter_map(|i| match i {
                Item::Decl { name, value, line, comment } if is_token_prop(name) => {
                    Some((name.as_str(), value.as_str(), *line, comment.as_deref()))
                }
                _ => None,
            })
            .collect();
        if decls.is_empty() {
            return;
        }
        let sels: Vec<Sel> = split_top(prelude, |c| c == ',').into_iter().map(classify).collect();
        let themed = sels.iter().any(|s| matches!(s, Sel::Root | Sel::Mode(_)));
        let here = format!("line {line}");
        // The contexts the declarations apply to: the root, and modes.
        let (root, modes): (bool, Vec<String>) = match scope {
            Scope::Top if sels.iter().all(|s| *s == Sel::Other) => return,
            Scope::Top if sels.iter().all(|s| matches!(s, Sel::Class(_))) => {
                for s in &sels {
                    let Sel::Class(name) = s else { unreachable!() };
                    let block = self.mode_block(name, false);
                    for &(prop, value, line, _) in &decls {
                        self.modes[block].set(prop, value, line);
                    }
                }
                return;
            }
            Scope::Top if sels.contains(&Sel::Other) => {
                errs.push(css_err(
                    here,
                    format!(
                        "the selector {prelude:?} mixes theme selectors (:root, [data-theme=…], a mode class) with \
                         others; give the tokens a rule of their own"
                    ),
                ));
                return;
            }
            Scope::Top => (
                sels.contains(&Sel::Root),
                sels.into_iter()
                    .filter_map(|s| match s {
                        Sel::Mode(m) | Sel::Class(m) => Some(m),
                        _ => None,
                    })
                    .collect(),
            ),
            Scope::Scheme(mode) if sels.iter().all(|s| *s == Sel::Root) => (false, vec![mode.clone()]),
            Scope::Scheme(_) if themed => {
                errs.push(css_err(
                    here,
                    format!(
                        "inside @media (prefers-color-scheme) only :root (or html) is read as a mode; found {prelude:?}"
                    ),
                ));
                return;
            }
            Scope::Other(at_rule) if themed => {
                errs.push(css_err(
                    here,
                    format!(
                        "theme variables inside {at_rule:?} are not imported (only @theme, @layer and \
                         @media (prefers-color-scheme) are); move them out or remove them"
                    ),
                ));
                return;
            }
            _ => return,
        };
        for &(prop, value, line, comment) in &decls {
            if root {
                self.root_decl(prop, value, line, comment, modes.first().cloned());
            }
            for m in &modes {
                let block = self.mode_block(m, true);
                self.modes[block].set(prop, value, line);
            }
        }
    }

    fn root_decl(&mut self, prop: &str, value: &str, line: usize, comment: Option<&str>, mode: Option<String>) {
        let decl = RootDecl {
            prop: prop.into(),
            value: value.into(),
            line,
            description: comment.unwrap_or_default().into(),
            mode,
        };
        match self.root_index.get(prop) {
            Some(&i) => self.root[i] = decl,
            None => {
                self.root_index.insert(prop.into(), self.root.len());
                self.root.push(decl);
            }
        }
    }

    fn mode_block(&mut self, name: &str, explicit: bool) -> usize {
        let i = match self.modes.iter().position(|m| m.name == name) {
            Some(i) => i,
            None => {
                self.modes.push(ModeBlock {
                    name: name.into(),
                    explicit: false,
                    decls: Vec::new(),
                    index: HashMap::new(),
                });
                self.modes.len() - 1
            }
        };
        self.modes[i].explicit |= explicit;
        i
    }

    /// The variables with their collection keys and raw values per mode.
    fn group(self, errs: &mut Vec<Error>) -> Vec<RawVar> {
        let modes: Vec<&ModeBlock> = self
            .modes
            .iter()
            .filter(|m| m.explicit || m.decls.iter().any(|(p, _, _)| self.root_index.contains_key(p)))
            .collect();
        for m in &modes {
            for (prop, _, line) in &m.decls {
                if !self.root_index.contains_key(prop) {
                    errs.push(css_err(
                        at(prop, *line),
                        format!(
                            "set for mode {:?} but not on :root or in @theme; a token needs a value outside every \
                             mode too",
                            m.name
                        ),
                    ));
                }
            }
        }
        self.root
            .iter()
            .map(|d| {
                let in_modes: Vec<&ModeBlock> =
                    modes.iter().copied().filter(|m| m.index.contains_key(&d.prop)).collect();
                let value_in = |m: &ModeBlock| -> (String, usize) {
                    let (_, v, line) = &m.decls[m.index[&d.prop]];
                    (v.clone(), *line)
                };
                let default = d
                    .mode
                    .clone()
                    .or_else(|| in_modes.iter().find(|m| same_value(&value_in(m).0, &d.value)).map(|m| m.name.clone()));
                let mut values: Vec<(String, String, usize)> =
                    in_modes.iter().map(|m| (m.name.clone(), value_in(m).0, value_in(m).1)).collect();
                let default = match default {
                    Some(m) => m,
                    None => {
                        values.insert(0, (DEFAULT_MODE.into(), d.value.clone(), d.line));
                        DEFAULT_MODE.into()
                    }
                };
                RawVar { prop: d.prop.clone(), line: d.line, description: d.description.clone(), default, values }
            })
            .collect()
    }
}

const DEFAULT_MODE: &str = "Default";

impl ModeBlock {
    fn set(&mut self, prop: &str, value: &str, line: usize) {
        match self.index.get(prop) {
            Some(&i) => self.decls[i] = (prop.into(), value.into(), line),
            None => {
                self.index.insert(prop.into(), self.decls.len());
                self.decls.push((prop.into(), value.into(), line));
            }
        }
    }
}

/// A custom property that is a token (not a Tailwind namespace reset like `--color-*`).
fn is_token_prop(name: &str) -> bool {
    name.starts_with("--") && name.len() > 2 && !name.ends_with('*')
}

/// The same but for spacing, which counts inside quotes.
fn same_value(a: &str, b: &str) -> bool {
    if a.contains(['"', '\'']) {
        split_top(a, char::is_whitespace) == split_top(b, char::is_whitespace)
    } else {
        a.split_whitespace().eq(b.split_whitespace())
    }
}

/// The mode of `@media (prefers-color-scheme: <mode>)`.
fn color_scheme(prelude: &str) -> Option<String> {
    let rest: String = prelude.strip_prefix("@media")?.chars().filter(|c| !c.is_whitespace()).collect();
    let mode = rest.strip_prefix("(prefers-color-scheme:")?.strip_suffix(')')?;
    (!mode.is_empty() && mode.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).then(|| mode.to_string())
}

fn classify(sel: &str) -> Sel {
    let (rooted, rest) = match ["html", ":root", ":host"].iter().find_map(|r| sel.strip_prefix(r)) {
        Some(rest) => (true, rest),
        None => (false, sel),
    };
    if rest.is_empty() {
        return if rooted { Sel::Root } else { Sel::Other };
    }
    if let Some(attr) = rest.strip_prefix("[data-theme").and_then(|a| a.strip_suffix(']')) {
        let value = attr.strip_prefix("~=").or_else(|| attr.strip_prefix('=')).map(str::trim);
        let value = value.and_then(|v| unquote(v).or_else(|| is_ident(v).then(|| v.to_string())));
        return match value {
            Some(v) if !v.is_empty() => Sel::Mode(v),
            _ => Sel::Other,
        };
    }
    match rest.strip_prefix('.') {
        Some(class) if is_ident(class) && rooted => Sel::Mode(class.into()),
        Some(class) if is_ident(class) => Sel::Class(class.into()),
        _ => Sel::Other,
    }
}

fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && s.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_' || !c.is_ascii())
}

// ---------------------------------------------------------------------------------------------
// Building the set
// ---------------------------------------------------------------------------------------------

struct RawVar {
    prop: String,
    line: usize,
    description: String,
    /// The default mode's name (one of `values`).
    default: String,
    /// (mode name, value text, line) in mode order.
    values: Vec<(String, String, usize)>,
}

fn build(vars: Vec<RawVar>, errs: &mut Vec<Error>) -> TokenSet {
    // Values with aliases by property name, and each variable's kind.
    let mut parsed: Vec<Vec<Value>> = Vec::with_capacity(vars.len());
    let mut kinds: HashMap<&str, Kind> = HashMap::new();
    let mut ok = vec![true; vars.len()];
    for (vi, v) in vars.iter().enumerate() {
        let mut values = Vec::new();
        let mut kind: Option<Kind> = None;
        let mut parsed_values: Vec<Result<Value, String>> =
            v.values.iter().map(|(_, t, _)| value(&v.prop, t)).collect();
        zero_as_length(&mut parsed_values);
        for ((mode, text, line), parsed_value) in v.values.iter().zip(parsed_values) {
            match parsed_value {
                Ok(val) => {
                    if let Value::Literal(l) = &val {
                        match kind.map_or(Some(l.kind()), |k| unify(k, l.kind())) {
                            Some(k) => kind = Some(k),
                            None => {
                                errs.push(Error::TypeMismatch {
                                    at: mode_at(v, mode, *line),
                                    expected: kind.expect("set when unify fails").to_string(),
                                    found: format!("{} ({text:?})", l.kind()),
                                });
                                ok[vi] = false;
                            }
                        }
                    }
                    values.push(val);
                }
                Err(message) => {
                    errs.push(css_err(mode_at(v, mode, *line), message));
                    ok[vi] = false;
                }
            }
        }
        if let Some(k) = kind {
            kinds.insert(&v.prop, k);
        }
        parsed.push(values);
    }
    // Variables that only alias take their target's kind.
    loop {
        let mut changed = false;
        for (v, values) in vars.iter().zip(&parsed) {
            if kinds.contains_key(v.prop.as_str()) {
                continue;
            }
            let found = values.iter().find_map(|val| match val {
                Value::Alias(t) => kinds.get(t.as_str()).copied(),
                Value::Literal(_) => None,
            });
            if let Some(k) = found {
                kinds.insert(&v.prop, k);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    // A quoted string aliased with a font family is a font family too (`"Inter"` next to
    // `"Inter", sans-serif`).
    loop {
        let mut changed = false;
        for (v, values) in vars.iter().zip(&parsed) {
            for t in values.iter().filter_map(|val| match val {
                Value::Alias(t) => Some(t.as_str()),
                Value::Literal(_) => None,
            }) {
                let (Some(&a), Some(&b)) = (kinds.get(v.prop.as_str()), kinds.get(t)) else { continue };
                if a != b && unify(a, b) == Some(Kind::FontFamily) {
                    kinds.insert(&v.prop, Kind::FontFamily);
                    let t = vars.iter().find(|v| v.prop == t).expect("a kind means a variable");
                    kinds.insert(&t.prop, Kind::FontFamily);
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let props: HashMap<&str, usize> = vars.iter().enumerate().map(|(i, v)| (v.prop.as_str(), i)).collect();
    for (vi, (v, values)) in vars.iter().zip(&parsed).enumerate() {
        if ok[vi] && !kinds.contains_key(v.prop.as_str()) {
            ok[vi] = false;
            let target = values.iter().find_map(|val| match val {
                Value::Alias(t) if !props.contains_key(t.as_str()) => Some(t.clone()),
                _ => None,
            });
            errs.push(match target {
                Some(target) => Error::UnknownAlias { at: at(&v.prop, v.line), target },
                None => css_err(at(&v.prop, v.line), "its var() chain never reaches a value (an alias cycle?)"),
            });
        }
    }

    // Names and ids.
    let names: HashMap<&str, (String, Option<String>)> = vars
        .iter()
        .filter_map(|v| kinds.get(v.prop.as_str()).map(|&k| (v.prop.as_str(), name_of(&v.prop, k))))
        .collect();

    let mut set = TokenSet::default();
    let mut groups: Vec<(Vec<String>, String)> = Vec::new();
    for (vi, (v, values)) in vars.iter().zip(parsed).enumerate() {
        if !ok[vi] {
            continue;
        }
        let key = (v.values.iter().map(|(m, _, _)| m.clone()).collect::<Vec<_>>(), v.default.clone());
        let ci = match groups.iter().position(|g| *g == key) {
            Some(i) => i,
            None => {
                let single = key.0.len() == 1 && key.0[0] == DEFAULT_MODE;
                let name =
                    match (single, groups.iter().filter(|(m, _)| !(m.len() == 1 && m[0] == DEFAULT_MODE)).count()) {
                        (true, _) => "Tokens".to_string(),
                        (false, 0) => "Theme".to_string(),
                        (false, n) => format!("Theme {}", n + 1),
                    };
                set.collections.push(Collection {
                    id: name.clone(),
                    name,
                    modes: key.0.iter().map(|m| Mode { id: m.clone(), name: m.clone() }).collect(),
                    default_mode: key.1.clone(),
                    variables: Vec::new(),
                });
                groups.push(key);
                groups.len() - 1
            }
        };
        let (name, web) = names[v.prop.as_str()].clone();
        let mut values_by_mode = std::collections::BTreeMap::new();
        let kind = kinds[v.prop.as_str()];
        for ((mode, _, line), mut value) in v.values.iter().zip(values) {
            if let (Kind::FontFamily, Value::Literal(Literal::String(s))) = (kind, &value) {
                value = Value::Literal(Literal::FontFamily(vec![s.clone()]));
            }
            for alias in aliases_mut(&mut value) {
                match names.get(alias.as_str()) {
                    Some((id, _)) => *alias = id.clone(),
                    None => errs.push(Error::UnknownAlias { at: mode_at(v, mode, *line), target: alias.clone() }),
                }
            }
            values_by_mode.insert(mode.clone(), value);
        }
        set.collections[ci].variables.push(Variable {
            id: name.clone(),
            name,
            kind,
            values_by_mode,
            scopes: None,
            code_syntax: web.map(|w| (Platform::Web, w)).into_iter().collect(),
            description: v.description.clone(),
        });
    }
    set
}

/// A unitless `0` where the variable's other modes are lengths is a length, as in CSS
/// (`:root { --gap: 0 } .roomy { --gap: 8px }`), in the other modes' unit.
fn zero_as_length(values: &mut [Result<Value, String>]) {
    let Some(unit) = values.iter().find_map(|v| match v {
        Ok(Value::Literal(Literal::Dimension(d))) => Some(d.unit),
        _ => None,
    }) else {
        return;
    };
    for v in values {
        if let Ok(Value::Literal(l)) = v
            && *l == Literal::Number(0.0)
        {
            *l = Literal::Dimension(Dimension { value: 0.0, unit });
        }
    }
}

/// The kind of two literals of one variable: equal kinds, or a string with a font family.
fn unify(a: Kind, b: Kind) -> Option<Kind> {
    match (a, b) {
        _ if a == b => Some(a),
        (Kind::String, Kind::FontFamily) | (Kind::FontFamily, Kind::String) => Some(Kind::FontFamily),
        _ => None,
    }
}

fn mode_at(v: &RawVar, mode: &str, line: usize) -> String {
    if v.values.len() > 1 { format!("{} (line {line}, mode {mode})", v.prop) } else { at(&v.prop, line) }
}

/// The token name of a property, and its Web code syntax when the name does not give the
/// property back.
fn name_of(prop: &str, kind: Kind) -> (String, Option<String>) {
    let bare = &prop[2..];
    let name = match tailwind_namespace(prop, kind) {
        Some(ns) => format!("{}/{}", ns.v4, &bare[ns.v4.len() + 1..]),
        None => bare.to_string(),
    };
    let web = (format!("--{}", kebab(&name)) != prop).then(|| prop.to_string());
    (name, web)
}

/// The alias targets in a value, mutably (the value itself, or a composite's fields).
fn aliases_mut(value: &mut Value) -> Vec<&mut String> {
    match value {
        Value::Alias(t) => vec![t],
        Value::Literal(Literal::Shadow(list)) => list
            .iter_mut()
            .flat_map(|s| [&mut s.color, &mut s.offset_x, &mut s.offset_y, &mut s.blur, &mut s.spread])
            .filter_map(|f| match f {
                Value::Alias(t) => Some(t),
                Value::Literal(_) => None,
            })
            .collect(),
        Value::Literal(_) => Vec::new(),
    }
}

// ---------------------------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------------------------

const EXPECTED: &str = "expected a color (#hex, rgb(), hsl(), oklch()), a length (px, rem), a duration (ms, s), a \
                        number, true or false, a quoted string, a font family list, a box-shadow, or var(--name)";

/// A CSS value as a token value; aliases name the target property (`var(--x)` → `--x`).
///
/// Kinds: colors (`#rgb[a]`, `#rrggbb[aa]`, `rgb()`/`rgba()`, `hsl()`/`hsla()`, `oklch()`,
/// `transparent`); `px`/`rem` lengths (dimension); `ms`/`s` (duration); plain numbers (number, or
/// font weight for `--font-weight-*`); `true`/`false`; a quoted string (string, or a font family
/// for `--font-*` and `*-font-family`); a list of font families; `box-shadow` layers (with a color;
/// unitless `0` is `0px`); `var(--x)`.
fn value(prop: &str, text: &str) -> Result<Value, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("empty value".into());
    }
    if let Some(r) = var_ref(text) {
        return r.map(Value::Alias);
    }
    literal(prop, text).map(Value::Literal)
}

/// `var(--x)` → `--x`; `None` if `text` is not one `var()`.
fn var_ref(text: &str) -> Option<Result<String, String>> {
    let ("var", inner) = call(text)? else { return None };
    let parts = split_top(inner, |c| c == ',');
    Some(match parts.as_slice() {
        [name] if name.starts_with("--") && name.len() > 2 => Ok(name.to_string()),
        [_, _, ..] => Err(format!("var() fallbacks are not supported in {text:?}; use var(--name)")),
        _ => Err(format!("{text:?} is not var(--name)")),
    })
}

/// `name(args)` when the whole of `text` is one function call.
fn call(text: &str) -> Option<(&str, &str)> {
    let (name, rest) = text.split_once('(')?;
    let args = rest.strip_suffix(')')?;
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return None;
    }
    let mut depth = 0i32;
    for c in args.chars() {
        depth += match c {
            '(' => 1,
            ')' => -1,
            _ => 0,
        };
        if depth < 0 {
            return None; // `f(a) g(b)`
        }
    }
    (depth == 0).then_some((name, args))
}

fn literal(prop: &str, text: &str) -> Result<Literal, String> {
    if let Some(c) = color(text) {
        return c.map(Literal::Color);
    }
    if let Some((v, unit)) = number_unit(text) {
        return Ok(match unit {
            "px" => Literal::Dimension(Dimension { value: v, unit: DimensionUnit::Px }),
            "rem" => Literal::Dimension(Dimension { value: v, unit: DimensionUnit::Rem }),
            "ms" => Literal::Duration(Duration { value: v, unit: DurationUnit::Ms }),
            "s" => Literal::Duration(Duration { value: v, unit: DurationUnit::S }),
            "" if prop.starts_with("--font-weight-") && (1.0..=1000.0).contains(&v) => Literal::FontWeight(v),
            "" => Literal::Number(v),
            u => {
                return Err(format!(
                    "unsupported unit {u:?} in {text:?} (lengths are px or rem, durations ms or s, numbers unitless)"
                ));
            }
        });
    }
    match text {
        "true" => return Ok(Literal::Boolean(true)),
        "false" => return Ok(Literal::Boolean(false)),
        _ => {}
    }
    let font = is_font_prop(prop);
    if let Some(s) = unquote(text) {
        return Ok(if font { Literal::FontFamily(vec![s]) } else { Literal::String(s) });
    }
    if let Some(families) = font_families(text)
        && (font || families.len() > 1 || crate::css::GENERIC_FAMILIES.contains(&families[0].as_str()))
    {
        return Ok(Literal::FontFamily(families));
    }
    if let Some(shadows) = shadow(text) {
        return shadows.map(Literal::Shadow);
    }
    Err(format!("unsupported value {text:?}: {EXPECTED}"))
}

fn is_font_prop(prop: &str) -> bool {
    (prop.starts_with("--font-") && !prop.starts_with("--font-weight-")) || prop.ends_with("-font-family")
}

/// A CSS number and the unit after it (`""` for none, `"%"`): `1.5rem` → (1.5, "rem").
fn number_unit(text: &str) -> Option<(f64, &str)> {
    let b = text.as_bytes();
    let mut i = 0;
    if matches!(b.first(), Some(b'+' | b'-')) {
        i += 1;
    }
    let int_start = i;
    while b.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    let mut digits = i > int_start;
    if b.get(i) == Some(&b'.') && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
        i += 1;
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        digits = true;
    }
    if !digits {
        return None;
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(b.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        if b.get(j).is_some_and(u8::is_ascii_digit) {
            while b.get(j).is_some_and(u8::is_ascii_digit) {
                j += 1;
            }
            i = j;
        }
    }
    let unit = &text[i..];
    if !(unit.is_empty() || unit == "%" || unit.bytes().all(|c| c.is_ascii_alphabetic())) {
        return None;
    }
    let v: f64 = text[..i].parse().ok()?;
    v.is_finite().then_some((v, unit))
}

/// A color, `None` when `text` is not color syntax, or why it is an unsupported one.
fn color(text: &str) -> Option<Result<Color, String>> {
    if text.starts_with('#') && !text.contains(|c: char| c.is_whitespace() || c == ',') {
        return Some(Color::from_hex(text).ok_or_else(|| format!("invalid hex color {text:?}")));
    }
    let lower = text.to_ascii_lowercase();
    if lower == "transparent" {
        return Some(Ok(Color::rgba(0.0, 0.0, 0.0, 0.0)));
    }
    let (func, args) = call(&lower)?;
    let parse = match func {
        "rgb" | "rgba" => rgb,
        "hsl" | "hsla" => hsl,
        "oklch" => oklch,
        "lab" | "lch" | "oklab" | "hwb" | "color" | "color-mix" | "light-dark" => {
            return Some(Err(format!("unsupported color {text:?}; use #hex, rgb(), hsl() or oklch()")));
        }
        _ => return None,
    };
    Some(color_args(args).and_then(|(c, a)| parse(c, a)).ok_or_else(|| format!("invalid color {text:?}")))
}

/// The three channels and the alpha (number 0–1) of a color function, comma or space syntax.
fn color_args(args: &str) -> Option<([&str; 3], f64)> {
    let (main, alpha) = if args.contains(',') {
        let parts = split_top(args, |c| c == ',');
        match parts.as_slice() {
            [a, b, c] => (vec![*a, *b, *c], None),
            [a, b, c, alpha] => (vec![*a, *b, *c], Some(*alpha)),
            _ => return None,
        }
    } else {
        let halves = split_top(args, |c| c == '/');
        let main = split_top(halves.first()?, char::is_whitespace);
        match halves.len() {
            1 => (main, None),
            2 => (main, Some(halves[1])),
            _ => return None,
        }
    };
    let [a, b, c] = <[&str; 3]>::try_from(main).ok()?;
    let alpha = match alpha {
        None => 1.0,
        Some(s) => fraction(s, 1.0)?,
    };
    Some(([a, b, c], alpha.clamp(0.0, 1.0)))
}

/// A number, or a percentage of `full`; `none` is 0.
fn fraction(s: &str, full: f64) -> Option<f64> {
    if s == "none" {
        return Some(0.0);
    }
    match number_unit(s)? {
        (v, "") => Some(v),
        (v, "%") => Some(v / 100.0 * full),
        _ => None,
    }
}

/// A hue in degrees (`deg` or unitless).
fn hue(s: &str) -> Option<f64> {
    if s == "none" {
        return Some(0.0);
    }
    match number_unit(s)? {
        (v, "" | "deg") => Some(v),
        (v, "turn") => Some(v * 360.0),
        _ => None,
    }
}

fn rgba(r: f64, g: f64, b: f64, a: f64) -> Color {
    let ch = |v: f64| v.clamp(0.0, 1.0) as f32;
    Color::rgba(ch(r), ch(g), ch(b), ch(a))
}

fn rgb([r, g, b]: [&str; 3], a: f64) -> Option<Color> {
    let ch = |s: &str| fraction(s, 255.0).map(|v| v / 255.0);
    Some(rgba(ch(r)?, ch(g)?, ch(b)?, a))
}

fn hsl([h, s, l]: [&str; 3], a: f64) -> Option<Color> {
    let (h, s, l) = (hue(h)?.rem_euclid(360.0), fraction(s, 100.0)? / 100.0, fraction(l, 100.0)? / 100.0);
    let k = |n: f64| (n + h / 30.0) % 12.0;
    let c = s.clamp(0.0, 1.0) * l.min(1.0 - l);
    let f = |n: f64| l - c * (k(n) - 3.0).min(9.0 - k(n)).clamp(-1.0, 1.0);
    Some(rgba(f(0.0), f(8.0), f(4.0), a))
}

/// OKLCH → sRGB (Björn Ottosson's OKLab matrices); out-of-gamut channels are clipped.
fn oklch([l, c, h]: [&str; 3], a: f64) -> Option<Color> {
    let (l, c, h) = (fraction(l, 1.0)?, fraction(c, 0.4)?, hue(h)?.to_radians());
    let (oa, ob) = (c * h.cos(), c * h.sin());
    let l_ = (l + 0.396_337_777_4 * oa + 0.215_803_757_3 * ob).powi(3);
    let m_ = (l - 0.105_561_345_8 * oa - 0.063_854_172_8 * ob).powi(3);
    let s_ = (l - 0.089_484_177_5 * oa - 1.291_485_548_0 * ob).powi(3);
    let lin = [
        4.076_741_662_1 * l_ - 3.307_711_591_3 * m_ + 0.230_969_929_2 * s_,
        -1.268_438_004_6 * l_ + 2.609_757_401_1 * m_ - 0.341_319_396_5 * s_,
        -0.004_196_086_3 * l_ - 0.703_418_614_7 * m_ + 1.707_614_701_0 * s_,
    ];
    let gamma = |x: f64| if x <= 0.003_130_8 { 12.92 * x } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
    Some(rgba(gamma(lin[0]), gamma(lin[1]), gamma(lin[2]), a))
}

/// A font family list: quoted names or unquoted words (`'Instrument Serif', Georgia, serif`).
fn font_families(text: &str) -> Option<Vec<String>> {
    split_top(text, |c| c == ',')
        .into_iter()
        .map(|item| {
            unquote(item).or_else(|| {
                let words: Vec<&str> = item.split_whitespace().collect();
                words.iter().all(|w| is_ident(w)).then(|| words.join(" "))
            })
        })
        .collect::<Option<Vec<_>>>()
        .filter(|f| !f.is_empty() && f.iter().all(|s| !s.is_empty()))
}

/// `box-shadow` layers: `[inset] <x> <y> [<blur> [<spread>]] <color>` (the color first or last),
/// any part may be `var(--x)`. `None` when `text` does not look like a shadow.
fn shadow(text: &str) -> Option<Result<Vec<Shadow>, String>> {
    let mut out = Vec::new();
    for layer in split_top(text, |c| c == ',') {
        let mut parts = split_top(layer, char::is_whitespace);
        let before = parts.len();
        parts.retain(|p| !p.eq_ignore_ascii_case("inset"));
        let inset = parts.len() < before;
        let colorish = |p: &str| var_ref(p).is_some() || color(p).is_some_and(|c| c.is_ok());
        let ci = match parts.as_slice() {
            [.., last] if parts.len() >= 3 && colorish(last) => parts.len() - 1,
            [first, ..] if parts.len() >= 3 && colorish(first) => 0,
            _ if parts.iter().all(|p| length(p).is_some()) && parts.len() >= 2 => {
                return Some(Err(format!("the shadow {layer:?} needs a color (currentColor has no token value)")));
            }
            _ => return None,
        };
        let color_text = parts.remove(ci);
        let color = match var_ref(color_text) {
            Some(Ok(t)) => Value::Alias(t),
            Some(Err(e)) => return Some(Err(e)),
            None => Value::Literal(Literal::Color(color(color_text)?.ok()?)),
        };
        if !(2..=4).contains(&parts.len()) {
            return None;
        }
        let mut lens = Vec::new();
        for p in &parts {
            lens.push(length(p)?);
        }
        let zero = || Value::Literal(Literal::Dimension(Dimension::px(0.0)));
        let mut lens = lens.into_iter();
        out.push(Shadow {
            color,
            offset_x: lens.next()?,
            offset_y: lens.next()?,
            blur: lens.next().unwrap_or_else(zero),
            spread: lens.next().unwrap_or_else(zero),
            inset,
        });
    }
    (!out.is_empty()).then_some(Ok(out))
}

/// A shadow length: `px`, `rem`, unitless `0`, or `var(--x)`.
fn length(p: &str) -> Option<Value> {
    if let Some(r) = var_ref(p) {
        return r.ok().map(Value::Alias);
    }
    let (v, unit) = number_unit(p)?;
    let unit = match unit {
        "px" => DimensionUnit::Px,
        "rem" => DimensionUnit::Rem,
        "" if v == 0.0 => DimensionUnit::Px,
        _ => return None,
    };
    Some(Value::Literal(Literal::Dimension(Dimension { value: v, unit })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lit(prop: &str, text: &str) -> Literal {
        literal(prop, text).unwrap_or_else(|e| panic!("{text}: {e}"))
    }

    #[test]
    fn colors() {
        let hex = |prop: &str, t: &str| match lit(prop, t) {
            Literal::Color(c) => c.to_hex(),
            other => panic!("{other:?}"),
        };
        assert_eq!(hex("--a", "#fffffe"), "#FFFFFE");
        assert_eq!(hex("--a", "rgba(43, 44, 52, 0.32)"), "#2B2C3452");
        assert_eq!(hex("--a", "rgb(43 44 52 / 32%)"), "#2B2C3452");
        assert_eq!(hex("--a", "rgb(100% 0% 0%)"), "#FF0000");
        assert_eq!(hex("--a", "hsl(210 100% 50%)"), "#0080FF");
        assert_eq!(hex("--a", "hsla(0, 0%, 100%, .5)"), "#FFFFFF80");
        assert_eq!(hex("--a", "transparent"), "#00000000");
        // Tailwind v4's blue-500 and white in OKLCH.
        assert_eq!(hex("--a", "oklch(62.3% 0.214 259.815)"), "#2B7FFF");
        assert_eq!(hex("--a", "oklch(1 0 0)"), "#FFFFFF");
        assert!(literal("--a", "color-mix(in srgb, red, blue)").unwrap_err().contains("use #hex, rgb()"));
        assert_eq!(literal("--a", "rgb(1, 2)").unwrap_err(), "invalid color \"rgb(1, 2)\"");
        assert_eq!(literal("--a", "#ggg").unwrap_err(), "invalid hex color \"#ggg\"");
    }

    #[test]
    fn other_kinds() {
        assert_eq!(lit("--a", "0.375rem"), Literal::Dimension(Dimension { value: 0.375, unit: DimensionUnit::Rem }));
        assert_eq!(lit("--a", "-1e2px"), Literal::Dimension(Dimension::px(-100.0)));
        assert_eq!(lit("--a", "150ms"), Literal::Duration(Duration { value: 150.0, unit: DurationUnit::Ms }));
        assert_eq!(lit("--a", ".2s"), Literal::Duration(Duration { value: 0.2, unit: DurationUnit::S }));
        assert_eq!(lit("--a", "1.5"), Literal::Number(1.5));
        assert_eq!(lit("--font-weight-bold", "700"), Literal::FontWeight(700.0));
        assert_eq!(lit("--a", "true"), Literal::Boolean(true));
        assert_eq!(lit("--a", "\"Hi\""), Literal::String("Hi".into()));
        assert_eq!(lit("--font-x", "\"Geist\""), Literal::FontFamily(vec!["Geist".into()]));
        assert_eq!(lit("--font-x", "Geist"), Literal::FontFamily(vec!["Geist".into()]));
        assert_eq!(
            lit("--a", "'Instrument Serif', Times New Roman,\n serif"),
            Literal::FontFamily(vec!["Instrument Serif".into(), "Times New Roman".into(), "serif".into()])
        );
        assert_eq!(lit("--a", "monospace"), Literal::FontFamily(vec!["monospace".into()]));
        assert!(literal("--a", "2em").unwrap_err().contains("unsupported unit \"em\""));
        assert!(literal("--a", "block").unwrap_err().starts_with("unsupported value \"block\": expected a color"));
        assert!(literal("--a", "calc(1px + 2px)").is_err());
        assert_eq!(value("--a", "var(--b)"), Ok(Value::Alias("--b".into())));
        assert!(value("--a", "var(--b, 1px)").unwrap_err().contains("fallbacks are not supported"));
    }

    #[test]
    fn shadows() {
        let Literal::Shadow(s) = lit("--a", "0 1px 2px rgb(0 0 0 / 5%), inset var(--x) 0px 0px 1px var(--c)") else {
            panic!()
        };
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].offset_x, Value::Literal(Literal::Dimension(Dimension::px(0.0))));
        assert_eq!(s[0].spread, Value::Literal(Literal::Dimension(Dimension::px(0.0))));
        assert!(s[1].inset);
        assert_eq!(s[1].offset_x, Value::Alias("--x".into()));
        assert_eq!(s[1].color, Value::Alias("--c".into()));
        let Literal::Shadow(s) = lit("--a", "#000 0 4px") else { panic!() };
        assert_eq!(s[0].offset_y, Value::Literal(Literal::Dimension(Dimension::px(4.0))));
        assert!(literal("--a", "0 1px 2px").unwrap_err().contains("needs a color"));
    }

    #[test]
    fn selectors() {
        assert_eq!(classify(":root"), Sel::Root);
        assert_eq!(classify("html"), Sel::Root);
        assert_eq!(classify("[data-theme~=\"dark\"]"), Sel::Mode("dark".into()));
        assert_eq!(classify(":root[data-theme='brand-b']"), Sel::Mode("brand-b".into()));
        assert_eq!(classify("html[data-theme=dark]"), Sel::Mode("dark".into()));
        assert_eq!(classify("html.dark"), Sel::Mode("dark".into()));
        assert_eq!(classify(".dark"), Sel::Class("dark".into()));
        assert_eq!(classify(".a .b"), Sel::Other);
        assert_eq!(classify("body"), Sel::Other);
        assert_eq!(classify(":root:not(.x)"), Sel::Other);
        assert_eq!(color_scheme("@media (prefers-color-scheme: dark)").as_deref(), Some("dark"));
        assert_eq!(color_scheme("@media screen and (prefers-color-scheme: dark)"), None);
    }

    #[test]
    fn names() {
        assert_eq!(name_of("--color-blue-500", Kind::Color), ("color/blue-500".into(), None));
        assert_eq!(name_of("--color-blue-500", Kind::Number), ("color-blue-500".into(), None));
        assert_eq!(name_of("--font-weight-bold", Kind::FontWeight), ("font-weight/bold".into(), None));
        assert_eq!(name_of("--paper", Kind::Color), ("paper".into(), None));
        assert_eq!(name_of("--Brand_X", Kind::Color), ("Brand_X".into(), Some("--Brand_X".into())));
        assert_eq!(
            name_of("--text-xl--line-height", Kind::Number),
            ("text-xl--line-height".into(), Some("--text-xl--line-height".into()))
        );
    }
}
