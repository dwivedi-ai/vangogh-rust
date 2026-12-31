//! WebSocket sync (`/api/files/{id}/sync`). See docs/api/local-server-api.md.

use crate::AppState;
use crate::ai::{DecisionKind, RunRequest};
use crate::docs::{AppliedEvent, Committed, DocEvent, OpenDoc, UndoStep};
use crate::wire::{CloseReason, ServerMessage};
use axum::extract::ws::{Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::response::Response;
use futures::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::broadcast::error::RecvError;
use vangogh_commands::CommandError;

/// Every message a client sends on the sync socket (generated for the web as `ClientMessage`).
#[derive(Deserialize, ts_rs::TS)]
#[serde(tag = "type", rename_all = "camelCase")]
#[ts(export, rename = "ClientMessage")]
enum ClientMsg {
    #[serde(rename_all = "camelCase")]
    Exec {
        #[ts(type = "number")]
        client_seq: u64,
        command: String,
        #[serde(default)]
        #[ts(optional, type = "unknown")]
        args: Value,
        /// Fold into the previous undo step when it had the same key and was within 1 s.
        #[serde(default)]
        #[ts(optional)]
        merge_key: Option<String>,
        /// Fold into the open undo step of the same group, whatever the time (one gesture made of
        /// several commands). Takes precedence over `merge_key`.
        #[serde(default)]
        #[ts(optional)]
        undo_group: Option<String>,
        /// The client's selection before the change: undoing it gives it back (Figma).
        #[serde(default)]
        #[ts(optional)]
        selection: Option<Vec<vangogh_schema::NodeId>>,
    },
    /// Revert the open undo group and forget it (a new text layer left empty).
    #[serde(rename_all = "camelCase")]
    DiscardGroup {
        #[ts(type = "number")]
        client_seq: u64,
        group: String,
    },
    #[serde(rename_all = "camelCase")]
    Undo {
        #[ts(type = "number")]
        client_seq: u64,
        /// The client's selection now: redoing this undo gives it back.
        #[serde(default)]
        #[ts(optional)]
        selection: Option<Vec<vangogh_schema::NodeId>>,
    },
    #[serde(rename_all = "camelCase")]
    Redo {
        #[ts(type = "number")]
        client_seq: u64,
    },
    /// A pure selection change, as an undo step: `before` → `selection` (UF2.24).
    #[serde(rename_all = "camelCase")]
    Select {
        #[ts(type = "number")]
        client_seq: u64,
        before: Vec<vangogh_schema::NodeId>,
        selection: Vec<vangogh_schema::NodeId>,
    },
    Ping,
    #[serde(rename = "disk.keepBoth", rename_all = "camelCase")]
    KeepBoth {
        #[ts(type = "number")]
        client_seq: u64,
        revision: String,
    },
    /// Retry a pending snapshot without authorizing any overwrite.
    #[serde(rename = "disk.retry", rename_all = "camelCase")]
    RetrySave {
        #[ts(type = "number")]
        client_seq: u64,
    },
    #[serde(rename = "ai.preview", rename_all = "camelCase")]
    AiPreview {
        #[ts(type = "number")]
        client_seq: u64,
        run_id: String,
    },
    #[serde(rename = "ai.run", rename_all = "camelCase")]
    AiRun {
        #[ts(type = "number")]
        client_seq: u64,
        prompt: String,
        // Optional defaults for this request. Never echoed in run events.
        #[ts(optional)]
        personal: Option<vangogh_ai::personal::PersonalDefaults>,
        #[serde(default)]
        #[ts(optional, as = "Option<Vec<vangogh_schema::NodeId>>")]
        scope: Vec<vangogh_schema::NodeId>,
        #[ts(optional)]
        model: Option<String>,
        #[ts(optional)]
        effort: Option<String>,
        #[ts(optional)]
        provider: Option<String>,
        /// vanGogh session to continue (a new one is created when absent).
        #[ts(optional)]
        session_id: Option<String>,
        /// Skill to follow (`/name`).
        #[serde(default)]
        #[ts(optional)]
        skill: Option<String>,
        /// The scope shown to the person who launched the skill.
        #[ts(optional)]
        skill_scope: Option<vangogh_ai::SkillScope>,
        /// suggest (default) | apply
        #[serde(default)]
        #[ts(optional)]
        mode: Option<crate::runs::RunMode>,
        /// Queue a second suggestion in this same conversation.
        #[ts(optional)]
        next_direction: Option<String>,
        /// Attached images (blob hashes).
        #[serde(default)]
        #[ts(optional, as = "Option<Vec<String>>")]
        images: Vec<String>,
    },
    #[serde(rename = "ai.accept", rename_all = "camelCase")]
    AiAccept {
        #[ts(type = "number")]
        client_seq: u64,
        run_id: String,
        /// Accept only these changes (the rest stays reviewable).
        #[serde(default)]
        #[ts(optional)]
        only: Option<Vec<vangogh_doc::Pick>>,
    },
    #[serde(rename = "ai.reject", rename_all = "camelCase")]
    AiReject {
        #[ts(type = "number")]
        client_seq: u64,
        run_id: String,
        /// Reject only these changes (the rest stays reviewable).
        #[serde(default)]
        #[ts(optional)]
        only: Option<Vec<vangogh_doc::Pick>>,
    },
    /// Undo an applied AI run as one step.
    #[serde(rename = "ai.revert", rename_all = "camelCase")]
    AiRevert {
        #[ts(type = "number")]
        client_seq: u64,
        run_id: String,
    },
    #[serde(rename = "ai.cancel", rename_all = "camelCase")]
    AiCancel {
        #[ts(type = "number")]
        client_seq: u64,
        run_id: String,
    },
}

impl ClientMsg {
    fn write_sequence(&self) -> Option<u64> {
        match self {
            Self::Exec { client_seq, .. }
            | Self::DiscardGroup { client_seq, .. }
            | Self::Undo { client_seq, .. }
            | Self::Redo { client_seq, .. }
            | Self::KeepBoth { client_seq, .. }
            | Self::RetrySave { client_seq }
            | Self::AiAccept { client_seq, .. }
            | Self::AiReject { client_seq, .. }
            | Self::AiRevert { client_seq, .. } => Some(*client_seq),
            Self::Select { .. } | Self::Ping | Self::AiPreview { .. } | Self::AiRun { .. } | Self::AiCancel { .. } => {
                None
            }
        }
    }
}

/// `?resume=<session>`: a reconnecting client's editing session, to keep its undo history.
#[derive(Deserialize)]
pub struct SyncQuery {
    resume: Option<u32>,
}

pub async fn sync(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
    Query(q): Query<SyncQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    use axum::response::IntoResponse;
    let doc = match app.hub.open(&file_id).await {
        Ok(d) => d,
        Err(e) => return e.into_response(),
    };
    ws.on_upgrade(move |socket| session(app, doc, socket, q))
}

fn text(v: Value) -> Message {
    Message::Text(Utf8Bytes::from(v.to_string()))
}

fn send(m: ServerMessage) -> Message {
    Message::Text(serde_json::to_string(&m).expect("server messages serialize").into())
}

fn reject(client_seq: u64, e: &CommandError) -> Message {
    send(ServerMessage::Reject { client_seq, error: e.clone() })
}

/// An ack that changed no layer: `can` = (canUndo, canRedo) when the history changed.
fn plain_ack(client_seq: u64, can: Option<(bool, bool)>) -> ServerMessage {
    ServerMessage::Ack {
        client_seq,
        tx_id: None,
        select: None,
        can_undo: can.map(|c| c.0),
        can_redo: can.map(|c| c.1),
        merged: false,
        restore_selection: None,
    }
}

/// An accept carries a commit. Rejections and cancellations carry a plain acknowledgement.
fn run_reply(client_seq: u64, result: Result<Option<Committed>, CommandError>) -> Message {
    match result {
        Ok(Some(commit)) => text(ack(client_seq, &commit)),
        Ok(None) => send(plain_ack(client_seq, None)),
        Err(e) => reject(client_seq, &e),
    }
}

fn ack(client_seq: u64, c: &Committed) -> Value {
    ServerMessage::Ack {
        client_seq,
        tx_id: c.event.as_ref().map(|e| e.tx.id.clone()),
        select: c.select.clone(),
        can_undo: Some(c.can_undo),
        can_redo: Some(c.can_redo),
        merged: c.merged,
        restore_selection: c.restore.clone(),
    }
    .json()
}

type Sink = futures::stream::SplitSink<WebSocket, Message>;

// Fair selection lets applied events drain even during a burst of commands.
async fn session(app: AppState, doc: Arc<OpenDoc>, socket: WebSocket, query: SyncQuery) {
    let (mut tx, mut rx) = socket.split();
    let resume = query.resume;
    let joined = app.hub.join_resuming(&doc, resume).await;
    let sid = joined.session;
    let mut events = joined.events;
    let welcome = ServerMessage::Welcome {
        session_id: sid,
        version: joined.version,
        document: joined.document,
        can_undo: joined.can_undo,
        can_redo: joined.can_redo,
        runs: joined.runs,
        disk_conflict: joined.disk_conflict,
        journal_issue: joined.journal_issue,
        drafts: joined.drafts,
    };
    if tx.send(send(welcome)).await.is_err() {
        app.hub.leave(&doc, sid).await;
        return;
    }
    if joined.closed {
        // Trashed between resolving the file and the upgrade.
        let _ = tx.send(send(ServerMessage::Closed { reason: CloseReason::Trashed })).await;
        let _ = tx.send(Message::Close(None)).await;
        app.hub.leave(&doc, sid).await;
        return;
    }
    if resume.is_none()
        && doc.check_write().await.is_ok()
        && let Err(e) = app.ws.mark_opened(&doc.file_id).await
    {
        tracing::warn!(error = %e, "could not record the opened file");
    }
    tracing::info!(file_id = doc.file_id, session = sid, "client joined");
    // Acks wait until this socket has forwarded the matching `applied`, so order is guaranteed.
    let mut pending_acks: HashMap<String, Value> = HashMap::new();
    // A decision publishes both document and draft events. Send its reply after this
    // socket has forwarded the events already queued when the decision completed.
    let mut decision_reply: Option<(usize, Message)> = None;
    loop {
        if matches!(decision_reply, Some((0, _))) {
            let (_, reply) = decision_reply.take().unwrap();
            if tx.send(reply).await.is_err() {
                break;
            }
        }
        tokio::select! {
            msg = rx.next(), if decision_reply.is_none() => {
                let Some(Ok(msg)) = msg else { break };
                let raw = match msg {
                    Message::Text(t) => t.to_string(),
                    Message::Close(_) => break,
                    _ => continue,
                };
                let parsed: ClientMsg = match serde_json::from_str(&raw) {
                    Ok(m) => m,
                    Err(e) => {
                        let _ = tx.send(send(ServerMessage::Error { error: CommandError::new("bad_message", e.to_string()) })).await;
                        continue;
                    }
                };
                // The volume can disappear or lose write access while a tab
                // is open. Selection, heartbeat and stopping a job must still
                // work. Run preparation checks every entry point separately.
                if let Some(seq) = parsed.write_sequence()
                    && let Err(e) = doc.check_write().await
                {
                    if tx.send(reject(seq, &CommandError::new(&e.code, e.message))).await.is_err() {
                        break;
                    }
                    continue;
                }
                let (seq, result) = match parsed {
                    ClientMsg::Ping => { let _ = tx.send(send(ServerMessage::Pong)).await; continue; }
                    ClientMsg::KeepBoth { client_seq, .. } | ClientMsg::RetrySave { client_seq } => {
                        let save = if let ClientMsg::KeepBoth { revision, .. } = parsed {
                            app.hub.keep_both(&doc, &revision).await
                        } else {
                            app.hub.snapshot(&doc).await
                        };
                        let reply = match save {
                            Ok(()) => send(plain_ack(client_seq, None)),
                            Err(e) => reject(client_seq, &CommandError::new(&e.code, e.message)),
                        };
                        decision_reply = Some((events.len(), reply));
                        continue;
                    }
                    ClientMsg::Select { client_seq, before, selection } => {
                        let reply = match app.hub.select(&doc, sid, before, selection).await {
                            Ok(can) => send(plain_ack(client_seq, Some(can))),
                            Err(e) => reject(client_seq, &e),
                        };
                        if tx.send(reply).await.is_err() { break; }
                        continue;
                    }
                    ClientMsg::AiPreview { client_seq, run_id } => {
                        let reply = match doc.selected_preview(&run_id).await {
                            Ok(Some(draft)) => send(ServerMessage::AiPreview { client_seq, draft }),
                            Ok(_) => reject(client_seq, &CommandError::new("not_found", "This suggestion is no longer pending.")),
                            Err(e) => reject(client_seq, &e),
                        };
                        // Order this reply after any decisions that changed the preview.
                        decision_reply = Some((events.len(), reply));
                        continue;
                    }
                    ClientMsg::AiRun { client_seq, prompt, personal, scope, model, effort, provider, session_id, skill, skill_scope, mode, images, next_direction } => {
                        let req = RunRequest {
                            prompt, personal, scope, model, effort, provider, session_id, skill, skill_scope, mode, images,
                            direction: next_direction.map(crate::sessions::Direction::Queue), ..Default::default()
                        };
                        let started = match app.ws.project_of_file(&doc.file_id).await {
                            Ok(project_id) => app.ai.start_run(doc.clone(), &project_id, sid, req).await,
                            Err(e) => Err(CommandError::new(&e.code, e.message)),
                        };
                        let reply = match started {
                            Ok((run_id, session_id)) => send(ServerMessage::AiStarted { client_seq, run_id, session_id }),
                            Err(e) => reject(client_seq, &e),
                        };
                        if tx.send(reply).await.is_err() { break; }
                        continue;
                    }
                    ClientMsg::AiReject { client_seq, run_id, only } => {
                        let result = app.ai.decide(&doc, sid, &run_id, DecisionKind::Reject, only).await;
                        let reply = run_reply(client_seq, result);
                        decision_reply = Some((events.len(), reply));
                        continue;
                    }
                    ClientMsg::AiCancel { client_seq, run_id } => {
                        // A late Stop must not discard an already completed proposal.
                        let result = app.ai.cancel_if(&doc, &run_id, &[crate::runs::RunStatus::Running]).await;
                        let reply = run_reply(client_seq, result.map(|()| None));
                        if tx.send(reply).await.is_err() { break; }
                        continue;
                    }
                    ClientMsg::AiAccept { client_seq, run_id, only } => {
                        let result = app.ai.decide(&doc, sid, &run_id, DecisionKind::Accept, only).await;
                        let reply = run_reply(client_seq, result);
                        decision_reply = Some((events.len(), reply));
                        continue;
                    }
                    ClientMsg::AiRevert { client_seq, run_id } => (client_seq, app.ai.revert(&app.hub, &doc, sid, &run_id).await),
                    ClientMsg::Exec { client_seq, command, args, merge_key, undo_group, selection } => {
                        let step = match (&undo_group, &merge_key) {
                            (Some(g), _) => UndoStep::Group(g),
                            (None, Some(k)) => UndoStep::Merge(k),
                            (None, None) => UndoStep::Own,
                        };
                        (client_seq, app.hub.exec_step(&doc, sid, &command, args, step, selection).await)
                    }
                    ClientMsg::DiscardGroup { client_seq, group } => (client_seq, app.hub.discard_group(&doc, sid, &group).await),
                    ClientMsg::Undo { client_seq, selection } => (client_seq, app.hub.undo_redo_with(&doc, sid, false, selection).await),
                    ClientMsg::Redo { client_seq } => (client_seq, app.hub.undo_redo_with(&doc, sid, true, None).await),
                };
                match result {
                    // An ack waits for its `applied`; undoing a selection step has none.
                    Ok(c) => match &c.event {
                        Some(e) => { pending_acks.insert(e.tx.id.clone(), ack(seq, &c)); }
                        None => { if tx.send(text(ack(seq, &c))).await.is_err() { break; } }
                    },
                    Err(e) => { if tx.send(reject(seq, &e)).await.is_err() { break; } }
                }
            }
            ev = events.recv() => {
                match ev {
                    Ok(ev) => {
                        let sent = match &*ev {
                            DocEvent::Applied { event, wire } => forward(&mut tx, event, wire, &mut pending_acks).await,
                            DocEvent::Message(m) => tx.send(text(m.clone())).await,
                            DocEvent::Reload => {
                                // A stale copy: the client reconnects (and resumes) to a fresh one.
                                let _ = tx.send(Message::Close(None)).await;
                                break;
                            }
                            DocEvent::Closed => {
                                let _ = tx.send(send(ServerMessage::Closed { reason: CloseReason::Trashed })).await;
                                let _ = tx.send(Message::Close(None)).await;
                                break;
                            }
                        };
                        if sent.is_err() { break; }
                        if let Some((remaining, _)) = &mut decision_reply { *remaining -= 1; }
                    }
                    Err(RecvError::Lagged(n)) => {
                        tracing::warn!(session = sid, missed = n, "client fell behind; closing so it resyncs");
                        let _ = tx.send(Message::Close(None)).await;
                        break;
                    }
                    Err(RecvError::Closed) => break, // document closed (e.g. trashed)
                }
            }
        }
    }
    app.hub.leave(&doc, sid).await;
    tracing::info!(file_id = doc.file_id, session = sid, "client left");
}

async fn forward(
    tx: &mut Sink,
    ev: &AppliedEvent,
    wire: &std::sync::OnceLock<Utf8Bytes>,
    pending: &mut HashMap<String, Value>,
) -> Result<(), axum::Error> {
    let bytes = wire.get_or_init(|| serde_json::to_string(ev).expect("event serializes").into());
    tx.send(Message::Text(bytes.clone())).await?;
    if let Some(a) = pending.remove(&ev.tx.id) {
        tx.send(text(a)).await?;
    }
    Ok(())
}
