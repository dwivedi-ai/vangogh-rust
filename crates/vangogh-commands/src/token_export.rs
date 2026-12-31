//! Design tokens out (P5.7.2's export half; PLAN 5.10): a document's token set
//! ([`export_token_set`], `vangogh_doc::token_set`: its variables and token-shaped styles) as the
//! file for each [`TokenFormat`] ([`write`]), and its variables as Figma's
//! `GET /v1/files/:key/variables/local` JSON ([`figma_variables_local`]).

use serde_json::{Value, json};
use vangogh_doc::Doc;
pub use vangogh_doc::token_set::{Exported, STYLES_COLLECTION, enum_name, export_token_set};
use vangogh_schema::{Node, NodeKind, VariableValue};
use vangogh_tokens as tk;

/// The children of the document's `Definitions` node of one kind, in order.
pub fn definitions(doc: &Doc, kind: NodeKind) -> Vec<&Node> {
    let Some(defs) = doc.definitions() else { return vec![] };
    doc.children(defs).iter().filter_map(|id| doc.get(*id)).filter(|n| n.kind == kind).collect()
}

/// Figma's `{status, error, meta}` envelope.
pub fn envelope(meta: Value) -> Value {
    json!({ "status": 200, "error": false, "meta": meta })
}

/// `meta: {variableCollections, variables}` of Figma's `GET /v1/files/:key/variables/local`.
pub fn figma_variables_local(doc: &Doc) -> Value {
    let mut collections = serde_json::Map::new();
    let mut variables = serde_json::Map::new();
    for c in definitions(doc, NodeKind::VariableCollection) {
        let Some(data) = c.variable_collection.as_deref() else { continue };
        let vars: Vec<&Node> =
            doc.children(c.id).iter().filter_map(|id| doc.get(*id)).filter(|n| n.variable.is_some()).collect();
        collections.insert(
            c.id.to_string(),
            json!({
                "id": c.id.to_string(),
                "name": c.name,
                "key": c.id.to_string(),
                "modes": data.modes.iter().map(|m| json!({"modeId": m.mode_id.to_string(), "name": m.name})).collect::<Vec<_>>(),
                "defaultModeId": data.default_mode_id.to_string(),
                "remote": false,
                "hiddenFromPublishing": data.hidden_from_publishing,
                "variableIds": vars.iter().map(|v| v.id.to_string()).collect::<Vec<_>>(),
                "isExtension": false,
            }),
        );
        for n in vars {
            let v = n.variable.as_deref().expect("filtered above");
            let values: serde_json::Map<String, Value> = v
                .values_by_mode
                .iter()
                .map(|(mode, value)| {
                    let value = match value {
                        VariableValue::Alias(a) => json!({"type": "VARIABLE_ALIAS", "id": a.id.to_string()}),
                        VariableValue::Color(c) => json!({"r": c.r, "g": c.g, "b": c.b, "a": c.a}),
                        VariableValue::Boolean(b) => json!(b),
                        VariableValue::Float(x) => json!(x),
                        VariableValue::String(s) => json!(s),
                    };
                    (mode.to_string(), value)
                })
                .collect();
            let mut code_syntax = serde_json::Map::new();
            for (key, value) in
                [("WEB", &v.code_syntax.web), ("ANDROID", &v.code_syntax.android), ("iOS", &v.code_syntax.ios)]
            {
                if let Some(s) = value {
                    code_syntax.insert(key.into(), json!(s));
                }
            }
            variables.insert(
                n.id.to_string(),
                json!({
                    "id": n.id.to_string(),
                    "name": n.name,
                    "key": n.id.to_string(),
                    "variableCollectionId": c.id.to_string(),
                    "resolvedType": enum_name(&v.resolved_type),
                    "valuesByMode": values,
                    "remote": false,
                    "description": v.description,
                    "hiddenFromPublishing": v.hidden_from_publishing,
                    "scopes": v.scopes.iter().map(enum_name).collect::<Vec<_>>(),
                    "codeSyntax": code_syntax,
                    "deletedButReferenced": false,
                }),
            );
        }
    }
    json!({ "variableCollections": collections, "variables": variables })
}

/// A token file format (`GET /api/files/:id/tokens/export`, `vangogh tokens export`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, serde::Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TokenFormat {
    /// W3C Design Tokens JSON, one file (modes in `$extensions.mode`).
    Dtcg,
    /// Figma REST variables JSON (`GET /v1/files/:key/variables/local`).
    Figma,
    /// CSS custom properties (`:root` + a `[data-theme~=mode]` block per mode).
    Css,
    Tailwind4,
    Tailwind3,
    /// SwiftUI `extension Color` / `CGFloat`, aliases resolved in the chosen modes.
    Swift,
    /// Jetpack Compose `object Tokens`, aliases resolved in the chosen modes.
    Compose,
}

impl TokenFormat {
    /// File name suffix (a whole name for SwiftUI and Compose) and media type.
    pub fn file(self) -> (&'static str, &'static str) {
        match self {
            TokenFormat::Dtcg => (".tokens.json", "application/design-tokens+json"),
            TokenFormat::Figma => (".variables.json", "application/json"),
            TokenFormat::Css => (".tokens.css", "text/css"),
            TokenFormat::Tailwind4 => (".theme.css", "text/css"),
            TokenFormat::Tailwind3 => (".tailwind.config.js", "text/javascript"),
            TokenFormat::Swift => ("Tokens.swift", "text/x-swift"),
            TokenFormat::Compose => ("Tokens.kt", "text/x-kotlin"),
        }
    }
}

/// A document's variables (and token-shaped styles, see [`export_token_set`]) as a token file in
/// `format`, with what it leaves out; `Err` lists what keeps the set from being written (none for
/// Figma JSON, which is the document's variables as they are). `modes` picks the mode per
/// collection for SwiftUI and Compose (collection id → mode id; default modes otherwise).
pub fn write(
    doc: &Doc,
    format: TokenFormat,
    modes: &tk::ModeSelection,
) -> Result<(String, Vec<String>), Vec<tk::Error>> {
    if format == TokenFormat::Figma {
        let text = serde_json::to_string_pretty(&envelope(figma_variables_local(doc))).expect("JSON serializes");
        return Ok((text, vec![]));
    }
    let out = export_token_set(doc.document());
    let set = &out.set;
    let text = match format {
        TokenFormat::Dtcg => tk::to_dtcg(set),
        TokenFormat::Figma => unreachable!("written above"),
        TokenFormat::Css => tk::to_css(set),
        TokenFormat::Tailwind4 => tk::to_tailwind_v4(set),
        TokenFormat::Tailwind3 => tk::to_tailwind_v3(set),
        TokenFormat::Swift => tk::to_swiftui(set, modes),
        TokenFormat::Compose => tk::to_compose(set, modes, "Tokens"),
    }?;
    Ok((text, out.warnings))
}
