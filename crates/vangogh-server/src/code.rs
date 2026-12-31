//! Generated code (`vangogh-codegen`) for Inspect ▸ Code: `GET /api/files/:fileId/code`.

use crate::AppState;
use crate::error::Json;
use crate::error::{ApiError, ApiResult};
use crate::wire::{CodeAsset, CodeAssetSource};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::Mutex;
use vangogh_codegen::{AssetSource, CodegenError, Options, Target};
use vangogh_schema::NodeId;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeQuery {
    pub node: String,
    /// html | tailwind | react (default) | swiftui | compose | ir.
    #[serde(default)]
    pub target: Option<String>,
    /// Web targets: `data-node-id` attributes, to map code back to layers.
    #[serde(default)]
    pub node_ids: bool,
}

/// `GET /api/files/:fileId/code?node=1:2&target=react&nodeIds=true` → `{ target, files: [{ path, contents }],
/// assets: [{ path, source }] }`: the code, and the images and font files a download puts beside it.
pub async fn code(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
    Query(q): Query<CodeQuery>,
) -> ApiResult<Json<crate::wire::GeneratedCode>> {
    let node: NodeId = q.node.parse().map_err(|_| ApiError::bad_request(format!("node: bad id {:?}", q.node)))?;
    let target: Target = q
        .target
        .as_deref()
        .unwrap_or("react")
        .parse()
        .map_err(|e: CodegenError| ApiError::bad_request(e.to_string()))?;
    let doc = app.hub.open(&file_id).await?;
    let st = doc.state.lock().await;
    // Stored geometry for now; the doc-model provider (auto layout as stacks) comes later.
    let ir = vangogh_codegen::lower(st.doc.document(), node, &vangogh_codegen::DocProvider).map_err(|e| match e {
        CodegenError::NodeNotFound(_) => ApiError::not_found(e.to_string()),
        e => ApiError::new(StatusCode::BAD_REQUEST, "not_renderable", e.to_string()),
    })?;
    drop(st);
    let uses = vangogh_codegen::font_uses(&ir);
    let fonts = tokio::task::spawn_blocking(move || crate::fonts::code_fonts(&uses))
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let image_types = image_types(&app, &file_id, &vangogh_codegen::image_hashes(&ir)).await;
    let opts = Options {
        node_ids: q.node_ids,
        fonts: fonts.files.iter().map(|(f, _)| f.clone()).collect(),
        unshared_fonts: fonts.notices,
        image_types,
        ..Options::default()
    };
    let files = vangogh_codegen::emit_files(&ir, target, &opts);
    let assets = vangogh_codegen::assets(&ir, target, &opts)
        .into_iter()
        .map(|a| CodeAsset {
            path: a.path,
            source: match a.source {
                AssetSource::Image { hash } => CodeAssetSource::Image { hash },
                AssetSource::Font { index } => {
                    let u = &fonts.files[index].1;
                    CodeAssetSource::Font { family: u.family.clone(), weight: u.weight, italic: u.italic }
                }
            },
        })
        .collect();
    Ok(Json(crate::wire::GeneratedCode { target, files, assets }))
}

/// Image file types by hash, read once per image (a hash always names the same bytes). An
/// image that can't be read keeps no type: its path is its hash alone.
async fn image_types(app: &AppState, file_id: &str, hashes: &[String]) -> BTreeMap<String, String> {
    static TYPES: Mutex<BTreeMap<String, &'static str>> = Mutex::new(BTreeMap::new());
    let mut out = BTreeMap::new();
    let mut project = None;
    for hash in hashes {
        let known = TYPES.lock().unwrap_or_else(|e| e.into_inner()).get(hash).copied();
        let ext = match known {
            Some(ext) => Some(ext),
            None => {
                if project.is_none() {
                    project = app.ws.project_of_file(file_id).await.ok();
                }
                let Some(p) = &project else { continue };
                let ext = match crate::blobs::get(&*app.storage.blobs, p, hash).await {
                    Ok((_, "image/png")) => Some("png"),
                    Ok((_, "image/jpeg")) => Some("jpg"),
                    Ok((_, "image/gif")) => Some("gif"),
                    Ok((_, "image/webp")) => Some("webp"),
                    _ => None,
                };
                if let Some(ext) = ext {
                    TYPES.lock().unwrap_or_else(|e| e.into_inner()).insert(hash.clone(), ext);
                }
                ext
            }
        };
        if let Some(ext) = ext {
            out.insert(hash.clone(), ext.to_string());
        }
    }
    out
}
