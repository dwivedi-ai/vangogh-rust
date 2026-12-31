//! The server's memory after it reads a large file, in its own process so nothing else is measured.
#![cfg(all(target_os = "linux", target_env = "gnu"))]

use axum::{body::Body, http::Request};
use serde_json::json;
use tower::ServiceExt;
use vangogh_server::{AppState, memory, router};

fn resident_mb() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|l| l.starts_with("VmRSS:")).unwrap();
    line.split_whitespace().nth(1).unwrap().parse::<usize>().unwrap() / 1024
}

/// Home drew a closed 219 MB file's pictures and the server kept 5.7 GB (19 December 2026).
#[test]
fn home_pictures_of_a_large_closed_file_leave_no_memory_behind() {
    memory::limit_heaps();
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap().block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let (project, file, screens) = {
            let state = AppState::open(dir.path()).await.unwrap();
            let p = state.ws.create_project("P", "").await.unwrap();
            let f = state.ws.create_file(&p.id, Some("Large")).await.unwrap();
            let doc = state.hub.open(&f.id).await.unwrap();
            let s = state.hub.join(&doc).await.session;
            let rects = "<Rect x=4 y=4 w=20 h=20 fill=\"#1473E6\"/>".repeat(1500);
            let screen = |i| format!("<Screen name=\"S{i}\" device=\"phone\" x={} y=0>{rects}</Screen>", i * 500);
            for i in 0..8 {
                state.hub.exec(&doc, s, "markup.apply", json!({ "markup": screen(i) }), None).await.unwrap();
            }
            state.hub.snapshot(&doc).await.unwrap();
            let live = state.hub.document(&doc).await;
            let ids: Vec<String> = live
                .nodes
                .values()
                .filter(|n| n.name.starts_with('S') && n.name.len() == 2)
                .map(|n| n.id.to_string())
                .collect();
            (p.id, f.id, ids)
        };
        assert_eq!(screens.len(), 8, "{project}");

        // A server that has not opened the file, as after a restart.
        let app = router(AppState::open(dir.path()).await.unwrap());
        memory::give_back();
        let before = resident_mb();
        let pictures = screens.iter().map(|id| {
            let uri = format!("/api/files/{file}/thumbnail?node={id}");
            let app = app.clone();
            tokio::spawn(async move {
                app.oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap()).await.unwrap().status().as_u16()
            })
        });
        for picture in pictures.collect::<Vec<_>>() {
            assert_eq!(picture.await.unwrap(), 200);
        }
        let after = resident_mb();
        eprintln!("resident: {before} MB before, {after} MB after");
        assert!(after < before + 40, "{before} MB before Home's pictures, {after} MB after");
    });
}
