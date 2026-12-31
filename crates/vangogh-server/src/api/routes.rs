//! Application HTTP boundary. Mount each capability under the same origin and loopback checks.
use crate::{
    AppState, api, code, code_runs, design_sense, design_system, export, external, fonts, guard, lens, libraries, lint,
    live, research, restore_screen, thumbs, versions, ws,
};
use axum::Router;
use axum::routing::{delete, get, post};

pub fn router(state: AppState) -> Router {
    // No CORS: the editor is same-origin (served by this server, or through Vite's `/api` proxy in
    // development), so another app on a local port can't read the API from a browser.
    let api = workspace_routes()
        .merge(comment_routes())
        .merge(ai_routes())
        .merge(lens_routes())
        .merge(transfer_routes())
        .merge(lint_routes())
        .merge(version_routes())
        .merge(design_system::routes())
        .merge(libraries::routes());
    Router::new()
        .nest("/api", api.fallback(api::fallback))
        .layer(axum::middleware::from_fn_with_state(state.clone(), crate::workspace::settings::guard))
        .layer(axum::middleware::from_fn(guard::local_only))
        .with_state(state)
}

fn workspace_routes() -> Router<AppState> {
    Router::new()
        .route("/health", get(api::health))
        .route("/workspace", get(api::workspace))
        .route("/workspace/settings", get(crate::workspace::settings::get).put(crate::workspace::settings::put))
        .route("/workspace/reconnect", post(crate::workspace::settings::reconnect))
        .route("/workspace/cache/clear", post(crate::workspace::settings::clear_cache))
        .route("/workspace/restore", post(crate::workspace::backup::restore))
        .route("/profile", get(api::get_profile).patch(api::patch_profile))
        .route("/fonts", get(fonts::list_fonts))
        .route("/fonts/rescan", post(fonts::rescan_fonts))
        .route("/fonts/file", get(fonts::font_file))
        .route("/fonts/fallback", get(fonts::font_fallback))
        .route("/fonts/shareable", post(fonts::shareable_fonts))
        .route("/fonts/google", get(fonts::google_fonts))
        .route("/fonts/google/install", post(fonts::install_google))
        .route("/projects", get(api::list_projects).post(api::create_project))
        .route("/projects/open", post(api::open_folder))
        .route("/projects/{id}/backup", post(crate::workspace::backup::create))
        .route(
            "/projects/{id}/guidance",
            get(crate::guidance::get).put(crate::guidance::brief).post(crate::guidance::remember),
        )
        .route("/projects/{id}/guidance/{decision}", delete(crate::guidance::forget).patch(crate::guidance::edit))
        .route("/fs/dirs", get(api::list_dirs))
        .route("/reveal", post(api::reveal))
        .route("/projects/{id}", get(api::get_project).patch(api::patch_project).delete(api::delete_project))
        .route("/projects/{id}/files", post(api::create_file))
        .route(
            "/projects/{id}/assets",
            get(crate::assets::list)
                .post(crate::assets::import)
                .layer(axum::extract::DefaultBodyLimit::max(crate::blobs::MAX_BLOB_BYTES)),
        )
        .route("/projects/{id}/assets/{asset}", axum::routing::patch(crate::assets::credit))
        .route("/projects/{id}/assets/{asset}/reveal", post(crate::assets::reveal::asset))
        .route("/projects/{id}/assets/{asset}/restore", post(crate::assets::restore))
        .route("/projects/{id}/assets/{asset}/preview", get(crate::assets::preview))
        .route(
            "/projects/{id}/assets/{asset}/original",
            post(crate::assets::original).layer(axum::extract::DefaultBodyLimit::max(crate::blobs::MAX_BLOB_BYTES)),
        )
        .route("/projects/{id}/assets/{asset}/usage", get(crate::assets::usage))
        .route("/files", get(api::list_files))
        .route("/files/recent", get(api::recent_files))
        .route("/files/status", get(api::files_status))
        .route("/screens/recent", get(api::recent_screens))
        .route("/files/{id}", get(api::get_file).patch(api::patch_file).delete(api::delete_file))
        .route("/files/{id}/duplicate", post(api::duplicate_file))
        .route("/files/{id}/document", get(api::get_document))
        .route(
            "/files/{id}/blobs",
            post(api::put_blob).layer(axum::extract::DefaultBodyLimit::max(crate::blobs::MAX_BLOB_BYTES + 1024)),
        )
        .route("/files/{id}/blobs/{hash}", get(api::get_blob))
        .route("/files/{id}/sync", get(ws::sync))
        .route("/trash", get(api::list_trash).delete(api::empty_trash))
        .route("/trash/files/{id}", delete(api::purge_trashed_file))
        .route("/trash/files/{id}/restore", post(api::restore_trashed_file))
        .route("/trash/projects/{id}", delete(api::purge_trashed_project))
        .route("/trash/projects/{id}/restore", post(api::restore_trashed_project))
        .route("/activity", get(api::activity))
        .route("/files/{id}/history", get(api::file_history))
        .route("/files/{id}/thumbnail", get(thumbs::thumbnail))
        .route("/commands", get(api::commands))
}

fn comment_routes() -> Router<AppState> {
    Router::new()
        .route("/files/{id}/comments", get(api::list_comments).post(api::create_comment))
        .route("/files/{id}/comments/{tid}", axum::routing::patch(api::patch_thread).delete(api::delete_thread))
        .route("/files/{id}/comments/{tid}/replies", post(api::reply_comment))
        .route("/files/{id}/comments/{tid}/replies/{cid}", delete(api::delete_reply))
}

fn ai_routes() -> Router<AppState> {
    Router::new()
        .route("/projects/{id}/sessions", get(api::list_sessions).post(api::create_session))
        .route("/projects/{id}/sessions/{sid}", get(api::get_session).patch(api::patch_session))
        .route(
            "/projects/{id}/sessions/{sid}/working-note",
            get(crate::guidance::working::get).put(crate::guidance::working::edit),
        )
        .route(
            "/projects/{id}/sessions/{sid}/direction/{run}",
            post(api::resume_direction).delete(api::discard_direction),
        )
        .route("/projects/{id}/sessions/{sid}/fork", post(api::fork_session))
        .route("/projects/{id}/sessions/{sid}/handoff", post(api::session_handoff))
        .route("/projects/{id}/sessions/{sid}/continue", post(api::continue_session))
        .route("/sessions", get(api::all_sessions))
        .route("/sessions/active", get(api::active_sessions))
        .route("/files/{id}/comments/{tid}/ai", post(api::thread_ai))
        .route("/projects/{id}/skills", get(api::list_skills))
        .route("/projects/{id}/skills/{name}", get(api::get_skill).put(api::put_skill).delete(api::delete_skill))
        .route("/skills/validate", post(api::validate_skill))
        .route("/files/{id}/runs", get(external::waiting).post(external::start))
        .route("/files/{id}/runs/{rid}", get(api::get_run))
        .route("/files/{id}/runs/{rid}/conflicts", get(api::review_conflicts))
        .route("/files/{id}/runs/{rid}/requests", get(api::native_requests).post(api::native_reply))
        .route("/files/{id}/runs/{rid}/steer", post(api::steer))
        .route("/files/{id}/runs/{rid}/status", get(external::status))
        .route("/files/{id}/runs/{rid}/calls", post(external::calls))
        .route("/files/{id}/runs/{rid}/finish", post(external::finish))
        .route("/files/{id}/runs/{rid}/{decision}", post(external::review))
        .route("/files/{id}/sessions/{session}/decision", post(api::decision))
        .route("/ai/status", get(api::ai_status))
        .route("/ai/{runtime}/billing", post(api::configure_billing).layer(axum::extract::DefaultBodyLimit::max(4096)))
        .route("/ai/{runtime}/login", post(api::runtime_login).layer(axum::extract::DefaultBodyLimit::max(128)))
        .route("/ai/{runtime}/login/cancel", post(api::cancel_login))
        .route("/ai/pause", post(api::ai_pause))
        .route("/projects/{id}/ai-policy", get(api::get_ai_policy).put(api::put_ai_policy))
        .route("/files/{id}/research", post(research::start_session))
        .route("/files/{id}/research/{sid}/start", post(research::start_plan))
        .route("/projects/{id}/research/sessions/{sid}", get(research::get_session))
        .route("/projects/{id}/research/notes", get(research::list))
        .route("/projects/{id}/research/notes/{nid}", get(research::get_note).delete(research::delete_note))
}

fn lens_routes() -> Router<AppState> {
    Router::new()
        .route("/lens/probe", post(lens::probe_source))
        .route("/lens/open", post(lens::open))
        .route("/lens/runs", get(lens::list_runs))
        .route("/lens/runs/{id}", get(lens::get_run))
        .route("/lens/runs/{id}/url", post(lens::answer_url))
        .route("/lens/runs/{id}/cancel", post(lens::cancel))
        .route("/live/open", post(live::open))
        .route("/live/{id}", get(live::get))
        .route("/live/{id}/ping", post(live::ping))
        .route("/live/{id}/stop", post(live::stop))
        .route("/files/{id}/comments/fix", post(code_runs::fix))
        .route("/files/{id}/comments/{tid}/undo", post(code_runs::undo))
        .route("/files/{id}/code-runs/{rid}", get(code_runs::changes))
        .route("/files/{id}/codebase", get(code_runs::codebase))
}

fn transfer_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/projects/{id}/files/import",
            // A file with its images (base64): a bit more than the 64 MB of a document alone.
            post(api::import_file).layer(axum::extract::DefaultBodyLimit::max(256 * 1024 * 1024)),
        )
        .route("/files/{id}/export", post(export::export_image))
        .route("/files/{id}/export/pdf", post(api::export_pdf))
        .route("/files/{id}/export/vangogh", get(api::export_vangogh))
        .route("/files/{id}/code", get(code::code))
}

fn lint_routes() -> Router<AppState> {
    Router::new()
        .route("/files/{id}/lint", get(lint::lint_file))
        .route("/projects/{id}/lint-config", get(lint::get_config).put(lint::put_config))
        .route("/projects/{id}/design-sense", get(design_sense::get_config).put(design_sense::put_config))
}

fn version_routes() -> Router<AppState> {
    Router::new()
        .route("/files/{id}/versions", get(versions::list_file).post(versions::save))
        .route("/files/{id}/versions/{vid}", get(versions::get))
        .route("/files/{id}/versions/{vid}/content", get(versions::content))
        .route("/files/{id}/versions/{vid}/images/{hash}", get(versions::image))
        .route("/files/{id}/versions/{vid}/compare", get(versions::compare))
        .route("/files/{id}/versions/{vid}/restore", post(versions::restore))
        .route("/files/{id}/versions/{vid}/screens/{screen}", get(restore_screen::plan))
        .route("/files/{id}/versions/{vid}/screens/{screen}/restore", post(restore_screen::restore))
        .route("/files/{id}/named-versions", get(versions::file_names))
        .route("/projects/{id}/versions", get(versions::list_project))
        .route("/projects/{id}/versions/{vid}", delete(versions::purge))
        .route("/projects/{id}/named-versions", get(versions::project_names).post(versions::create_name))
        .route(
            "/projects/{id}/named-versions/{tag}",
            axum::routing::patch(versions::rename_name).delete(versions::delete_name),
        )
}
