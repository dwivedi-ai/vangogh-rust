//! A file's design system over REST (PLAN 5.10), in Figma's shapes so tools written for Figma's
//! API read vanGogh files as they are (D30):
//!
//! - `GET /api/files/:id/variables/local` — Figma's `GET /v1/files/:key/variables/local`;
//! - `GET /api/files/:id/styles`, `/components`, `/component_sets` — Figma's published-library
//!   lists (`GET /v1/files/:key/styles` …) for the file's local styles, main components and
//!   component sets;
//! - `GET /api/files/:id/tokens/export?format=…` — the variables (and token-shaped styles) as a
//!   token file: DTCG, Figma variables JSON, CSS, Tailwind v4 / v3, SwiftUI or Compose
//!   (`vangogh_commands::token_export` → `vangogh-tokens`);
//! - `POST /api/files/:id/tokens/import` — a token file as new collections, through the
//!   `variable.import` command: one undo step of the editing session that asks.
//!
//! Ids are vanGogh's (`"1:9"`; Figma would say `"VariableID:1:9"`), so they name the same nodes the
//! sync protocol and commands use. A key is the node id until libraries publish (5.9).

use crate::AppState;
use crate::error::{ApiError, ApiResult, Json};
use axum::extract::{Path, Query, State};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use ts_rs::TS;
use vangogh_commands::token_export::{TokenFormat, definitions, envelope, figma_variables_local, write};
use vangogh_commands::{CommandCtx, CommandError};
use vangogh_doc::Doc;
use vangogh_schema::{Node, NodeId, NodeKind, StyleType};
use vangogh_tokens as tk;

/// The routes (under `/api`).
pub fn routes() -> axum::Router<AppState> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/files/{id}/variables/local", get(get_variables_local))
        .route("/files/{id}/styles", get(get_styles))
        .route("/files/{id}/components", get(get_components))
        .route("/files/{id}/component_sets", get(get_component_sets))
        .route("/files/{id}/tokens/export", get(get_tokens_export))
        .route("/files/{id}/tokens/import", post(post_tokens_import))
}

/// `meta.styles` of Figma's `GET /v1/files/:key/styles`: the local styles in the sidebar's order.
pub fn styles(doc: &Doc, file_id: &str) -> Value {
    let list: Vec<Value> = definitions(doc, NodeKind::Style)
        .into_iter()
        .filter_map(|s| {
            let data = s.style.as_deref()?;
            Some(json!({
                "key": s.id.to_string(),
                "file_key": file_id,
                "node_id": s.id.to_string(),
                "style_type": match data.style_type {
                    StyleType::Fill => "FILL",
                    StyleType::Text => "TEXT",
                    StyleType::Effect => "EFFECT",
                    StyleType::Grid => "GRID",
                },
                "name": s.name,
                "description": data.description,
                "sort_position": s.index.0,
            }))
        })
        .collect();
    json!({ "styles": list })
}

/// Every node of `kind` on the pages, in layer order (pages first to last, top-down).
fn scene_nodes(doc: &Doc, kind: NodeKind) -> Vec<&Node> {
    let mut out = vec![];
    let mut stack: Vec<NodeId> = doc.pages().into_iter().rev().collect();
    while let Some(id) = stack.pop() {
        let Some(n) = doc.get(id) else { continue };
        if n.kind == kind {
            out.push(n);
        }
        // Instances' layers are copies of their main's; components inside them aren't mains.
        if n.kind != NodeKind::Instance {
            stack.extend(doc.children(id).iter().rev());
        }
    }
    out
}

/// Figma's `containing_frame`: the nearest frame or section around the node (its set's when it is
/// a variant), its page, and the component set it is a variant of.
fn containing_frame(doc: &Doc, n: &Node) -> Value {
    let mut out = serde_json::Map::new();
    let mut at = n.parent;
    let mut set = None;
    while let Some(id) = at {
        let Some(p) = doc.get(id) else { break };
        match p.kind {
            NodeKind::ComponentSet if set.is_none() && Some(id) == n.parent => set = Some(p),
            NodeKind::Frame | NodeKind::Section | NodeKind::Component | NodeKind::ComponentSet => {
                out.insert("nodeId".into(), json!(p.id.to_string()));
                out.insert("name".into(), json!(p.name));
                break;
            }
            NodeKind::Page => break,
            _ => {}
        }
        at = p.parent;
    }
    if let Some(page) = doc.page_of(n.id).and_then(|p| doc.get(p)) {
        out.insert("pageId".into(), json!(page.id.to_string()));
        out.insert("pageName".into(), json!(page.name));
    }
    if let Some(s) = set {
        out.insert("containingComponentSet".into(), json!({"nodeId": s.id.to_string(), "name": s.name}));
    }
    Value::Object(out)
}

/// `meta.components` (`kind` Component) or `meta.component_sets` (ComponentSet) of Figma's
/// published-component lists, for the file's main components.
pub fn components(doc: &Doc, file_id: &str, kind: NodeKind) -> Value {
    let list: Vec<Value> = scene_nodes(doc, kind)
        .into_iter()
        .map(|n| {
            let description = n.component.as_deref().map(|c| c.description.as_str()).unwrap_or_default();
            json!({
                "key": n.id.to_string(),
                "file_key": file_id,
                "node_id": n.id.to_string(),
                "name": n.name,
                "description": description,
                "containing_frame": containing_frame(doc, n),
            })
        })
        .collect();
    match kind {
        NodeKind::ComponentSet => json!({ "component_sets": list }),
        _ => json!({ "components": list }),
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportQuery {
    format: TokenFormat,
    /// SwiftUI / Compose: the mode per collection, `collectionId:modeId` pairs joined by `,`
    /// (ids are `session:counter`, so split each pair at its middle `:`); collections not named
    /// use their default mode.
    #[serde(default)]
    modes: Option<String>,
}

/// `GET /api/files/:id/tokens/export`.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TokenExport {
    pub format: TokenFormat,
    /// A file name for the download (`<file name>.tokens.json`, `Tokens.swift`, …).
    pub filename: String,
    pub media_type: String,
    pub text: String,
    /// What the file leaves out, and why (styles with no token form, typography fields DTCG has
    /// no place for, …).
    pub warnings: Vec<String>,
}

/// Parse `a:b:c:d,…` (collection id `a:b`, mode id `c:d`) into a mode selection.
fn parse_modes(s: &str) -> ApiResult<tk::ModeSelection> {
    let mut out = tk::ModeSelection::new();
    for pair in s.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let parts: Vec<&str> = pair.split(':').collect();
        let [a, b, c, d] = parts[..] else {
            return Err(ApiError::bad_request(format!(
                "modes: {pair:?} isn't collectionId:modeId (each id is session:counter)"
            )));
        };
        out.insert(format!("{a}:{b}"), format!("{c}:{d}"));
    }
    Ok(out)
}

/// The variables of a document as a token file (the work of `GET …/tokens/export`).
pub fn export(doc: &Doc, file_name: &str, format: TokenFormat, modes: &tk::ModeSelection) -> ApiResult<TokenExport> {
    let unprocessable =
        |code, message: String| ApiError::new(axum::http::StatusCode::UNPROCESSABLE_ENTITY, code, message);
    if format != TokenFormat::Figma
        && definitions(doc, NodeKind::VariableCollection).is_empty()
        && definitions(doc, NodeKind::Style).is_empty()
    {
        return Err(unprocessable("nothing_to_export", "this file has no variables or styles to export".into()));
    }
    let (text, warnings) = write(doc, format, modes).map_err(|e| {
        unprocessable(
            "invalid_tokens",
            format!("these variables can't be written as a token file:\n{}", tk::join_errors(&e)),
        )
    })?;
    let (suffix, media_type) = format.file();
    let filename = match format {
        TokenFormat::Swift | TokenFormat::Compose => suffix.to_string(),
        _ => format!("{file_name}{suffix}"),
    };
    Ok(TokenExport { format, filename, media_type: media_type.into(), text, warnings })
}

/// `GET /api/files/:id/variables/local`.
pub async fn get_variables_local(State(app): State<AppState>, Path(file_id): Path<String>) -> ApiResult<Json<Value>> {
    let d = app.hub.open(&file_id).await?;
    let meta = figma_variables_local(&d.state.lock().await.doc);
    Ok(Json(envelope(meta)))
}

/// `GET /api/files/:id/styles`.
pub async fn get_styles(State(app): State<AppState>, Path(file_id): Path<String>) -> ApiResult<Json<Value>> {
    let d = app.hub.open(&file_id).await?;
    let meta = styles(&d.state.lock().await.doc, &file_id);
    Ok(Json(envelope(meta)))
}

/// `GET /api/files/:id/components`.
pub async fn get_components(State(app): State<AppState>, Path(file_id): Path<String>) -> ApiResult<Json<Value>> {
    let d = app.hub.open(&file_id).await?;
    let meta = components(&d.state.lock().await.doc, &file_id, NodeKind::Component);
    Ok(Json(envelope(meta)))
}

/// `GET /api/files/:id/component_sets`.
pub async fn get_component_sets(State(app): State<AppState>, Path(file_id): Path<String>) -> ApiResult<Json<Value>> {
    let d = app.hub.open(&file_id).await?;
    let meta = components(&d.state.lock().await.doc, &file_id, NodeKind::ComponentSet);
    Ok(Json(envelope(meta)))
}

/// `GET /api/files/:id/tokens/export?format=dtcg|figma|css|tailwind4|tailwind3|swift|compose[&modes=…]`.
pub async fn get_tokens_export(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
    Query(q): Query<ExportQuery>,
) -> ApiResult<Json<TokenExport>> {
    let modes = parse_modes(q.modes.as_deref().unwrap_or_default())?;
    let name = app.ws.file_meta(&file_id).await?.name;
    let d = app.hub.open(&file_id).await?;
    // The set is small and quick to build; write it outside the lock.
    let doc = d.state.lock().await.doc.clone();
    crate::workspace::blocking(move || export(&doc, &name, q.format, &modes)).await.map(Json)
}

/// A token file to import (`variable.import`'s arguments) and the session whose undo history gets it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportBody {
    /// The editing session (`welcome.sessionId`).
    session: u32,
    /// `variable.import`'s arguments: `format`, and `text` or (DTCG) `files`.
    #[serde(flatten)]
    args: serde_json::Map<String, Value>,
}

/// `POST /api/files/:id/tokens/import`.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TokenImport {
    /// The transaction (one undo step of the session).
    pub tx_id: String,
    /// The new collections, in file order.
    pub collections: Vec<NodeId>,
    /// "Import 120 variables and 17 styles".
    pub label: String,
    /// Tokens left out, and why.
    pub warnings: Vec<String>,
    pub can_undo: bool,
    pub can_redo: bool,
}

/// `POST /api/files/:id/tokens/import` with `{session, format, text | files}` (see the
/// `variable.import` command): the tokens as new collections (and text / effect styles for
/// typography and shadows), one undoable change of that session.
pub async fn post_tokens_import(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
    Json(body): Json<ImportBody>,
) -> ApiResult<Json<TokenImport>> {
    let d = app.hub.open(&file_id).await?;
    let mut guard = d.state.lock().await;
    let st = &mut *guard;
    let s = st.sessions.get_mut(&body.session).ok_or_else(|| CommandError::new("no_session", "session has ended"))?;
    let planned = app.registry.plan(
        &mut CommandCtx::new(&st.doc, &mut s.ids, crate::docs::person(body.session)),
        "variable.import",
        Value::Object(body.args),
    )?;
    let collections = planned.select.unwrap_or_default();
    let label = planned.tx.label.clone();
    let committed = crate::docs::apply_ops_locked(&d, st, body.session, planned.tx.ops, &label).await?;
    Ok(Json(TokenImport {
        tx_id: committed.event.map(|e| e.tx.id.clone()).unwrap_or_default(),
        collections,
        label,
        warnings: planned.warnings,
        can_undo: committed.can_undo,
        can_redo: committed.can_redo,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_selections_split_at_the_middle_colon() {
        let m = parse_modes("1:2:1:3, 4:5:6:7").unwrap();
        assert_eq!(m["1:2"], "1:3");
        assert_eq!(m["4:5"], "6:7");
        assert!(parse_modes("1:2").is_err());
        assert!(parse_modes("").unwrap().is_empty());
    }
}
