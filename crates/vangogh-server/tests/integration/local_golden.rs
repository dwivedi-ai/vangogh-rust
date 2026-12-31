//! Local mode must not change (PLAN-P5-P6 6.1): a scripted editing session leaves exactly the same
//! workspace tree, byte for byte, as it did before persistence moved behind `vangogh-store`.
//!
//! `tests/golden/local-workspace.txt` was produced by this test on the code *before* the storage
//! seam (commit 39641b7, `VANGOGH_GOLDEN_WRITE=1`); the test compares every run with it. Values that
//! differ between any two runs are normalized: ULIDs (`<ULID>`), RFC 3339 times (`<TIME>`) and
//! Unix-millisecond times (`<MS>`). Everything else — every path, every byte of every snapshot,
//! op log, session counter, history line, image and config — must match. The git version store
//! (`versions.git`) is listed but not compared: its objects are compressed and carry commit
//! times, and the seam doesn't touch it. The additions are an empty assets folder and a transient
//! .base matching the visible snapshot exactly while the log has outstanding transactions.

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::path::Path;
use tower::ServiceExt;
use vangogh_server::{AppState, router};

async fn call(app: &axum::Router, method: Method, uri: &str, body: Option<Body>, json: bool) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if json {
        req = req.header("content-type", "application/json");
    }
    let res = app.clone().oneshot(req.body(body.unwrap_or_else(Body::empty)).unwrap()).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap_or(Value::Null) })
}

async fn rest(app: &axum::Router, method: Method, uri: &str, body: Value) -> Value {
    let (s, v) = call(app, method, uri, Some(Body::from(body.to_string())), true).await;
    assert!(s.is_success(), "{uri}: {s} {v}");
    v
}

/// A 2×1 PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x7B, 0x40, 0xE8, 0xDD, 0x00, 0x00, 0x00, 0x0F, 0x49,
    0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0x08, 0x00, 0x00, 0x17, 0x00, 0x05, 0xFC, 0xB5,
    0x7F, 0x2D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn is_ulid_char(c: u8) -> bool {
    c.is_ascii_digit() || (c.is_ascii_uppercase() && !b"ILOU".contains(&c))
}

/// Replace what differs between runs: ULIDs, RFC 3339 times, Unix-millisecond times.
fn normalize(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    let boundary = |j: usize| j >= b.len() || !b[j].is_ascii_alphanumeric();
    while i < b.len() {
        let before_ok = i == 0 || !b[i - 1].is_ascii_alphanumeric();
        if before_ok
            && i + 26 <= b.len()
            && b[i..i + 26].iter().all(|c| is_ulid_char(*c))
            && boundary(i + 26)
            && b[i..i + 26].iter().any(u8::is_ascii_uppercase)
        {
            out.push_str("<ULID>");
            i += 26;
            continue;
        }
        // 2026-10-16T01:30:02.123456789Z
        if before_ok
            && i + 20 <= b.len()
            && b[i..i + 4].iter().all(u8::is_ascii_digit)
            && b[i + 4] == b'-'
            && b[i + 10] == b'T'
        {
            let mut j = i + 11;
            while j < b.len() && (b[j].is_ascii_digit() || b":.".contains(&b[j])) {
                j += 1;
            }
            if j < b.len() && b[j] == b'Z' {
                out.push_str("<TIME>");
                i = j + 1;
                continue;
            }
        }
        if before_ok && b[i].is_ascii_digit() {
            let mut j = i;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j - i == 13 && b[i] == b'1' {
                out.push_str("<MS>");
            } else {
                out.push_str(&text[i..j]);
            }
            i = j;
            continue;
        }
        let ch = text[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Every path under `root` (sorted, normalized) with its normalized content's hash and length.
fn manifest(root: &Path) -> Vec<String> {
    use sha2::Digest;
    let mut out = vec![];
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).unwrap().filter_map(Result::ok) {
            let path = e.path();
            let rel = normalize(&path.strip_prefix(root).unwrap().to_string_lossy());
            if e.file_type().unwrap().is_dir() {
                if path.file_name().is_some_and(|n| n == "versions.git") {
                    out.push(format!("{rel}/ (git, not compared)"));
                    continue;
                }
                out.push(format!("{rel}/"));
                stack.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                let content = match String::from_utf8(bytes.clone()) {
                    Ok(t) => normalize(&t).into_bytes(),
                    Err(_) => bytes,
                };
                let hash: String = sha2::Sha256::digest(&content).iter().take(8).map(|b| format!("{b:02x}")).collect();
                out.push(format!("{rel} {} {hash}", content.len()));
            }
        }
    }
    out.sort();
    out
}

/// The session: REST for the project index and images, the hub for edits (as the socket does).
async fn scripted_session(root: &Path) -> Vec<String> {
    // The server writes a snapshot after a 2 s quiet period. Every step below takes milliseconds
    // once fonts are loaded and text measured for the first time, so do that first, elsewhere:
    // the op log is then compared before any debounced snapshot.
    let warm = AppState::open(root.with_extension("warm-up")).await.unwrap();
    let p = warm.ws.create_project("Warm", "").await.unwrap();
    let f = warm.ws.create_file(&p.id, None).await.unwrap();
    let d = warm.hub.open(&f.id).await.unwrap();
    let s = warm.hub.join(&d).await.session;
    warm.hub.exec(&d, s, "text.create", json!({"x": 0, "y": 0, "characters": "Warm"}), None).await.unwrap();
    let mut stages = vec![];
    let state = AppState::open(root).await.unwrap();
    let app = router(state.clone());
    let p = rest(&app, Method::POST, "/api/projects", json!({"name": "Golden", "description": "6.1"})).await;
    let pid = p["id"].as_str().unwrap().to_string();
    let f = rest(&app, Method::POST, &format!("/api/projects/{pid}/files"), json!({"name": "Main"})).await;
    let fid = f["id"].as_str().unwrap().to_string();
    let (s, blob) = call(&app, Method::POST, &format!("/api/files/{fid}/blobs"), Some(Body::from(PNG)), false).await;
    assert_eq!(s, StatusCode::CREATED, "{blob}");
    let hash = blob["hash"].as_str().unwrap().to_string();

    let hub = state.hub.clone();
    let d = hub.open(&fid).await.unwrap();
    let s = hub.join(&d).await.session;
    let frame = hub.exec(&d, s, "frame.create", json!({"x": 0, "y": 0, "w": 400, "h": 300}), None).await.unwrap();
    let frame_id = frame.select.unwrap()[0].to_string();
    hub.exec(&d, s, "shape.createRectangle", json!({"parent": frame_id, "x": 10, "y": 20}), None).await.unwrap();
    hub.exec(&d, s, "text.create", json!({"parent": frame_id, "x": 10, "y": 200, "characters": "Golden"}), None)
        .await
        .unwrap();
    hub.exec(
        &d,
        s,
        "image.place",
        json!({"parent": frame_id, "hash": hash, "width": 2, "height": 1, "x": 50, "y": 50}),
        None,
    )
    .await
    .unwrap();
    hub.undo_redo_with(&d, s, false, None).await.unwrap();
    hub.undo_redo_with(&d, s, true, None).await.unwrap();
    stages.push(("1 edits in the op log", manifest(root)));

    hub.snapshot(&d).await.unwrap();
    stages.push(("2 snapshot", manifest(root)));

    hub.exec(&d, s, "shape.createRectangle", json!({"parent": frame_id, "x": 200, "y": 20}), None).await.unwrap();
    // A crash: the process goes without saving, and the next server recovers from the op log. The
    // first server lives on (its tasks hold it), so the next one runs on a copy of the folder.
    let root = &root.with_extension("after-crash");
    crate::copy_dir(state.ws.root(), root);
    let state2 = AppState::open(root).await.unwrap();
    let d2 = state2.hub.open(&fid).await.unwrap();
    let s2 = state2.hub.join(&d2).await.session;
    state2.hub.exec(&d2, s2, "shape.createRectangle", json!({"x": 600, "y": 0}), None).await.unwrap();
    stages.push(("3 recovered after a crash, edited", manifest(root)));

    let app2 = router(state2.clone());
    rest(&app2, Method::PATCH, &format!("/api/files/{fid}"), json!({"name": "Renamed"})).await;
    state2.hub.leave(&d2, s2).await; // the last client: snapshot
    let dup = rest(&app2, Method::POST, &format!("/api/files/{fid}/duplicate"), json!({})).await;
    let (st, _) =
        call(&app2, Method::DELETE, &format!("/api/files/{}", dup["id"].as_str().unwrap()), None, false).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    state2.hub.flush_all().await.unwrap();
    stages.push(("4 renamed, duplicated, trashed, flushed", manifest(root)));
    stages.into_iter().flat_map(|(name, lines)| std::iter::once(format!("## {name}")).chain(lines)).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scripted_session_leaves_the_same_workspace_as_before_the_storage_seam() {
    let dir = tempfile::tempdir().unwrap();
    let got = scripted_session(&dir.path().join("ws")).await.join("\n") + "\n";
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/local-workspace.txt");
    if std::env::var_os("VANGOGH_GOLDEN_WRITE").is_some() {
        std::fs::create_dir_all(golden.parent().unwrap()).unwrap();
        std::fs::write(&golden, &got).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&golden).unwrap();
    if got != want {
        let diff: Vec<String> = want
            .lines()
            .zip(got.lines())
            .filter(|(a, b)| a != b)
            .map(|(a, b)| format!("- {a}\n+ {b}"))
            .take(20)
            .collect();
        panic!(
            "the local workspace changed:\n{}\n(lines: want {}, got {})",
            diff.join("\n"),
            want.lines().count(),
            got.lines().count()
        );
    }
}
