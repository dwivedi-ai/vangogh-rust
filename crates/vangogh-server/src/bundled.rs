//! Optional single-origin editor for distribution. The API router owns /api and all WebSockets.
use axum::{
    Router,
    http::{HeaderMap, StatusCode, Uri, header},
    middleware,
    response::{IntoResponse, Response},
    routing::get,
};

fn asset(path: &str) -> Option<(&'static str, &'static [u8])> {
    include!(concat!(env!("OUT_DIR"), "/editor.rs"))
}

async fn editor(uri: Uri, headers: HeaderMap) -> Response {
    let path = uri.path();
    let navigation = headers.get(header::ACCEPT).and_then(|v| v.to_str().ok()).is_some_and(|v| v.contains("text/html"));
    let file = match path.split('/').nth(1) {
        Some("api") => None,
        Some("assets" | "engine" | "layout") => asset(path),
        _ if path == "/" || navigation => asset("/index.html"),
        _ => None,
    };
    let Some((mime, bytes)) = file else { return StatusCode::NOT_FOUND.into_response() };
    let cache = if path.starts_with("/assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    ([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, cache), (header::X_CONTENT_TYPE_OPTIONS, "nosniff")], bytes)
        .into_response()
}

pub fn attach(api: Router) -> Router {
    api.fallback_service(get(editor).layer(middleware::from_fn(vangogh_server::guard::local_only)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    #[tokio::test]
    async fn production_shell_preserves_api_and_loopback_boundaries() {
        let app = attach(Router::new().route("/api/health", get(|| async { "ready" })));
        for (path, host, status, kind) in [
            ("/files/42?node=1:1", "localhost", 200, "text/html"),
            ("/api/health", "localhost", 200, "text/plain"),
            ("/api/missing", "localhost", 404, ""),
            ("/assets/absent.js", "localhost", 404, ""),
            ("/engine/vangogh_engine.wasm", "localhost", 200, "application/wasm"),
            ("/layout/vangogh_layout_bg.wasm", "localhost", 200, "application/wasm"),
            ("/", "example.org", 403, "application/json"),
        ] {
            let request = Request::builder()
                .uri(path)
                .header("host", host)
                .header("accept", "text/html")
                .body(Body::empty())
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), status, "{path}");
            if !kind.is_empty() {
                assert!(response.headers()["content-type"].to_str().unwrap().starts_with(kind), "{path}");
            }
        }
    }
}
