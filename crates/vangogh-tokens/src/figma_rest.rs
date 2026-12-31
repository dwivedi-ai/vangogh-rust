//! Figma REST variables JSON: the response of `GET /v1/files/:key/variables/local`
//! (`{"status", "error", "meta": {"variableCollections": {…}, "variables": {…}}}`).
//!
//! Import only: vanGogh writes this JSON from the document's own variables
//! (`vangogh_commands::token_export::figma_variables_local`).
//!
//! Figma has four variable types, which are vanGogh's: `COLOR` ↔ color (`{r, g, b, a}`, 0–1),
//! `FLOAT` ↔ number, `STRING` ↔ string, `BOOLEAN` ↔ boolean. An alias is
//! `{"type": "VARIABLE_ALIAS", "id": …}`. Ids (collection, mode, variable) are kept as they are:
//! ids, names, modes and default mode, values and aliases, scopes, code syntax and descriptions.
//!
//! - **Scopes**: Figma's scope names pass through. `["ALL_SCOPES"]` (or no `scopes`) reads as
//!   unsaid; an empty list stays empty (the variable is offered nowhere).
//! - **Code syntax**: `WEB`, `iOS` and `ANDROID` map to the three platforms.
//! - **Not kept**: `key`, `remote`, `hiddenFromPublishing` and `deletedButReferenced` (such
//!   variables are imported like the others, so aliases to them still resolve).
//! - The `meta` object imports on its own too. Variables follow their collection's `variableIds`
//!   order, then file order.

use std::collections::BTreeMap;

use crate::Error;
use crate::json::Json;
use crate::model::*;

const ALIAS: &str = "VARIABLE_ALIAS";
const ALL_SCOPES: &str = "ALL_SCOPES";
const PLATFORMS: [(Platform, &str); 3] =
    [(Platform::Web, "WEB"), (Platform::Ios, "iOS"), (Platform::Android, "ANDROID")];

fn figma(at: impl Into<String>, message: impl Into<String>) -> Error {
    Error::Figma { at: at.into(), message: message.into() }
}

/// Import a Figma `GET /v1/files/:key/variables/local` response (or its `meta` object). The
/// result is validated.
pub fn from_figma_variables(text: &str) -> Result<TokenSet, Vec<Error>> {
    let root = Json::parse(text).map_err(|e| vec![figma("(root)", format!("invalid JSON: {e}"))])?;
    let (meta, prefix) = match root.get("meta") {
        Some(meta) => (meta, "meta."),
        None => (&root, ""),
    };
    let mut errs = Vec::new();
    let object = |key: &str, errs: &mut Vec<Error>| -> Vec<(String, Json)> {
        match meta.get(key) {
            Some(Json::Object(entries)) => entries.clone(),
            Some(other) => {
                errs.push(figma(format!("{prefix}{key}"), format!("expected an object, found {}", other.type_name())));
                Vec::new()
            }
            None => {
                errs.push(figma(
                    format!("{prefix}{key}"),
                    "missing (expected a GET /v1/files/:key/variables/local response or its meta object)",
                ));
                Vec::new()
            }
        }
    };
    let raw_collections = object("variableCollections", &mut errs);
    let raw_variables = object("variables", &mut errs);
    if !errs.is_empty() {
        return Err(errs);
    }

    let mut set = TokenSet::default();
    let mut order: Vec<Vec<String>> = Vec::new();
    for (key, c) in &raw_collections {
        let at = format!("{prefix}variableCollections.{key}");
        let r = Reader { obj: c, at: &at };
        let (Some(id), Some(name), Some(default_mode)) =
            (r.string("id", &mut errs), r.string("name", &mut errs), r.string("defaultModeId", &mut errs))
        else {
            continue;
        };
        let modes = r
            .array("modes", &mut errs)
            .iter()
            .enumerate()
            .filter_map(|(i, m)| {
                let r = Reader { obj: m, at: &format!("{at}.modes[{i}]") };
                Some(Mode { id: r.string("modeId", &mut errs)?, name: r.string("name", &mut errs)? })
            })
            .collect();
        let ids = match c.get("variableIds") {
            None => Vec::new(),
            Some(_) => r.array("variableIds", &mut errs).iter().filter_map(|j| str_of(j).map(String::from)).collect(),
        };
        set.collections.push(Collection { id, name, modes, default_mode, variables: Vec::new() });
        order.push(ids);
    }

    let mut parsed: Vec<(usize, Variable)> = Vec::new();
    for (key, v) in &raw_variables {
        let at = format!("{prefix}variables.{key}");
        let r = Reader { obj: v, at: &at };
        let (Some(id), Some(name), Some(cid), Some(resolved)) = (
            r.string("id", &mut errs),
            r.string("name", &mut errs),
            r.string("variableCollectionId", &mut errs),
            r.string("resolvedType", &mut errs),
        ) else {
            continue;
        };
        let Some(ci) = set.collections.iter().position(|c| c.id == cid) else {
            errs.push(figma(format!("{at}.variableCollectionId"), format!("unknown collection {cid:?}")));
            continue;
        };
        let kind = match resolved.as_str() {
            "COLOR" => Kind::Color,
            "FLOAT" => Kind::Number,
            "STRING" => Kind::String,
            "BOOLEAN" => Kind::Boolean,
            other => {
                errs.push(figma(
                    format!("{at}.resolvedType"),
                    format!("unknown type {other:?} (COLOR, FLOAT, STRING, BOOLEAN)"),
                ));
                continue;
            }
        };
        let mut values_by_mode = BTreeMap::new();
        match v.get("valuesByMode") {
            Some(Json::Object(entries)) => {
                for (mode, j) in entries {
                    match parse_value(j, kind, &format!("{at}.valuesByMode.{mode}")) {
                        Ok(value) => {
                            values_by_mode.insert(mode.clone(), value);
                        }
                        Err(e) => errs.push(e),
                    }
                }
            }
            _ => errs.push(figma(format!("{at}.valuesByMode"), "expected an object of mode id → value")),
        }
        let description = match v.get("description") {
            None => String::new(),
            Some(_) => r.string("description", &mut errs).unwrap_or_default(),
        };
        let scopes: Option<Vec<String>> = match v.get("scopes") {
            None => None,
            Some(_) => {
                let list: Vec<String> =
                    r.array("scopes", &mut errs).iter().filter_map(|j| str_of(j).map(String::from)).collect();
                (list != [ALL_SCOPES]).then_some(list)
            }
        };
        let mut code_syntax = BTreeMap::new();
        if let Some(cs) = v.get("codeSyntax") {
            let Json::Object(entries) = cs else {
                errs.push(figma(format!("{at}.codeSyntax"), "expected an object"));
                continue;
            };
            for (k, s) in entries {
                let platform = PLATFORMS.iter().find(|(_, key)| key == k).map(|(p, _)| *p);
                match (platform, str_of(s)) {
                    (Some(p), Some(s)) => {
                        code_syntax.insert(p, s.to_string());
                    }
                    (None, _) => {
                        errs.push(figma(format!("{at}.codeSyntax.{k}"), "unknown platform (WEB, iOS, ANDROID)"))
                    }
                    (_, None) => errs.push(figma(format!("{at}.codeSyntax.{k}"), "expected a string")),
                }
            }
        }
        parsed.push((ci, Variable { id, name, kind, values_by_mode, scopes, code_syntax, description }));
    }

    // Each collection's variables: its `variableIds` order first, then file order.
    for (ci, ids) in order.iter().enumerate() {
        let rank = |v: &Variable| ids.iter().position(|id| *id == v.id).unwrap_or(usize::MAX);
        let mut vars: Vec<Variable> = parsed.iter().filter(|(c, _)| *c == ci).map(|(_, v)| v.clone()).collect();
        vars.sort_by_key(rank); // stable: unlisted variables keep file order
        set.collections[ci].variables = vars;
    }
    if errs.is_empty() {
        set.validate()?;
        Ok(set)
    } else {
        Err(errs)
    }
}

fn str_of(j: &Json) -> Option<&str> {
    match j {
        Json::String(s) => Some(s),
        _ => None,
    }
}

/// Field access with errors that name the JSON location.
struct Reader<'a> {
    obj: &'a Json,
    at: &'a str,
}

impl Reader<'_> {
    fn string(&self, key: &str, errs: &mut Vec<Error>) -> Option<String> {
        match self.obj.get(key) {
            Some(Json::String(s)) => Some(s.clone()),
            Some(other) => {
                errs.push(figma(
                    format!("{}.{key}", self.at),
                    format!("expected a string, found {}", other.type_name()),
                ));
                None
            }
            None => {
                errs.push(figma(format!("{}.{key}", self.at), "missing"));
                None
            }
        }
    }

    fn array(&self, key: &str, errs: &mut Vec<Error>) -> Vec<Json> {
        match self.obj.get(key) {
            Some(Json::Array(items)) => items.clone(),
            Some(other) => {
                errs.push(figma(
                    format!("{}.{key}", self.at),
                    format!("expected an array, found {}", other.type_name()),
                ));
                Vec::new()
            }
            None => {
                errs.push(figma(format!("{}.{key}", self.at), "missing"));
                Vec::new()
            }
        }
    }
}

fn parse_value(j: &Json, kind: Kind, at: &str) -> Result<Value, Error> {
    if let Some(t) = j.get("type") {
        return match (str_of(t), j.get("id").and_then(str_of)) {
            (Some(ALIAS), Some(id)) => Ok(Value::Alias(id.into())),
            _ => Err(figma(at, "an alias is {\"type\": \"VARIABLE_ALIAS\", \"id\": \"VariableID:…\"}")),
        };
    }
    let found = || match j {
        Json::String(s) => format!("{s:?}"),
        Json::Number(n) => n.to_string(),
        Json::Bool(b) => b.to_string(),
        other => other.type_name().to_string(),
    };
    let lit = match (kind, j) {
        (Kind::Color, Json::Object(_)) => {
            let ch = |k: &str, default: Option<f64>| match j.get(k) {
                Some(Json::Number(n)) => Some(*n as f32),
                None => default.map(|d| d as f32),
                Some(_) => None,
            };
            match (ch("r", None), ch("g", None), ch("b", None), ch("a", Some(1.0))) {
                (Some(r), Some(g), Some(b), Some(a)) => Literal::Color(Color::rgba(r, g, b, a)),
                _ => return Err(figma(at, "a COLOR value is {\"r\", \"g\", \"b\", \"a\"} with numbers 0–1")),
            }
        }
        (Kind::Number, Json::Number(n)) => Literal::Number(*n),
        (Kind::String, Json::String(s)) => Literal::String(s.clone()),
        (Kind::Boolean, Json::Bool(b)) => Literal::Boolean(*b),
        _ => {
            let expected = match kind {
                Kind::Color => "a color {r, g, b, a}",
                Kind::Number => "a number",
                Kind::String => "a string",
                _ => "true or false",
            };
            return Err(figma(at, format!("expected {expected} or an alias, found {}", found())));
        }
    };
    Ok(Value::Literal(lit))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_name_the_location() {
        let text = r##"{"meta": {"variableCollections": {"C:1": {"id": "C:1", "name": "Theme",
            "modes": [{"modeId": "1:0", "name": "Light"}], "defaultModeId": "1:0"}},
            "variables": {"V:1": {"id": "V:1", "name": "bg", "variableCollectionId": "C:1",
            "resolvedType": "COLOR", "valuesByMode": {"1:0": "#fff"}},
            "V:2": {"id": "V:2", "name": "x", "variableCollectionId": "C:9", "resolvedType": "FLOAT",
            "valuesByMode": {}}}}}"##;
        let errs = from_figma_variables(text).unwrap_err();
        assert_eq!(
            crate::join_errors(&errs),
            "meta.variables.V:1.valuesByMode.1:0: expected a color {r, g, b, a} or an alias, found \"#fff\"\n\
             meta.variables.V:2.variableCollectionId: unknown collection \"C:9\""
        );
        let errs = from_figma_variables("{\"variables\": {}}").unwrap_err();
        assert!(crate::join_errors(&errs).starts_with("variableCollections: missing"));
    }
}
