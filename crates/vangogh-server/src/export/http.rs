//! HTTP request validation, download names, content types and caching.
use super::{Output, render};
use crate::AppState;
use crate::error::{ApiError, ApiResult, Json};
use crate::model::FileMeta;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use vangogh_render::ImageFormat;

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Png,
    Jpg,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExportImage {
    /// Layers drawn together into one image (their export bounds' union), bottom first.
    ids: Vec<String>,
    format: Format,
    /// Pixels per layer unit (Figma's 0.5×–4×; any value within the size limits).
    #[serde(default = "one")]
    scale: f32,
    /// Export the design as this outside agent's run leaves it, reviewed or not.
    #[serde(default)]
    run: Option<String>,
}

fn one() -> f32 {
    1.0
}

/// `POST /api/files/:id/export` `{ids, format: "png" | "jpg", scale}` → the image.
pub async fn export_image(
    State(app): State<AppState>,
    Path(id): Path<String>,
    axum::Json(body): axum::Json<ExportImage>,
) -> ApiResult<Response> {
    let (format, mime) = match body.format {
        Format::Png => (ImageFormat::Png, "image/png"),
        Format::Jpg => (ImageFormat::Jpg, "image/jpeg"),
    };
    let image = render(&app, &id, body.ids, body.run, Output::Image { format, scale: body.scale }).await?;
    Ok(([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "no-store")], image).into_response())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExportPdf {
    /// Layers to export, one page each (in this order).
    ids: Vec<String>,
    /// Document title (default: the file's name).
    title: Option<String>,
    /// As in [`ExportImage`].
    #[serde(default)]
    run: Option<String>,
}

/// `POST /api/files/:id/export/pdf`: a vector PDF of layers, one page per layer, drawn by the
/// native Skia renderer (fonts embedded, images from the project's blob store).
pub async fn export_pdf(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<ExportPdf>,
) -> ApiResult<Response> {
    let pdf = render(&app, &id, body.ids, body.run, Output::Pdf { title: body.title }).await?;
    Ok(([(header::CONTENT_TYPE, "application/pdf")], pdf).into_response())
}

#[derive(Deserialize, Default)]
pub struct ImportQuery {
    name: Option<String>,
}

/// Import a `.vangogh` file (its JSON as the body) as a new file in the project. The document is
/// migrated and validated first; invalid files are rejected with the reason.
pub async fn import_file(
    State(app): State<AppState>,
    Path(project_id): Path<String>,
    Query(q): Query<ImportQuery>,
    headers: axum::http::HeaderMap,
    body: String,
) -> ApiResult<(StatusCode, Json<FileMeta>)> {
    // A JSON content type forces a CORS preflight for cross-site callers (H1 S4).
    let json = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(';').next().is_some_and(|t| t.trim().eq_ignore_ascii_case("application/json")));
    if !json {
        return Err(ApiError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "send the file as application/json",
        ));
    }
    let file = super::import(&app, &project_id, q.name.as_deref(), body).await?;
    Ok((StatusCode::CREATED, Json(file)))
}

/// `GET /api/files/:id/export/vangogh`: the file as a `.vangogh` file to take elsewhere, with the
/// images it uses (P3.4d).
pub async fn export_vangogh(State(app): State<AppState>, Path(id): Path<String>) -> ApiResult<Response> {
    let (name, bytes) = super::bundle(&app, &id).await?;
    let file_name: String =
        name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '-' }).collect();
    let disposition = format!("attachment; filename=\"{file_name}.vangogh\"");
    Ok(([(header::CONTENT_TYPE, "application/json".to_string()), (header::CONTENT_DISPOSITION, disposition)], bytes)
        .into_response())
}

/// `POST /api/files/:id/blobs`: store an image (raw bytes) in the file's project.
pub async fn put_blob(
    State(app): State<AppState>,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> ApiResult<(StatusCode, Json<crate::blobs::BlobInfo>)> {
    let project = app.ws.project_of_file(&id).await?;
    Ok((StatusCode::CREATED, Json(crate::blobs::put(&*app.storage.blobs, &project, &body).await?)))
}

/// `GET /api/files/:id/blobs/:hash`: an image of the file's project (cached forever: content-addressed).
pub async fn get_blob(State(app): State<AppState>, Path((id, hash)): Path<(String, String)>) -> ApiResult<Response> {
    let project = app.ws.project_of_file(&id).await?;
    let (bytes, mime) = match crate::blobs::get(&*app.storage.blobs, &project, &hash).await {
        Ok(image) => image,
        Err(error) if error.status != StatusCode::BAD_REQUEST => {
            // A copied or read-only file may be the only source of this
            // revision. Its unreferenced originals stay private to that file.
            let image = app
                .hub
                .inspect_saved(&id, move |doc, carried| {
                    let bytes = carried.get(&hash)?;
                    doc.users_of(&vangogh_doc::Ref::Image(hash)).next()?;
                    Some((bytes.clone(), crate::blobs::sniff(bytes)?))
                })
                .await?;
            image.ok_or(error)?
        }
        Err(error) => return Err(error),
    };
    Ok(([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "public, max-age=31536000, immutable")], bytes)
        .into_response())
}
