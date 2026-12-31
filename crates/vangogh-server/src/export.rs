//! Moving files into and out of a project. Native renders use the same live document and blob store.
//!
//! Renders are serialized (H1.EXPq): one at a time per server, the rest wait their turn. A big
//! export takes seconds and hundreds of megabytes; several at once would only compete for them.

use crate::AppState;
use crate::error::{ApiError, ApiResult};
use tokio::sync::Semaphore;
use vangogh_render::{BlobDir, ImageFormat};
use vangogh_schema::NodeId;

pub(crate) mod http;
pub use http::{ExportImage, Format, export_image};

fn complete(images: &BlobDir, output: Vec<u8>) -> ApiResult<Vec<u8>> {
    if let Some((hash, reason)) = images.first_error() {
        let revision = hash.get(..12).unwrap_or("unknown");
        return Err(ApiError::new(
            axum::http::StatusCode::CONFLICT,
            "missing_asset",
            format!("Cannot export. Image {revision} {reason}. Check Project assets, restore the original revision from a backup or replace its image fill."),
        ).with("hash", hash));
    }
    Ok(output)
}

/// One native render at a time (images and PDFs).
static RENDERS: Semaphore = Semaphore::const_new(1);

/// Run a render on a blocking thread once no other render is running.
pub async fn serialized<T: Send + 'static>(render: impl FnOnce() -> ApiResult<T> + Send + 'static) -> ApiResult<T> {
    let _turn = RENDERS.acquire().await.map_err(|e| ApiError::internal(e.to_string()))?;
    tokio::task::spawn_blocking(render).await.map_err(|e| ApiError::internal(e.to_string()))?
}

enum Output {
    Image { format: ImageFormat, scale: f32 },
    Pdf { title: Option<String> },
}

async fn render(
    app: &AppState,
    id: &str,
    layers: Vec<String>,
    run: Option<String>,
    mut output: Output,
) -> ApiResult<Vec<u8>> {
    if layers.is_empty() || layers.len() > 500 {
        return Err(ApiError::bad_request("ids: 1–500 layers"));
    }
    if let Output::Image { scale, .. } = &output
        && !(scale.is_finite() && *scale > 0.0 && *scale <= 64.0)
    {
        return Err(ApiError::bad_request("scale: more than 0, at most 64"));
    }
    let ids: Vec<NodeId> = layers
        .iter()
        .map(|s| s.parse().map_err(|_| ApiError::bad_request(format!("{s:?} is not a layer id"))))
        .collect::<ApiResult<_>>()?;
    let open = app.hub.open(id).await?;
    let staged = match &run {
        Some(run) => Some(app.ai.external_view(&open, run, &ids).await?),
        None => None,
    };
    let snapshot = app.hub.document(&open).await;
    if let Output::Pdf { title } = &mut output
        && title.is_none()
    {
        *title = app.ws.file_meta(id).await.ok().map(|f| f.name);
    }
    let dir = app.ws.blobs_dir(id).await?;
    serialized(move || {
        let doc = match staged {
            Some(doc) => doc,
            None => vangogh_doc::Doc::from_document(snapshot).map_err(|e| ApiError::internal(e.to_string()))?,
        };
        if let Some(missing) = ids.iter().find(|i| doc.get(**i).is_none()) {
            return Err(ApiError::bad_request(format!("{missing} isn't in this file")));
        }
        let images = BlobDir::with_reader(dir, crate::blobs::read_image).with_carried(open.carried.clone());
        let rendered = match output {
            Output::Image { format, scale } => vangogh_render::render_with(&doc, &images, &ids, scale, format),
            Output::Pdf { title } => {
                vangogh_render::render_pdf_with(&doc, &images, &ids, title.as_deref().unwrap_or("vanGogh"))
            }
        }
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
        complete(&images, rendered)
    })
    .await
}

async fn import(
    app: &AppState,
    project_id: &str,
    name: Option<&str>,
    body: String,
) -> ApiResult<crate::model::FileMeta> {
    let name = name.map(str::trim).filter(|n| !n.is_empty()).unwrap_or("Imported");
    let name = name.strip_suffix(".vangogh").unwrap_or(name);
    let label = name.to_owned();
    let (doc, carried) = crate::workspace::blocking(move || {
        let (doc, mut carried) = vangogh_io::checked_unbundle(&body, &label)
            .map_err(|e| ApiError::bad_request(format!("not a valid vanGogh file: {e}")))?;
        carried.retain(|hash, _| doc.users_of(&vangogh_doc::Ref::Image(hash.clone())).next().is_some());
        Ok::<_, ApiError>((doc, carried))
    })
    .await?;
    if !carried.is_empty() {
        crate::assets::import_carried(app, project_id, carried).await?;
    }
    app.ws.create_file_from(project_id, name, doc.document()).await
}

async fn bundle(app: &AppState, id: &str) -> ApiResult<(String, Vec<u8>)> {
    let name = app.ws.file_meta(id).await?.name;
    let (document, carried) = app.hub.inspect_saved(id, |doc, carried| (doc.document().clone(), carried)).await?;
    let blobs = app.ws.blobs_dir(id).await?;
    let bytes = crate::workspace::blocking(move || -> ApiResult<Vec<u8>> {
        let doc = vangogh_doc::Doc::from_document(document).map_err(|e| ApiError::internal(e.message))?;
        let images = BlobDir::with_reader(blobs, crate::blobs::read_image).with_carried(carried);
        let portable = vangogh_io::bundle(&doc, |hash| images.read(hash));
        complete(&images, portable)
    })
    .await?;
    Ok((name, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn renders_run_one_at_a_time() {
        let running = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let jobs = (0..6).map(|i| {
            let (running, peak) = (running.clone(), peak.clone());
            tokio::spawn(serialized(move || {
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(20));
                running.fetch_sub(1, Ordering::SeqCst);
                Ok(i)
            }))
        });
        let mut done: Vec<i32> = Vec::new();
        for j in jobs.collect::<Vec<_>>() {
            done.push(j.await.unwrap().unwrap());
        }
        done.sort();
        assert_eq!(done, vec![0, 1, 2, 3, 4, 5], "every render ran");
        assert_eq!(peak.load(Ordering::SeqCst), 1, "never two at once");
    }
}
