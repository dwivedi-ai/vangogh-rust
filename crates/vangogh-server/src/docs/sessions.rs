//! Local editing sessions, connection leases and reconnectable undo history.
use super::*;

impl DocHub {
    pub async fn join(&self, d: &OpenDoc) -> Joined {
        self.join_resuming(d, None).await
    }

    /// Join as a new editing session, or as `resume` — a session that is still known (attached,
    /// or left within [`RESUME_WINDOW`]) — keeping its undo history and id counter (H1 W10).
    pub async fn join_resuming(&self, d: &OpenDoc, resume: Option<u32>) -> Joined {
        let mut st = d.state.lock().await;
        let st = &mut *st;
        forget_left_sessions(&mut st.sessions, std::time::Instant::now());
        let session = resume.filter(|s| st.sessions.contains_key(s)).unwrap_or_else(|| {
            let session = st.allocate_session();
            st.sessions.insert(session, Session::new(session, &st.doc));
            session
        });
        if !d.read_only && st.lease_unsaved && d.check_write().await.is_ok() {
            st.save_lease(d).await;
        }
        let entry = st.sessions.get_mut(&session).expect("just found or made");
        (entry.sockets, entry.left) = (entry.sockets + 1, None);
        let (can_undo, can_redo) = (entry.history.can_undo(), entry.history.can_redo());
        st.clients += 1;
        // Subscribed before the running drafts are read: an `ai.draft` delta staged after the read
        // reaches this client, and one from before is already in what it reads.
        let events = d.events.subscribe();
        Joined {
            session,
            disk_conflict: st.disk_conflict.clone(),
            journal_issue: st.journal_issue.clone(),
            version: st.doc.version(),
            document: st.doc.document().clone(),
            can_undo,
            can_redo,
            runs: st.runs.values().map(|r| r.snapshot()).collect(),
            drafts: st
                .runs
                .values()
                .filter_map(|r| {
                    let draft = |preview, ops, base| crate::wire::WelcomeDraft {
                        run_id: r.info.run_id.clone(),
                        preview,
                        ops,
                        layout: None,
                        base,
                    };
                    // A saved suggestion is announced by its summary; the editor asks for the one
                    // it shows (`ai.preview`), so joining never reads every proposal from disk.
                    if r.draft.is_none()
                        && let Some(pending) = &r.pending
                    {
                        return Some(draft(Some(pending.summary.clone()), vec![], Default::default()));
                    }
                    match r.preview() {
                        Some((ops, base)) => Some(draft(None, ops.to_vec(), base.clone())),
                        // Running: what it staged so far.
                        None if r.info.status == crate::runs::RunStatus::Running && r.streamed.len() > 0 => {
                            Some(draft(None, r.streamed.ops(), Default::default()))
                        }
                        None => None,
                    }
                })
                .collect(),
            events,
            // Read under the state lock `close` sets it under: either this is true or the
            // subscription above sees the `Closed` event.
            closed: d.is_closed(),
        }
    }

    pub async fn leave(&self, d: &OpenDoc, session: u32) {
        {
            let mut st = d.state.lock().await;
            let now = std::time::Instant::now();
            if let Some(s) = st.sessions.get_mut(&session) {
                s.sockets = s.sockets.saturating_sub(1);
                if s.sockets == 0 {
                    // Kept for a while: the client may come back (a dropped connection, a sleep).
                    s.left = Some(now);
                }
            }
            forget_left_sessions(&mut st.sessions, now);
            st.clients = st.clients.saturating_sub(1);
        }
        self.after_leave(d).await;
    }

    /// A client left: the last one leaving saves the file and records people's edits.
    pub(super) async fn after_leave(&self, d: &OpenDoc) {
        d.touch();
        let last = d.state.lock().await.clients == 0;
        if last {
            if let Err(e) = self.snapshot(d).await {
                tracing::error!(file_id = d.file_id, "snapshot on last disconnect failed: {}", e.message);
            }
            if d.read_only || d.check_write().await.is_err() {
                return;
            }
            // The file was closed or switched away from: what people did becomes a version.
            let mut st = d.state.lock().await;
            crate::drafts::retry_unsaved(&mut st);
            for entry in st.runs.values_mut() {
                entry.release_proposal();
            }
            let _ = self.versions.record_pending(d, &st.doc, vangogh_versions::CheckpointReason::Close);
        }
    }
}
/// Forget the sessions whose last socket left more than [`RESUME_WINDOW`] ago.
pub(super) fn forget_left_sessions(sessions: &mut HashMap<u32, Session>, now: std::time::Instant) {
    sessions.retain(|_, s| s.left.is_none_or(|left| now.duration_since(left) < RESUME_WINDOW));
}
