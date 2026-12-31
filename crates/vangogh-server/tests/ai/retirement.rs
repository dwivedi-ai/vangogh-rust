//! Real editor sockets, isolated project folders and the simulated Codex
//! protocol peer. A pending approval must outlive a refused move. A finished
//! proposal must outlive a stale Stop request.
use super::codex::checkout;
use crate::support::{json_request, send, until, wait_for};
use serde_json::json;
use std::sync::Arc;
use vangogh_server::{ai::Reviewer, router, runs::RunStatus};

#[tokio::test]
async fn a_native_approval_survives_both_trash_attempts_until_the_editor_stops_it() {
    let dir = tempfile::tempdir().unwrap();
    let (state, mut ws, file) = checkout(dir.path()).await;
    let doc = state.hub.open(&file).await.unwrap();
    let project = state.ws.project_of_file(&file).await.unwrap();
    let app = router(state.clone());
    send(&mut ws, json!({"type":"ai.run","clientSeq":1,"prompt":"Ask permission"})).await;
    let started = until(&mut ws, |m| m["type"] == "ai.started").await;
    let id = started["runId"].as_str().unwrap();
    let requests = format!("/api/files/{file}/runs/{id}/requests");
    wait_for("a pending native command", async || json_request(&app, "GET", &requests, None).await.1[0].is_object())
        .await;
    let pending = json_request(&app, "GET", &requests, None).await.1;
    assert_eq!(pending[0]["method"], "item/commandExecution/requestApproval");
    assert_eq!(pending[0]["params"]["command"], "mkdir exports");
    let pid: i32 = std::fs::read_to_string(dir.path().join("Checkout/peer.pid")).unwrap().parse().unwrap();
    let parent = format!("/api/projects/{project}");
    for path in [format!("/api/files/{file}"), parent.clone()] {
        let (status, error) = json_request(&app, "DELETE", &path, None).await;
        assert_eq!(status, 409, "{error}");
        assert_eq!(error["error"]["code"], "run_active");
        assert!(Arc::ptr_eq(&doc, &state.hub.open(&file).await.unwrap()));
        assert!(!doc.is_closed());
        assert_eq!(json_request(&app, "GET", &requests, None).await.1, pending);
    }
    send(&mut ws, json!({"type":"ai.cancel","clientSeq":2,"runId":id})).await;
    let reply = until(&mut ws, |m| m["clientSeq"] == 2).await;
    assert_eq!(reply["type"], "ack", "{reply}");
    let stopped =
        until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["runId"] == id && m["run"]["status"] != "running").await;
    assert_eq!(stopped["run"]["status"], "cancelled", "{stopped}");
    assert_eq!(json_request(&app, "GET", &requests, None).await.1, json!([]));
    let stale = json!({"id":pending[0]["id"],"result":{"decision":"decline"}});
    assert_eq!(json_request(&app, "POST", &requests, Some(stale)).await.0, 409);
    assert!(!dir.path().join("Checkout/exports").exists());
    let (status, error) = json_request(&app, "DELETE", &parent, None).await;
    assert_eq!(status, 204, "{error}");
    assert!(doc.is_closed());
    assert_eq!(until(&mut ws, |m| m["type"] == "closed").await["reason"], "trashed");
    // SAFETY: signal zero checks the private peer's existence without signalling it.
    wait_for("retired project's provider to exit", async || unsafe { libc::kill(pid, 0) == -1 }).await;
}

#[tokio::test]
async fn late_stop_preserves_the_native_proposal_for_review_after_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let (state, mut ws, file) = checkout(dir.path()).await;
    let doc = state.hub.open(&file).await.unwrap();
    for seq in [1, 2] {
        send(&mut ws, json!({"type":"exec","clientSeq":seq,"command":"frame.create","args":{"device":"phone"}})).await;
        let ack = until(&mut ws, |m| m["clientSeq"] == seq).await;
        assert_eq!(ack["select"][0], format!("1:{seq}"));
    }
    let before = state.hub.document(&doc).await;
    send(&mut ws, json!({"type":"ai.run","clientSeq":3,"prompt":"Research and propose a total","scope":["1:1"]})).await;
    let review = until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["status"] != "running").await;
    assert_eq!(review["run"]["status"], "awaitingReview", "{review}");
    assert!(review["run"]["error"].is_null(), "{review}");
    assert_eq!(review["run"]["summary"], "Checked the proposal.");
    let id = review["run"]["runId"].as_str().unwrap();
    let draft = state.ws.drafts_dir(&file).await.unwrap().join(format!("{id}.json"));
    let saved = std::fs::read(&draft).unwrap();
    send(&mut ws, json!({"type":"ai.cancel","clientSeq":4,"runId":id})).await;
    let late = until(&mut ws, |m| m["clientSeq"] == 4).await;
    assert_eq!(late["type"], "reject");
    assert_eq!(late["error"]["code"], "invalid_state");
    assert_eq!(std::fs::read(&draft).unwrap(), saved);
    state.hub.close(&file).await.unwrap();
    let reopened = state.hub.open(&file).await.unwrap();
    assert!(!Arc::ptr_eq(&doc, &reopened));
    let joined = state.hub.join(&reopened).await;
    assert_eq!(joined.document.nodes, before.nodes);
    let run = joined.runs.iter().find(|run| run.run_id == id).unwrap();
    assert_eq!(run.status, RunStatus::AwaitingReview);
    assert_eq!(run.provider.as_deref(), Some("codex"));
    assert!(joined.drafts.iter().any(|d| d.run_id == id && d.preview.as_ref().is_some_and(|p| p.count > 0)));
    state.ai.accept_some(&reopened, joined.session, id, None, Reviewer::Person).await.unwrap();
    let applied = state.hub.document(&reopened).await;
    assert!(applied.nodes.values().any(|n| n.name == "Total"));
    state.hub.undo_redo_with(&reopened, joined.session, false, None).await.unwrap();
    assert_eq!(state.hub.document(&reopened).await.nodes, before.nodes);
}
