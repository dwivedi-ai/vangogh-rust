//! W3C Design Tokens (DTCG, Format Module 2025.10) JSON import and export.
//!
//! Names: a token at `color` → `action` → `primary` is the variable `color/action/primary`;
//! aliases are `{color.action.primary}`. A name that is also a group (`color/bg` next to
//! `color/bg/hover`) is written as the group's `$root` token and aliased as `{color.bg.$root}`.
//!
//! Modes: export writes **one file**. `$value` holds the collection's default mode and, when a
//! collection has more than one mode, `$extensions.mode` holds every mode by name (the convention
//! Terrazzo / Cobalt use). vanGogh's own data rides in `$extensions.vangogh`: the collections with their
//! mode ids and default mode at the root, and per token its `id`, `collection`, `scopes` and
//! `codeSyntax`. Import reads that form, the same file without `$extensions.vangogh` (one collection
//! "Tokens" whose modes are the `mode` keys in order of appearance, the first the default, a
//! missing mode falling back to `$value`), and a **file per mode** ([`from_dtcg_files`], the form
//! Figma exports: each file is one mode of one collection).
//!
//! Values export in the 2025.10 object forms (`{"colorSpace": "srgb", "components": […]}`,
//! `{"value": 16, "unit": "px"}`); import also accepts the earlier string forms (`"#1473E6"`,
//! `"16px"`, `"200ms"`) and font weight names (`"bold"`). `string` and `boolean` are not DTCG types
//! but are what Figma and Tokens Studio write, so they are accepted and written. Not supported (an
//! error names them): other `$type`s (`cubicBezier`, `border`, `gradient`, …), color spaces other
//! than `srgb`, `$ref` JSON Pointer aliases and `$extends`. Group `$description`s, `$deprecated` and
//! other vendors' `$extensions` are ignored.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::json::Json;
use crate::model::*;
use crate::{Error, validate};

const EXT: &str = "vangogh";

// ---------------------------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------------------------

/// The set as one DTCG file (pretty JSON, key order = file order). Validates first.
pub fn to_dtcg(set: &TokenSet) -> Result<String, Vec<Error>> {
    set.validate()?;
    alias_like_strings(set)?;
    // One file names a token by its path (and aliases by it): a name two collections share has
    // one place in it. (Figma allows that; a Figma variables export keeps them apart by id.)
    let mut seen: HashMap<&str, &str> = HashMap::new();
    let mut shared = Vec::new();
    for (c, v) in set.variables() {
        if let Some(first) = seen.insert(v.name.as_str(), c.name.as_str()) {
            shared.push(Error::Duplicate {
                what: "token path in one DTCG file (used by two collections)",
                value: format!("{} ({first}, {})", v.name, c.name),
            });
        }
    }
    if !shared.is_empty() {
        return Err(shared);
    }
    let groups: HashSet<&str> =
        set.variables().flat_map(|(_, v)| v.name.match_indices('/').map(|(i, _)| &v.name[..i])).collect();
    let names: HashMap<&str, &str> = set.variables().map(|(_, v)| (v.id.as_str(), v.name.as_str())).collect();
    let w = Writer { groups: &groups, names: &names };

    let collections = set.collections.iter().map(|c| {
        Json::object([
            ("id", Json::String(c.id.clone())),
            ("name", Json::String(c.name.clone())),
            (
                "modes",
                Json::Array(
                    c.modes
                        .iter()
                        .map(|m| {
                            Json::object([("id", Json::String(m.id.clone())), ("name", Json::String(m.name.clone()))])
                        })
                        .collect(),
                ),
            ),
            ("defaultMode", Json::String(c.default_mode.clone())),
        ])
    });
    let mut root = Tree::default();
    for (c, v) in set.variables() {
        let mut path: Vec<&str> = v.name.split('/').collect();
        if groups.contains(v.name.as_str()) {
            path.push("$root");
        }
        root.insert(&path, w.token(c, v));
    }
    let mut entries = vec![(
        "$extensions".to_string(),
        Json::object([(EXT, Json::object([("collections", Json::Array(collections.collect()))]))]),
    )];
    entries.extend(root.into_json_entries());
    Ok(Json::Object(entries).to_pretty())
}

/// A string value that is exactly `{…}` reads back as an alias, and DTCG has no escape for it.
fn alias_like_strings(set: &TokenSet) -> Result<(), Vec<Error>> {
    let mut errs = Vec::new();
    for (c, v) in set.variables() {
        for m in &c.modes {
            let s = match v.values_by_mode.get(&m.id) {
                Some(Value::Literal(Literal::String(s))) => s,
                Some(Value::Literal(Literal::FontFamily(f))) if f.len() == 1 => &f[0],
                _ => continue,
            };
            if alias_name(s).is_some() {
                errs.push(Error::InvalidValue {
                    at: validate::at(c, v, &m.name),
                    message: format!("the string {s:?} would read back as a DTCG alias; DTCG has no escape for it"),
                });
            }
        }
    }
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

#[derive(Default)]
struct Tree {
    entries: Vec<(String, Node)>,
    index: HashMap<String, usize>,
}

enum Node {
    Group(Tree),
    Token(Json),
}

impl Tree {
    fn insert(&mut self, path: &[&str], token: Json) {
        let (head, rest) = path.split_first().expect("names have a segment");
        let i = *self.index.entry(head.to_string()).or_insert_with(|| {
            let node = if rest.is_empty() { Node::Token(Json::Null) } else { Node::Group(Tree::default()) };
            self.entries.push((head.to_string(), node));
            self.entries.len() - 1
        });
        match (&mut self.entries[i].1, rest.is_empty()) {
            (Node::Token(slot), true) => *slot = token,
            (Node::Group(tree), false) => tree.insert(rest, token),
            _ => unreachable!("a validated name is never both a token and a group without $root"),
        }
    }

    fn into_json_entries(self) -> Vec<(String, Json)> {
        self.entries
            .into_iter()
            .map(|(k, n)| match n {
                Node::Token(j) => (k, j),
                Node::Group(t) => (k, Json::Object(t.into_json_entries())),
            })
            .collect()
    }
}

struct Writer<'a> {
    groups: &'a HashSet<&'a str>,
    names: &'a HashMap<&'a str, &'a str>,
}

impl Writer<'_> {
    fn token(&self, c: &Collection, v: &Variable) -> Json {
        let mut t = vec![
            ("$type".to_string(), Json::String(v.kind.dtcg_name().into())),
            ("$value".to_string(), self.value(&v.values_by_mode[&c.default_mode])),
        ];
        if !v.description.is_empty() {
            t.push(("$description".into(), Json::String(v.description.clone())));
        }
        let mut ext = Vec::new();
        if c.modes.len() > 1 {
            let modes = c.modes.iter().map(|m| (m.name.clone(), self.value(&v.values_by_mode[&m.id])));
            ext.push(("mode".to_string(), Json::object(modes)));
        }
        let mut vangogh =
            vec![("id".to_string(), Json::String(v.id.clone())), ("collection".into(), Json::String(c.id.clone()))];
        if let Some(scopes) = &v.scopes {
            vangogh.push(("scopes".into(), Json::Array(scopes.iter().map(|s| Json::String(s.clone())).collect())));
        }
        if !v.code_syntax.is_empty() {
            let cs = v.code_syntax.iter().map(|(p, s)| (p.as_str(), Json::String(s.clone())));
            vangogh.push(("codeSyntax".into(), Json::object(cs)));
        }
        ext.push((EXT.to_string(), Json::Object(vangogh)));
        t.push(("$extensions".into(), Json::Object(ext)));
        Json::Object(t)
    }

    fn value(&self, v: &Value) -> Json {
        match v {
            Value::Alias(id) => {
                let name = self.names[id.as_str()];
                let root = if self.groups.contains(name) { ".$root" } else { "" };
                Json::String(format!("{{{}{root}}}", name.replace('/', ".")))
            }
            Value::Literal(l) => self.literal(l),
        }
    }

    fn literal(&self, l: &Literal) -> Json {
        let num = Json::Number;
        match l {
            Literal::Color(c) => {
                let [r, g, b, _] = c.to_bytes();
                let mut o = vec![
                    ("colorSpace", Json::String("srgb".into())),
                    ("components", Json::Array(vec![Json::f32(c.r), Json::f32(c.g), Json::f32(c.b)])),
                ];
                if c.a != 1.0 {
                    o.push(("alpha", Json::f32(c.a)));
                }
                o.push(("hex", Json::String(format!("#{r:02X}{g:02X}{b:02X}"))));
                Json::object(o)
            }
            Literal::Dimension(d) => {
                Json::object([("value", num(d.value)), ("unit", Json::String(d.unit.as_str().into()))])
            }
            Literal::Number(n) | Literal::FontWeight(n) => num(*n),
            Literal::String(s) => Json::String(s.clone()),
            Literal::Boolean(b) => Json::Bool(*b),
            Literal::FontFamily(f) if f.len() == 1 => Json::String(f[0].clone()),
            Literal::FontFamily(f) => Json::Array(f.iter().map(|s| Json::String(s.clone())).collect()),
            Literal::Duration(d) => {
                Json::object([("value", num(d.value)), ("unit", Json::String(d.unit.as_str().into()))])
            }
            Literal::Shadow(list) => {
                let one = |s: &Shadow| {
                    let mut o: Vec<(String, Json)> =
                        s.fields().iter().map(|(k, v, _)| (k.to_string(), self.value(v))).collect();
                    if s.inset {
                        o.push(("inset".into(), Json::Bool(true)));
                    }
                    Json::Object(o)
                };
                if list.len() == 1 { one(&list[0]) } else { Json::Array(list.iter().map(one).collect()) }
            }
            Literal::Typography(t) => Json::object(t.fields().map(|(k, v, _)| (k, self.value(v)))),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Import
// ---------------------------------------------------------------------------------------------

/// Import one DTCG file (vanGogh's export, or any DTCG file with optional `$extensions.mode`).
/// The result is validated.
pub fn from_dtcg(text: &str) -> Result<TokenSet, Vec<Error>> {
    let mut errs = Vec::new();
    let root = parse_root(text, "")?;
    let raws = walk_root(&root, "", &mut errs);
    let collections = match root.get("$extensions").and_then(|e| e.get(EXT)).and_then(|b| b.get("collections")) {
        Some(j) => parse_collections(j, &mut errs),
        None => vec![foreign_collection(&raws)],
    };
    if collections.is_empty() {
        return Err(errs);
    }
    let kinds = infer_kinds(&raws, &mut errs);
    let ids: HashMap<String, String> = raws.iter().map(|r| (r.name.clone(), r.id())).collect();
    let mut set = TokenSet { collections };
    for (raw, kind) in raws.iter().zip(&kinds) {
        let Some(kind) = *kind else { continue };
        let ci = match &raw.vangogh.collection {
            None => 0,
            Some(id) => match set.collections.iter().position(|c| c.id == *id) {
                Some(i) => i,
                None => {
                    errs.push(dtcg(
                        format!("{}.$extensions.{EXT}.collection", raw.at),
                        format!("unknown collection {id:?}"),
                    ));
                    continue;
                }
            },
        };
        let c = &set.collections[ci];
        for (mode, _) in &raw.modes {
            if !c.modes.iter().any(|m| m.name == *mode) {
                let known = c.modes.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(", ");
                errs.push(dtcg(
                    format!("{}.$extensions.mode", raw.at),
                    format!("unknown mode {mode:?} (modes: {known})"),
                ));
            }
        }
        let mut values = BTreeMap::new();
        for m in &c.modes {
            let (json, at) = match raw.modes.iter().find(|(k, _)| *k == m.name) {
                Some((_, j)) => (j, format!("{}.$extensions.mode.{}", raw.at, m.name)),
                None => (&raw.value, format!("{}.$value", raw.at)),
            };
            match parse_value(json, kind, &at, &ids) {
                Ok(v) => {
                    values.insert(m.id.clone(), v);
                }
                Err(e) => errs.push(e),
            }
        }
        let var = raw.variable(kind, values);
        set.collections[ci].variables.push(var);
    }
    finish(set, errs)
}

/// One DTCG file of a file-per-mode export: one mode of one collection.
#[derive(Debug, Clone, Copy)]
pub struct DtcgFile<'a> {
    /// Collection name (files with the same name form one collection).
    pub collection: &'a str,
    /// Mode name. A collection's modes are in file order; its first file is the default mode.
    pub mode: &'a str,
    pub json: &'a str,
}

/// Import a file per mode. Collection and mode ids are their names; a variable's id is its
/// `$extensions.vangogh.id`, else its name. Every file of a collection must define the same tokens
/// with the same types. `$extensions.mode` is ignored here (the file is the mode).
pub fn from_dtcg_files(files: &[DtcgFile]) -> Result<TokenSet, Vec<Error>> {
    let mut errs = Vec::new();
    let mut collections: Vec<Collection> = Vec::new();
    // Every token of every file, with the index of its collection and mode.
    let mut all: Vec<(usize, usize, Raw)> = Vec::new();
    let mut unreadable = false;
    for f in files {
        let loc = format!("{} ({}) ", f.collection, f.mode);
        let root = match parse_root(f.json, &loc) {
            Ok(root) => root,
            Err(e) => {
                unreadable = true;
                errs.extend(e);
                continue;
            }
        };
        let ci = match collections.iter().position(|c| c.name == f.collection) {
            Some(i) => i,
            None => {
                collections.push(Collection {
                    id: f.collection.into(),
                    name: f.collection.into(),
                    modes: Vec::new(),
                    default_mode: f.mode.into(),
                    variables: Vec::new(),
                });
                collections.len() - 1
            }
        };
        let c = &mut collections[ci];
        if c.modes.iter().any(|m| m.name == f.mode) {
            errs.push(Error::Collection {
                collection: c.name.clone(),
                message: format!("two files for mode {:?}", f.mode),
            });
            continue;
        }
        c.modes.push(Mode { id: f.mode.into(), name: f.mode.into() });
        let mi = c.modes.len() - 1;
        all.extend(walk_root(&root, &loc, &mut errs).into_iter().map(|r| (ci, mi, r)));
    }
    if unreadable {
        return Err(errs);
    }
    let raws: Vec<Raw> = all.iter().map(|(_, _, r)| r.clone()).collect();
    let kinds = infer_kinds(&raws, &mut errs);
    let mut ids: HashMap<String, String> = HashMap::new();
    let mut first_kind: HashMap<&str, Option<Kind>> = HashMap::new();
    for (r, k) in raws.iter().zip(&kinds) {
        ids.entry(r.name.clone()).or_insert_with(|| r.id());
        first_kind.entry(r.name.as_str()).or_insert(*k);
    }
    let mut set = TokenSet { collections };
    let mut index: Vec<HashMap<String, usize>> = vec![HashMap::new(); set.collections.len()];
    for ((ci, mi, raw), kind) in all.iter().zip(&kinds) {
        let (Some(kind), Some(first)) = (*kind, first_kind[raw.name.as_str()]) else { continue };
        if kind != first {
            errs.push(Error::TypeMismatch { at: raw.at.clone(), expected: first.to_string(), found: kind.to_string() });
            continue;
        }
        let c = &mut set.collections[*ci];
        let mode_id = c.modes[*mi].id.clone();
        let vars = &mut c.variables;
        let vi = *index[*ci].entry(raw.name.clone()).or_insert_with(|| {
            vars.push(raw.variable(kind, BTreeMap::new()));
            vars.len() - 1
        });
        match parse_value(&raw.value, kind, &format!("{}.$value", raw.at), &ids) {
            Ok(v) => {
                vars[vi].values_by_mode.insert(mode_id, v);
            }
            Err(e) => errs.push(e),
        }
    }
    finish(set, errs)
}

fn finish(set: TokenSet, mut errs: Vec<Error>) -> Result<TokenSet, Vec<Error>> {
    if errs.is_empty() {
        set.validate()?;
        Ok(set)
    } else {
        errs.dedup();
        Err(errs)
    }
}

fn dtcg(at: impl Into<String>, message: impl Into<String>) -> Error {
    Error::Dtcg { at: at.into(), message: message.into() }
}

fn parse_root(text: &str, loc: &str) -> Result<Json, Vec<Error>> {
    match Json::parse(text) {
        Ok(j @ Json::Object(_)) => Ok(j),
        Ok(j) => Err(vec![dtcg(format!("{loc}(root)"), format!("expected an object, found {}", j.type_name()))]),
        Err(e) => Err(vec![dtcg(format!("{loc}(root)"), format!("invalid JSON: {e}"))]),
    }
}

/// A token as read, before values are typed.
#[derive(Debug, Clone)]
struct Raw {
    /// `color/action/primary`.
    name: String,
    /// The JSON location for errors: `color.action.primary` (prefixed by the file in multi-file).
    at: String,
    /// Its own or its group's `$type`.
    kind: Option<Kind>,
    /// Whether a `$type` applies (even an unsupported one).
    typed: bool,
    value: Json,
    modes: Vec<(String, Json)>,
    description: String,
    vangogh: VanGogh,
}

#[derive(Debug, Clone, Default)]
struct VanGogh {
    id: Option<String>,
    collection: Option<String>,
    scopes: Option<Vec<String>>,
    code_syntax: BTreeMap<Platform, String>,
}

impl Raw {
    fn id(&self) -> String {
        self.vangogh.id.clone().unwrap_or_else(|| self.name.clone())
    }

    fn variable(&self, kind: Kind, values_by_mode: BTreeMap<String, Value>) -> Variable {
        Variable {
            id: self.id(),
            name: self.name.clone(),
            kind,
            values_by_mode,
            scopes: self.vangogh.scopes.clone(),
            code_syntax: self.vangogh.code_syntax.clone(),
            description: self.description.clone(),
        }
    }
}

fn walk_root(root: &Json, loc: &str, errs: &mut Vec<Error>) -> Vec<Raw> {
    let mut out = Vec::new();
    walk(root, &mut Vec::new(), (None, false), loc, &mut out, errs);
    out
}

fn location(loc: &str, path: &[String]) -> String {
    if path.is_empty() { format!("{loc}(root)") } else { format!("{loc}{}", path.join(".")) }
}

/// A `$type` in effect: the kind, and whether a `$type` was given at all (an unsupported one is
/// already reported, so its tokens are not reported again as untyped).
type Typed = (Option<Kind>, bool);

fn walk(group: &Json, path: &mut Vec<String>, inherited: Typed, loc: &str, out: &mut Vec<Raw>, errs: &mut Vec<Error>) {
    let Json::Object(entries) = group else { return };
    let here = location(loc, path);
    let kind = match group.get("$type") {
        Some(t) => (parse_type(t, &format!("{here}.$type"), errs), true),
        None => inherited,
    };
    for (key, child) in entries {
        match key.as_str() {
            "$type" | "$description" | "$deprecated" | "$extensions" => {}
            "$root" if !path.is_empty() => match child {
                Json::Object(_) if child.get("$value").is_some() => token(child, path, kind, loc, true, out, errs),
                _ => errs.push(dtcg(format!("{here}.$root"), "expected a token (an object with $value)")),
            },
            k if k.starts_with('$') => {
                errs.push(dtcg(format!("{here}.{k}"), format!("unsupported group property {k}")))
            }
            k => {
                if let Err(reason) = check_segment(k) {
                    errs.push(dtcg(format!("{here}.{k}"), format!("invalid name {k:?}: {reason}")));
                    continue;
                }
                path.push(k.to_string());
                match child {
                    Json::Object(_) if child.get("$value").is_some() => token(child, path, kind, loc, false, out, errs),
                    Json::Object(_) => walk(child, path, kind, loc, out, errs),
                    other => errs.push(dtcg(
                        location(loc, path),
                        format!("expected a token or group object, found {}", other.type_name()),
                    )),
                }
                path.pop();
            }
        }
    }
}

fn check_segment(k: &str) -> Result<(), String> {
    if k.contains('/') {
        return Err("it contains '/', vanGogh's group separator".into());
    }
    validate::check_name(k)
}

fn parse_type(t: &Json, at: &str, errs: &mut Vec<Error>) -> Option<Kind> {
    match t {
        Json::String(s) => Kind::from_dtcg_name(s).or_else(|| {
            let known = Kind::ALL.map(|k| k.dtcg_name()).join(", ");
            errs.push(dtcg(at, format!("unsupported $type {s:?} (supported: {known})")));
            None
        }),
        other => {
            errs.push(dtcg(at, format!("expected a string, found {}", other.type_name())));
            None
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn token(
    obj: &Json,
    path: &[String],
    inherited: Typed,
    loc: &str,
    is_root: bool,
    out: &mut Vec<Raw>,
    errs: &mut Vec<Error>,
) {
    let at = location(loc, path) + if is_root { ".$root" } else { "" };
    let Json::Object(entries) = obj else { return };
    let mut raw = Raw {
        name: path.join("/"),
        at: at.clone(),
        kind: inherited.0,
        typed: inherited.1,
        value: Json::Null,
        modes: Vec::new(),
        description: String::new(),
        vangogh: VanGogh::default(),
    };
    for (k, v) in entries {
        let here = format!("{at}.{k}");
        match k.as_str() {
            "$value" => raw.value = v.clone(),
            "$type" => {
                raw.kind = parse_type(v, &here, errs);
                raw.typed = true;
            }
            "$description" => match v {
                Json::String(s) => raw.description = s.clone(),
                other => errs.push(dtcg(here, format!("expected a string, found {}", other.type_name()))),
            },
            "$deprecated" => {}
            "$extensions" => {
                if let Some(modes) = v.get("mode") {
                    match modes {
                        Json::Object(m) => raw.modes = m.clone(),
                        other => errs.push(dtcg(
                            format!("{here}.mode"),
                            format!("expected an object, found {}", other.type_name()),
                        )),
                    }
                }
                if let Some(b) = v.get(EXT) {
                    raw.vangogh = parse_vangogh(b, &format!("{here}.{EXT}"), errs);
                }
            }
            k if k.starts_with('$') => errs.push(dtcg(here, format!("unsupported token property {k}"))),
            k => errs.push(dtcg(here, format!("a token cannot contain {k:?}; use a group with a $root token"))),
        }
    }
    out.push(raw);
}

fn string(j: &Json, at: &str, errs: &mut Vec<Error>) -> Option<String> {
    match j {
        Json::String(s) => Some(s.clone()),
        other => {
            errs.push(dtcg(at, format!("expected a string, found {}", other.type_name())));
            None
        }
    }
}

fn parse_vangogh(b: &Json, at: &str, errs: &mut Vec<Error>) -> VanGogh {
    let mut out = VanGogh::default();
    let Json::Object(entries) = b else {
        errs.push(dtcg(at, format!("expected an object, found {}", b.type_name())));
        return out;
    };
    for (k, v) in entries {
        let here = format!("{at}.{k}");
        match k.as_str() {
            "id" => out.id = string(v, &here, errs),
            "collection" => out.collection = string(v, &here, errs),
            "scopes" => match v {
                Json::Array(items) => {
                    out.scopes = Some(
                        items
                            .iter()
                            .enumerate()
                            .filter_map(|(i, s)| string(s, &format!("{here}[{i}]"), errs))
                            .collect(),
                    )
                }
                other => errs.push(dtcg(here, format!("expected an array, found {}", other.type_name()))),
            },
            "codeSyntax" => match v {
                Json::Object(items) => {
                    for (p, s) in items {
                        let Some(platform) = Platform::ALL.into_iter().find(|x| x.as_str() == p) else {
                            errs.push(dtcg(format!("{here}.{p}"), "unknown platform (web, ios, android)"));
                            continue;
                        };
                        if let Some(s) = string(s, &format!("{here}.{p}"), errs) {
                            out.code_syntax.insert(platform, s);
                        }
                    }
                }
                other => errs.push(dtcg(here, format!("expected an object, found {}", other.type_name()))),
            },
            _ => {}
        }
    }
    out
}

fn parse_collections(j: &Json, errs: &mut Vec<Error>) -> Vec<Collection> {
    let at = format!("(root).$extensions.{EXT}.collections");
    let Json::Array(items) = j else {
        errs.push(dtcg(at, format!("expected an array, found {}", j.type_name())));
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, c) in items.iter().enumerate() {
        let here = format!("{at}[{i}]");
        let field = |k: &str, errs: &mut Vec<Error>| match c.get(k) {
            Some(v) => string(v, &format!("{here}.{k}"), errs),
            None => {
                errs.push(dtcg(format!("{here}.{k}"), "missing"));
                None
            }
        };
        let (id, name, default_mode) = (field("id", errs), field("name", errs), field("defaultMode", errs));
        let modes = match c.get("modes") {
            Some(Json::Array(ms)) => ms
                .iter()
                .enumerate()
                .filter_map(|(mi, m)| {
                    let at = format!("{here}.modes[{mi}]");
                    let id = m.get("id").and_then(|v| string(v, &format!("{at}.id"), errs));
                    let name = m.get("name").and_then(|v| string(v, &format!("{at}.name"), errs));
                    match (id, name) {
                        (Some(id), Some(name)) => Some(Mode { id, name }),
                        _ => {
                            errs.push(dtcg(at, "a mode needs a string id and name"));
                            None
                        }
                    }
                })
                .collect(),
            _ => {
                errs.push(dtcg(format!("{here}.modes"), "expected an array of modes"));
                Vec::new()
            }
        };
        if let (Some(id), Some(name), Some(default_mode)) = (id, name, default_mode) {
            out.push(Collection { id, name, modes, default_mode, variables: Vec::new() });
        }
    }
    if items.is_empty() {
        errs.push(dtcg(at, "no collections"));
    }
    out
}

/// The collection of a DTCG file without vanGogh's extension.
fn foreign_collection(raws: &[Raw]) -> Collection {
    let mut modes: Vec<Mode> = Vec::new();
    for (name, _) in raws.iter().flat_map(|r| &r.modes) {
        if !modes.iter().any(|m| m.name == *name) {
            modes.push(Mode { id: name.clone(), name: name.clone() });
        }
    }
    if modes.is_empty() {
        modes.push(Mode { id: "Default".into(), name: "Default".into() });
    }
    Collection {
        id: "Tokens".into(),
        name: "Tokens".into(),
        default_mode: modes[0].id.clone(),
        modes,
        variables: Vec::new(),
    }
}

/// Each token's kind: its own or group `$type`, else (an alias) its target's.
fn infer_kinds(raws: &[Raw], errs: &mut Vec<Error>) -> Vec<Option<Kind>> {
    let mut by_name: HashMap<&str, &Raw> = HashMap::new();
    for r in raws {
        by_name.entry(r.name.as_str()).or_insert(r);
    }
    raws.iter()
        .map(|r| {
            // Follow untyped aliases (at most one step per token, so cycles end).
            let mut cur = r;
            for _ in 0..=raws.len() {
                if cur.typed {
                    break;
                }
                let Json::String(s) = &cur.value else { break };
                let Some(&t) = alias_name(s).and_then(|t| by_name.get(t.as_str())) else { break };
                cur = t;
            }
            let k = if cur.typed { cur.kind } else { None };
            if k.is_none() && !r.typed {
                errs.push(dtcg(
                    &r.at,
                    "no $type (on the token or a parent group), and $value is not an alias of a typed token",
                ));
            }
            k
        })
        .collect()
}

/// `{color.action.primary}` → `color/action/primary` (a trailing `.$root` names the group). A
/// DTCG alias is the whole string, one `{…}` with no braces inside.
fn alias_name(s: &str) -> Option<String> {
    let inner = s.strip_prefix('{')?.strip_suffix('}')?;
    if inner.is_empty() || inner.contains(['{', '}']) {
        return None;
    }
    let inner = inner.strip_suffix(".$root").unwrap_or(inner);
    Some(inner.replace('.', "/"))
}

fn parse_value(j: &Json, kind: Kind, at: &str, ids: &HashMap<String, String>) -> Result<Value, Error> {
    if let Json::String(s) = j
        && let Some(name) = alias_name(s)
    {
        return match ids.get(&name) {
            Some(id) => Ok(Value::Alias(id.clone())),
            None => Err(Error::UnknownAlias { at: at.into(), target: s.clone() }),
        };
    }
    if j.get("$ref").is_some() {
        return Err(dtcg(at, "$ref (JSON Pointer) aliases are not supported; use \"{group.token}\""));
    }
    parse_literal(j, kind, at, ids).map(Value::Literal)
}

fn parse_literal(j: &Json, kind: Kind, at: &str, ids: &HashMap<String, String>) -> Result<Literal, Error> {
    let expected = |what: &str| dtcg(at, format!("expected {what} for a {kind} token, found {}", describe(j)));
    let number = |j: &Json| match j {
        Json::Number(n) => Some(*n),
        _ => None,
    };
    Ok(match (kind, j) {
        (Kind::Color, Json::String(s)) => {
            Literal::Color(Color::from_hex(s).ok_or_else(|| expected("a color object or #hex string"))?)
        }
        (Kind::Color, Json::Object(_)) => {
            match j.get("colorSpace") {
                Some(Json::String(s)) if s == "srgb" => {}
                Some(Json::String(s)) => return Err(dtcg(at, format!("unsupported colorSpace {s:?} (only \"srgb\")"))),
                _ => return Err(dtcg(at, "a color needs \"colorSpace\": \"srgb\"")),
            }
            let comps = match j.get("components") {
                Some(Json::Array(c)) if c.len() == 3 => c.iter().map(number).collect::<Option<Vec<f64>>>(),
                _ => None,
            }
            .ok_or_else(|| dtcg(at, "\"components\" must be three numbers 0–1"))?;
            let alpha = match j.get("alpha") {
                None => 1.0,
                Some(a) => number(a).ok_or_else(|| dtcg(at, "\"alpha\" must be a number 0–1"))?,
            };
            Literal::Color(Color::rgba(comps[0] as f32, comps[1] as f32, comps[2] as f32, alpha as f32))
        }
        (Kind::Dimension, _) => {
            let (value, unit) =
                unit_value(j, &["px", "rem"]).ok_or_else(|| expected("{\"value\", \"unit\": \"px\"|\"rem\"}"))?;
            Literal::Dimension(Dimension {
                value,
                unit: if unit == "px" { DimensionUnit::Px } else { DimensionUnit::Rem },
            })
        }
        (Kind::Duration, _) => {
            let (value, unit) =
                unit_value(j, &["ms", "s"]).ok_or_else(|| expected("{\"value\", \"unit\": \"ms\"|\"s\"}"))?;
            Literal::Duration(Duration { value, unit: if unit == "ms" { DurationUnit::Ms } else { DurationUnit::S } })
        }
        (Kind::Number, Json::Number(n)) => Literal::Number(*n),
        (Kind::String, Json::String(s)) => Literal::String(s.clone()),
        (Kind::Boolean, Json::Bool(b)) => Literal::Boolean(*b),
        (Kind::FontFamily, Json::String(s)) => Literal::FontFamily(vec![s.clone()]),
        (Kind::FontFamily, Json::Array(items)) => Literal::FontFamily(
            items
                .iter()
                .map(|i| match i {
                    Json::String(s) => Some(s.clone()),
                    _ => None,
                })
                .collect::<Option<_>>()
                .ok_or_else(|| expected("a string or an array of strings"))?,
        ),
        (Kind::FontWeight, Json::Number(n)) => Literal::FontWeight(*n),
        (Kind::FontWeight, Json::String(s)) => Literal::FontWeight(font_weight(s).ok_or_else(|| {
            dtcg(at, format!("unknown font weight {s:?} (use 1–1000 or a DTCG weight name like \"bold\")"))
        })?),
        (Kind::Shadow, Json::Object(_)) => Literal::Shadow(vec![shadow(j, at, ids)?]),
        (Kind::Shadow, Json::Array(items)) => Literal::Shadow(
            items.iter().enumerate().map(|(i, s)| shadow(s, &format!("{at}[{i}]"), ids)).collect::<Result<_, _>>()?,
        ),
        (Kind::Typography, Json::Object(_)) => {
            let f = |name: &str, kind: Kind| field(j, name, kind, at, ids);
            Literal::Typography(Box::new(Typography {
                font_family: f("fontFamily", Kind::FontFamily)?,
                font_size: f("fontSize", Kind::Dimension)?,
                font_weight: f("fontWeight", Kind::FontWeight)?,
                letter_spacing: f("letterSpacing", Kind::Dimension)?,
                line_height: f("lineHeight", Kind::Number)?,
            }))
        }
        (Kind::Color, _) => return Err(expected("a color object or #hex string")),
        (Kind::Number, _) => return Err(expected("a number")),
        (Kind::String, _) => return Err(expected("a string")),
        (Kind::Boolean, _) => return Err(expected("true or false")),
        (Kind::FontFamily, _) => return Err(expected("a string or an array of strings")),
        (Kind::FontWeight, _) => return Err(expected("a number 1–1000 or a weight name")),
        (Kind::Shadow, _) => return Err(expected("a shadow object or an array of them")),
        (Kind::Typography, _) => return Err(expected("a typography object")),
    })
}

fn describe(j: &Json) -> String {
    match j {
        Json::String(s) => format!("{s:?}"),
        Json::Number(n) => n.to_string(),
        Json::Bool(b) => b.to_string(),
        other => other.type_name().into(),
    }
}

fn field(obj: &Json, name: &str, kind: Kind, at: &str, ids: &HashMap<String, String>) -> Result<Value, Error> {
    let at = format!("{at}.{name}");
    match obj.get(name) {
        Some(v) => parse_value(v, kind, &at, ids),
        None => Err(dtcg(at, "missing")),
    }
}

fn shadow(j: &Json, at: &str, ids: &HashMap<String, String>) -> Result<Shadow, Error> {
    if !matches!(j, Json::Object(_)) {
        return Err(dtcg(at, format!("expected a shadow object, found {}", j.type_name())));
    }
    let f = |name: &str, kind: Kind| field(j, name, kind, at, ids);
    Ok(Shadow {
        color: f("color", Kind::Color)?,
        offset_x: f("offsetX", Kind::Dimension)?,
        offset_y: f("offsetY", Kind::Dimension)?,
        blur: f("blur", Kind::Dimension)?,
        spread: f("spread", Kind::Dimension)?,
        inset: match j.get("inset") {
            None => false,
            Some(Json::Bool(b)) => *b,
            Some(_) => return Err(dtcg(format!("{at}.inset"), "expected true or false")),
        },
    })
}

/// `{"value": 16, "unit": "px"}` or the earlier `"16px"`, with `unit` one of `units`.
fn unit_value(j: &Json, units: &[&'static str]) -> Option<(f64, &'static str)> {
    match j {
        Json::Object(_) => {
            let value = match j.get("value")? {
                Json::Number(n) => *n,
                _ => return None,
            };
            let unit = match j.get("unit")? {
                Json::String(u) => units.iter().find(|x| **x == u)?,
                _ => return None,
            };
            Some((value, unit))
        }
        Json::String(s) => {
            // Longest unit first so "ms" is not read as "s".
            let mut sorted = units.to_vec();
            sorted.sort_by_key(|u| std::cmp::Reverse(u.len()));
            let unit = sorted.into_iter().find(|u| s.ends_with(u))?;
            let n: f64 = s[..s.len() - unit.len()].trim().parse().ok()?;
            n.is_finite().then_some((n, unit))
        }
        _ => None,
    }
}

/// DTCG font weight names.
fn font_weight(s: &str) -> Option<f64> {
    Some(match s {
        "thin" | "hairline" => 100.0,
        "extra-light" | "ultra-light" => 200.0,
        "light" => 300.0,
        "normal" | "regular" | "book" => 400.0,
        "medium" => 500.0,
        "semi-bold" | "demi-bold" => 600.0,
        "bold" => 700.0,
        "extra-bold" | "ultra-bold" => 800.0,
        "black" | "heavy" => 900.0,
        "extra-black" | "ultra-black" => 950.0,
        _ => return None,
    })
}
