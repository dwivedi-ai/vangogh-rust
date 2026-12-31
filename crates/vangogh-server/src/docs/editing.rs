//! Editing, undo and durable local transactions. All mutation paths hold the document lock.
use super::*;

enum HistoryAction<'a> {
    Undo(Option<Vec<NodeId>>),
    Redo,
    Discard(&'a str),
}

impl DocHub {
    /// Apply ops as one transaction by an editing session, on its undo history. Fails without
    /// changing anything if they no longer fit the document. (Routes that hold the document lock
    /// call [`apply_ops_locked`].)
    pub async fn apply_ops(
        &self,
        d: &OpenDoc,
        session: u32,
        ops: Vec<Op>,
        label: &str,
    ) -> Result<Committed, CommandError> {
        apply_ops_locked(d, &mut *d.state.lock().await, session, ops, label).await
    }

    pub async fn exec(
        &self,
        d: &OpenDoc,
        session: u32,
        command: &str,
        args: serde_json::Value,
        merge_key: Option<&str>,
    ) -> Result<Committed, CommandError> {
        self.exec_step(d, session, command, args, merge_key.map_or(UndoStep::Own, UndoStep::Merge), None).await
    }

    /// [`DocHub::exec`] with how the change joins the session's undo history, and the client's
    /// selection before it (undoing the step gives it back).
    pub async fn exec_step(
        &self,
        d: &OpenDoc,
        session: u32,
        command: &str,
        args: serde_json::Value,
        step: UndoStep<'_>,
        selection: Option<Vec<NodeId>>,
    ) -> Result<Committed, CommandError> {
        let mut guard = d.state.lock().await;
        let st = &mut *guard;
        let s = st.sessions.get_mut(&session).ok_or_else(|| CommandError::new("no_session", "session has ended"))?;
        let actor = person(session);
        let source = ImageSource::for_command(command, &args);
        let planned =
            self.registry.plan(&mut vangogh_commands::CommandCtx::new(&st.doc, &mut s.ids, actor), command, args)?;
        if let Some(transfer) = source.and_then(|src| src.requested(&planned.tx.ops)) {
            guard = self.transfer_images(d, guard, session, vec![transfer]).await?;
        }
        let st = &mut *guard;
        let applied = st.doc.apply(planned.tx)?;
        let select = planned.select;
        // Durable first, then the undo step (H1 S13).
        let event = commit(d, st, session, applied.clone()).await?;
        let s = st.sessions.get_mut(&session).expect("checked above, under the same lock");
        let merged = match step {
            UndoStep::Own => s.history.record_merging(&applied, None, applied.tx.timestamp),
            UndoStep::Merge(key) => s.history.record_merging(&applied, Some(key), applied.tx.timestamp),
            UndoStep::Group(group) => s.history.record_grouped(&applied, group),
        };
        if let Some(sel) = selection {
            s.history.note_selection(sel);
        }
        let (can_undo, can_redo) = (s.history.can_undo(), s.history.can_redo());
        Ok(Committed { event: Some(event), select, can_undo, can_redo, merged, restore: None })
    }

    /// A session number for the system's own changes to a file (vanGogh Lens adding captured
    /// screens), with the id generator for it.
    pub async fn system_session(&self, d: &OpenDoc) -> (u32, IdGen) {
        let mut st = d.state.lock().await;
        let session = st.allocate_session();
        let ids = IdGen::for_session(session, &st.doc);
        (session, ids)
    }

    /// Run a registered command as the system (`Actor::System`): durable and broadcast like any
    /// change, on no person's undo history. `session`/`ids` from [`DocHub::system_session`].
    pub async fn exec_system(
        &self,
        d: &OpenDoc,
        session: u32,
        ids: &mut IdGen,
        command: &str,
        args: serde_json::Value,
    ) -> Result<(Arc<AppliedEvent>, Option<Vec<NodeId>>), CommandError> {
        let t0 = std::time::Instant::now();
        let mut st = d.state.lock().await;
        let st = &mut *st;
        let t1 = std::time::Instant::now();
        let (applied, select) = self.registry.exec(&mut st.doc, ids, Actor::System, command, args)?;
        let t2 = std::time::Instant::now();
        let event = commit(d, st, session, applied).await?;
        tracing::debug!(
            file_id = d.file_id,
            command,
            lock_ms = (t1 - t0).as_secs_f64() * 1000.0,
            exec_ms = (t2 - t1).as_secs_f64() * 1000.0,
            commit_ms = t2.elapsed().as_secs_f64() * 1000.0,
            "system change"
        );
        Ok((event, select))
    }

    /// Revert the session's open undo group and forget it (nothing left to undo or redo): a new
    /// text layer that is still empty when its editing ends. `nothing_to_discard` when the group's
    /// step isn't the latest one any more.
    pub async fn discard_group(&self, d: &OpenDoc, session: u32, group: &str) -> Result<Committed, CommandError> {
        self.history_step(d, session, HistoryAction::Discard(group)).await
    }

    /// Undo or redo; the ack's `restore` is the selection to put back. `selection` (the client's
    /// selection now) is what a redo of this undo gives back.
    pub async fn undo_redo_with(
        &self,
        d: &OpenDoc,
        session: u32,
        redo: bool,
        selection: Option<Vec<NodeId>>,
    ) -> Result<Committed, CommandError> {
        let action = if redo { HistoryAction::Redo } else { HistoryAction::Undo(selection) };
        self.history_step(d, session, action).await
    }

    /// A storage refusal or a guarded review conflict leaves the step available for retry.
    async fn history_step(
        &self,
        d: &OpenDoc,
        session: u32,
        action: HistoryAction<'_>,
    ) -> Result<Committed, CommandError> {
        use vangogh_doc::Step;
        let mut st = d.state.lock().await;
        let st = &mut *st;
        let s = st.sessions.get_mut(&session).ok_or_else(|| CommandError::new("no_session", "session has ended"))?;
        let actor = person(session);
        let before = s.history.clone();
        let (verb, result) = match action {
            HistoryAction::Undo(selection) => (
                "undo",
                s.history
                    .undo_restoring(&mut st.doc, actor, selection)
                    .ok_or_else(|| CommandError::new("nothing_to_undo", "nothing to undo"))?,
            ),
            HistoryAction::Redo => (
                "redo",
                s.history
                    .redo_restoring(&mut st.doc, actor)
                    .ok_or_else(|| CommandError::new("nothing_to_redo", "nothing to redo"))?,
            ),
            HistoryAction::Discard(group) => (
                "discard",
                s.history
                    .discard_group(&mut st.doc, actor, group)
                    .ok_or_else(|| {
                        CommandError::new("nothing_to_discard", "that change isn't the latest one any more")
                    })?
                    .map(|a| Step { applied: Some(a), restore: None }),
            ),
        };
        let Step { applied, restore } = result.map_err(|e| {
            CommandError::new("conflict", format!("could not {verb} — the layers changed since: {}", e.message))
        })?;
        let (can_undo, can_redo) = (s.history.can_undo(), s.history.can_redo());
        let event = match applied {
            Some(a) => Some(commit(d, st, session, a).await.inspect_err(|_| {
                // commit already reverted the document under this same lock.
                st.sessions.get_mut(&session).expect("session locked").history = before;
            })?),
            None => None, // Selection-only steps need no write.
        };
        Ok(Committed { event, select: None, can_undo, can_redo, merged: false, restore })
    }

    /// Record a pure selection change of a session as an undo step (UF2.24, Figma): undo gives
    /// `before` back, redo `after`; an edit right after it takes it in. Returns (canUndo, canRedo).
    pub async fn select(
        &self,
        d: &OpenDoc,
        session: u32,
        before: Vec<NodeId>,
        after: Vec<NodeId>,
    ) -> Result<(bool, bool), CommandError> {
        let mut st = d.state.lock().await;
        let s = st.sessions.get_mut(&session).ok_or_else(|| CommandError::new("no_session", "session has ended"))?;
        s.history.record_selection(before, after);
        Ok((s.history.can_undo(), s.history.can_redo()))
    }
}

/// Accept a draft into the live document on behalf of `session` (who can then undo it). If that
/// editing session has ended (an Apply run whose tab closed), the change is still committed —
/// logged and broadcast like any other — just without an undo step; Activity ▸ Undo run reverts
/// it (H1 S1: it used to change memory only, then fail).
pub(crate) async fn accept_draft(
    d: &OpenDoc,
    st: &mut DocState,
    session: u32,
    draft: &Draft,
    actor: Actor,
    label: String,
    review: crate::drafts::journal::Review,
) -> Result<(Committed, Vec<Op>), CommandError> {
    // People's edits not in a version yet get one of their own first, so the run's version holds
    // the run's changes only (and "before the run" can be restored).
    let _ = d.versions.record_pending(d, &st.doc, vangogh_versions::CheckpointReason::Idle);
    let applied = draft.accept(&mut st.doc, actor, label).map_err(|e| {
        if e.code == "conflict" {
            // A different selection can resolve a missing prerequisite.
            return CommandError::new("conflict", e.message);
        }
        CommandError::new(
            "conflict",
            format!("the suggestion no longer fits the design ({}). Run it again.", e.message),
        )
    })?;
    let inverse = applied.inverse.clone();

    let committed = commit_step(d, st, session, applied, Some(&review)).await?;
    Ok((committed, inverse))
}

/// Record a standalone undo step after the write succeeds. An automatic AI apply may have
/// no attached editing session and therefore no personal history.
async fn commit_step(
    d: &OpenDoc,
    st: &mut DocState,
    session: u32,
    applied: Applied,
    review: Option<&crate::drafts::journal::Review>,
) -> Result<Committed, CommandError> {
    let event = commit_tagged(d, st, session, applied.clone(), review).await?;
    let (can_undo, can_redo) = match st.sessions.get_mut(&session) {
        Some(s) => {
            if review.is_some() {
                s.history.record_review(&applied, &st.doc);
            } else {
                s.history.record(&applied);
            }
            (s.history.can_undo(), s.history.can_redo())
        }
        None => (false, false),
    };

    Ok(Committed { event: Some(event), select: None, can_undo, can_redo, merged: false, restore: None })
}

/// The person behind an editing session, as transactions attribute them. One id for every path
/// (commands, undo, "Undo run"), so per-layer history doesn't split one person in two (H1 S18).
pub(crate) fn person(session: u32) -> Actor {
    Actor::User { id: format!("local:{session}") }
}

/// Measure the text that uses `families` again (and lay out what depends on it) as one system
/// change; nothing is committed when no size changes. Whether the document changed.
pub(super) async fn remeasure(d: &OpenDoc, st: &mut DocState, families: Option<&[String]>) -> bool {
    let applied = match st.doc.remeasure_text(families) {
        Ok(Some(applied)) => applied,
        Ok(None) => return false,
        Err(e) => {
            tracing::warn!(file_id = d.file_id, "could not reflow text: {e}");
            return false;
        }
    };
    match commit(d, st, 0, applied).await {
        Ok(_) => true,
        Err(e) => {
            tracing::warn!(file_id = d.file_id, "measuring text again failed: {}", e.message);
            false
        }
    }
}

/// Apply ops as one transaction by an editing session, on its undo history (the state lock held).
pub(crate) async fn apply_ops_locked(
    d: &OpenDoc,
    st: &mut DocState,
    session: u32,
    ops: Vec<Op>,
    label: &str,
) -> Result<Committed, CommandError> {
    apply_review_ops(d, st, session, ops, label, None).await
}

pub(crate) async fn apply_review_ops(
    d: &OpenDoc,
    st: &mut DocState,
    session: u32,
    ops: Vec<Op>,
    label: &str,
    review: Option<&crate::drafts::journal::Review>,
) -> Result<Committed, CommandError> {
    // The session first: nothing may change unless it can be logged, broadcast and undone (H1 S1).
    if !st.sessions.contains_key(&session) {
        return Err(CommandError::new("no_session", "session has ended"));
    }
    let tx = vangogh_doc::Transaction::new(ops, person(session), label);
    let applied = st.doc.apply(tx).map_err(|e| {
        CommandError::new(
            "conflict",
            format!("the layers changed since; it can't be applied as one step ({})", e.message),
        )
    })?;

    commit_step(d, st, session, applied, review).await
}

/// Make an applied transaction durable, then announce it.
pub(crate) async fn commit(
    d: &OpenDoc,
    st: &mut DocState,
    session: u32,
    applied: Applied,
) -> Result<Arc<AppliedEvent>, CommandError> {
    commit_tagged(d, st, session, applied, None).await
}

async fn commit_tagged(
    d: &OpenDoc,
    st: &mut DocState,
    session: u32,
    applied: Applied,
    review: Option<&crate::drafts::journal::Review>,
) -> Result<Arc<AppliedEvent>, CommandError> {
    if let Some(refusal) = d.refuses() {
        st.doc.revert(applied).expect("the transaction just applied is the latest");
        return Err(refusal);
    }
    st.save_lease(d).await;
    let next = st.lsn + 1;
    let marker = review.map(|r| (d.project_id.as_str(), d.file_id.as_str(), r));
    let record = Record::new(next, crate::drafts::journal::encode(&applied.tx, marker));
    let base = (!st.dirty).then_some(st.disk_base.as_str());
    if let Err(e) = d.store.append_checked(&d.file_id, vec![record], base).await {
        st.note_storage_conflict(d, &e);
        st.doc.revert(applied).expect("the transaction just applied is the latest");
        d.note_write_error(&e);
        tracing::error!(file_id = d.file_id, "op log write failed: {e}");
        if matches!(e, vangogh_store::Error::JournalChanged) {
            return Err(CommandError::new("journal_changed", e.to_string()));
        }
        return Err(CommandError::new("storage_error", format!("could not save the change: {e}")));
    }
    if !st.dirty {
        st.set_disk_conflict(d, None, None);
    }
    st.lsn = next;
    let event = Arc::new(AppliedEvent { version: applied.version, session, tx: applied.tx });
    committed(d, st, &event);
    Ok(event)
}
