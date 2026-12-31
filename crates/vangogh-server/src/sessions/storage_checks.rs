use super::*;
use crate::jsonl::sidecar;
use std::fs;

#[cfg(target_os = "linux")]
mod profile;

pub(super) async fn project() -> (tempfile::TempDir, Arc<Sessions>, String) {
    let dir = tempfile::tempdir().unwrap();
    let ws = Arc::new(Workspace::open(dir.path()).await.unwrap());
    let pid = ws.create_project("P", "").await.unwrap().id;
    (dir, Arc::new(Sessions::new(ws)), pid)
}

pub(super) async fn transcript(sessions: &Sessions, pid: &str, turns: usize) -> SessionFile {
    let id = sessions.create(pid, None).await.unwrap().id;
    let mut s = sessions.load(pid, &id).await.unwrap();
    let file_id = crate::model::new_id();
    for i in 0..turns {
        let mut info = tests::run(&id);
        info.status = RunStatus::Completed;
        info.prompt = format!("Title {i}");
        info.project_id = Some(pid.to_string());
        info.session = Some(format!("private-handle-{i}"));
        s.runs.push(SessionRun { file_id: file_id.clone(), info, text: "a".repeat(4000), steps: vec![] });
    }
    s
}

#[tokio::test]
async fn foreign_session_files_and_misdirected_updates_are_never_replayed_or_rewritten() {
    let (_root, sessions, pid) = project().await;
    let other = sessions.ws.create_project("Other", "").await.unwrap().id;
    let mut s = transcript(&sessions, &pid, 1).await;
    let id = s.id.clone();
    s.runs[0].info.provider = Some("codex".into());
    let mut wrong = s.runs[0].clone();
    wrong.file_id = crate::model::new_id();
    sessions.save(&pid, s).await.unwrap();
    let path = sessions.path(&pid, &id).await.unwrap();
    let bytes = fs::read(&path).unwrap();
    assert!(sessions.write_run(&pid, wrong).await.is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);

    let copy = sessions.path(&other, &id).await.unwrap();
    fs::create_dir_all(copy.parent().unwrap()).unwrap();
    fs::write(&copy, &bytes).unwrap();
    assert!(sessions.detail(&other, &id).await.is_err());
    assert!(sessions.history_with_outcomes(&other, &id, "codex", &[]).await.is_err());
    assert!(sessions.update(&other, &id, Some("Wrong owner"), None).await.is_err());
    assert!(sessions.list(&other).await.unwrap().is_empty());
    assert_eq!(fs::read(&copy).unwrap(), bytes);
    assert_eq!(sessions.detail(&pid, &id).await.unwrap().runs.len(), 1);
}

#[tokio::test]
async fn replacing_a_session_during_a_run_holds_its_private_replay_until_recovery() {
    use vangogh_ai::messages::Message;
    let (_root, sessions, pid) = project().await;
    let info = sessions.begin_run(&pid, None, "file", "Task", tests::run).await.unwrap();
    let id = info.session_id.as_deref().unwrap();
    let path = sessions.path(&pid, id).await.unwrap();
    let log = sessions.conversation_path(&pid, id).await.unwrap();
    let original = fs::read(&path).unwrap();
    let mut replaced: SessionFile = serde_json::from_slice(&original).unwrap();
    replaced.runs.clear();
    let other = serde_json::to_vec(&replaced).unwrap();
    fs::write(&path, &other).unwrap();

    let mut done = tests::entry(&info, &pid);
    sessions.note_conversation("file", &done, vec![Message::user_text("private turn")]);
    assert!(sessions.retry_pending_for(&pid).await.is_err());
    assert!(!log.exists());
    done.info.status = RunStatus::Completed;
    sessions.note_run("file", &done);
    assert!(sessions.retry_pending_for(&pid).await.is_err());
    assert_eq!(fs::read(&path).unwrap(), other);
    assert!(!log.exists());

    fs::write(&path, &original).unwrap();
    sessions.retry_pending_for(&pid).await.unwrap();
    sessions.retry_pending_for(&pid).await.unwrap();
    assert_eq!(sessions.detail(&pid, id).await.unwrap().runs[0].info.status, RunStatus::Completed);
    assert_eq!(fs::read_to_string(log).unwrap().matches("private turn").count(), 1);
}

#[tokio::test]
async fn summary_cache_is_rebuildable_and_follows_parent_replacement() {
    let (_dir, sessions, pid) = project().await;
    let s = transcript(&sessions, &pid, 20).await;
    let id = s.id.clone();
    let anchor = s.runs[9].info.run_id.clone();
    sessions.save(&pid, s).await.unwrap();
    let parent = sessions.path(&pid, &id).await.unwrap();
    let child = sessions.fork(&pid, &id, &anchor).await.unwrap();
    let branch = sessions.path(&pid, &child.id).await.unwrap();
    assert!(branch.metadata().unwrap().len() < 1024);
    sessions.update(&pid, &child.id, Some("Branch"), None).await.unwrap();
    let contents: SessionFile = serde_json::from_slice(&fs::read(&branch).unwrap()).unwrap();
    assert_eq!(contents.inherited_runs, Some(10));
    assert!(contents.runs.is_empty());
    let summary = sessions.list(&pid).await.unwrap();
    assert_eq!(summary.len(), 2);
    let summary = serde_json::to_value(&summary).unwrap();
    for path in [&parent, &branch] {
        let cache = fs::read_to_string(sidecar(path)).unwrap();
        assert!(!cache.contains("private-handle"));
        assert!(cache.len() < 2048);
    }

    let restarted = Arc::new(Sessions::new(sessions.ws.clone()));
    fs::write(sidecar(&parent), "corrupt").unwrap();
    assert_eq!(summary, serde_json::to_value(restarted.list(&pid).await.unwrap()).unwrap());
    assert_ne!(fs::read_to_string(sidecar(&parent)).unwrap(), "corrupt");
    // A valid-looking cache belonging to a different file must be ignored.
    fs::copy(sidecar(&parent), sidecar(&branch)).unwrap();
    assert_eq!(summary, serde_json::to_value(restarted.list(&pid).await.unwrap()).unwrap());

    let mut parent_file = restarted.load(&pid, &id).await.unwrap();
    parent_file.runs[9].info.prompt = "Edited!".into();
    restarted.save(&pid, parent_file).await.unwrap();
    let list = restarted.list(&pid).await.unwrap();
    assert_eq!(list.iter().find(|s| s.id == child.id).unwrap().last_prompt.as_deref(), Some("Edited!"));
    assert_eq!(restarted.detail(&pid, &child.id).await.unwrap().runs.len(), 10);
    fs::remove_file(parent).unwrap();
    assert!(restarted.detail(&pid, &child.id).await.is_err());
    assert!(restarted.list(&pid).await.unwrap().is_empty());
    assert!(branch.exists());
}

#[tokio::test]
async fn newer_sessions_cannot_be_read_as_an_older_format_or_rewritten() {
    let (_dir, sessions, pid) = project().await;
    let mut future = transcript(&sessions, &pid, 1).await;
    let id = future.id.clone();
    let path = sessions.path(&pid, &id).await.unwrap();
    future.version = SESSION_FILE_VERSION + 1;
    let mut value = serde_json::to_value(&future).unwrap();
    value["futureData"] = serde_json::json!({"custom": "preserve"});
    let bytes = serde_json::to_vec(&value).unwrap();
    fs::write(&path, &bytes).unwrap();

    assert!(sessions.detail(&pid, &id).await.unwrap_err().message.contains("newer"));
    assert!(sessions.update(&pid, &id, Some("overwrite"), None).await.is_err());
    assert!(sessions.save(&pid, future).await.is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[tokio::test]
async fn broken_anchors_and_cycles_cannot_rewrite_a_branch() {
    let (_dir, sessions, pid) = project().await;
    let s = transcript(&sessions, &pid, 3).await;
    let id = s.id.clone();
    let anchor = s.runs[1].info.run_id.clone();
    sessions.save(&pid, s).await.unwrap();
    let fork = sessions.fork(&pid, &id, &anchor).await.unwrap();
    let path = sessions.path(&pid, &fork.id).await.unwrap();
    let mut child: SessionFile = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    for (count, parent) in [(0, &id), (1, &id), (3, &id), (usize::MAX, &id), (2, &fork.id)] {
        child.inherited_runs = Some(count);
        child.fork_of.as_mut().unwrap().session_id = parent.clone();
        let bytes = serde_json::to_vec(&child).unwrap();
        fs::write(&path, &bytes).unwrap();
        assert!(sessions.update(&pid, &fork.id, Some("stale"), None).await.is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

#[tokio::test]
async fn earlier_self_contained_fork_stays_readable_without_the_parent() {
    let (_dir, sessions, pid) = project().await;
    let mut s = transcript(&sessions, &pid, 3).await;
    let id = s.id.clone();
    let old_id = crate::model::new_id();
    for r in &mut s.runs {
        r.info.session_id = Some(old_id.clone());
    }
    s.fork_of = Some(ForkRef { session_id: old_id, run_id: s.runs[2].info.run_id.clone() });
    sessions.save(&pid, s).await.unwrap();
    sessions.update(&pid, &id, None, Some(true)).await.unwrap();
    assert_eq!(sessions.detail(&pid, &id).await.unwrap().runs.len(), 3);
}

#[cfg(unix)]
#[tokio::test]
async fn transcript_store_refuses_links_and_named_pipes() {
    let (_dir, sessions, pid) = project().await;
    let id = sessions.create(&pid, None).await.unwrap().id;
    let file = sessions.path(&pid, &id).await.unwrap();
    let copy = file.with_extension("private");
    fs::rename(&file, &copy).unwrap();
    std::os::unix::fs::symlink(&copy, &file).unwrap();
    assert!(sessions.detail(&pid, &id).await.is_err());
    fs::remove_file(&file).unwrap();
    fs::hard_link(&copy, &file).unwrap();
    assert!(sessions.detail(&pid, &id).await.is_err());
    fs::remove_file(&file).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(&file).status().unwrap().success());
    assert!(sessions.detail(&pid, &id).await.is_err());
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "Run separately to sample process-level read counts"]
async fn warm_session_list_reads_summaries_after_restart() {
    let (_dir, sessions, pid) = project().await;
    let mut size = 0;
    for _ in 0..100 {
        let s = transcript(&sessions, &pid, 200).await;
        let path = sessions.path(&pid, &s.id).await.unwrap();
        sessions.save(&pid, s).await.unwrap();
        size += path.metadata().unwrap().len();
    }
    for phase in ["cold", "warm"] {
        let restarted = Arc::new(Sessions::new(sessions.ws.clone()));
        let before = crate::jsonl::process_read_bytes();
        let start = std::time::Instant::now();
        let list = restarted.list(&pid).await.unwrap();
        let reads = crate::jsonl::process_read_bytes() - before;
        eprintln!("{phase}: sessions={}, bytes={size}, read={reads}, time={:?}", list.len(), start.elapsed());
        assert_eq!(list.len(), 100);
        assert!(list.iter().all(|s| s.run_count == 200));
        if phase == "warm" {
            assert!(reads < size / 100);
        }
    }
}

#[tokio::test]
async fn mismatched_terminal_session_reports_recovery_conflict_and_retains_both_files() {
    let (_root, sessions, pid) = project().await;
    let mut s = transcript(&sessions, &pid, 1).await;
    let id = s.id.clone();
    let run = &mut s.runs[0];
    run.info.status = RunStatus::AwaitingReview;
    let meta = sessions.ws.project_meta_dir(&pid).await.unwrap();
    let log = vangogh_store::fs::layout::runs(&meta, &run.file_id);
    let dir = vangogh_store::fs::layout::drafts(&meta, &run.file_id);
    let path = dir.join(format!("{}.json", run.info.run_id));
    let draft = serde_json::json!({"projectId":pid,"fileId":run.file_id,"run":run.info}).to_string();
    let mut terminal = run.info.clone();
    terminal.status = RunStatus::Applied;
    terminal.session_id = Some(crate::model::new_id());
    let receipt = format!("{}\n", serde_json::json!({"run":terminal}));
    sessions.save(&pid, s).await.unwrap();
    fs::create_dir_all(&dir).unwrap();
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    fs::write(&path, &draft).unwrap();
    fs::write(&log, &receipt).unwrap();
    let result = sessions.detail(&pid, &id).await.unwrap();
    assert_eq!(result.info.state, SessionState::Failed);
    assert!(result.runs[0].info.error.as_deref().unwrap().contains("another session"));
    assert_eq!(fs::read_to_string(&path).unwrap(), draft);
    assert_eq!(fs::read_to_string(&log).unwrap(), receipt);
}

#[tokio::test]
async fn interrupted_review_uses_updated_disk_header_and_keeps_corrupt_work_for_recovery() {
    let (_root, sessions, pid) = project().await;
    let mut s = transcript(&sessions, &pid, 1).await;
    let id = s.id.clone();
    let run = &mut s.runs[0];
    run.info.status = RunStatus::AwaitingReview;
    run.info.gate = Some("Old review".into());
    let meta = sessions.ws.project_meta_dir(&pid).await.unwrap();
    let dir = vangogh_store::fs::layout::drafts(&meta, &run.file_id);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{}.json", run.info.run_id));
    let mut info = run.info.clone();
    sessions.save(&pid, s).await.unwrap();
    info.gate = None;
    let current = serde_json::json!({"run": info, "text":"x".repeat(8000)});
    fs::write(&path, serde_json::to_vec(&current).unwrap()).unwrap();
    let restored = sessions.detail(&pid, &id).await.unwrap();
    assert_eq!(restored.info.state, SessionState::Review);
    assert!(restored.runs[0].info.gate.is_none());
    assert_eq!(restored.runs[0].text.len(), RUN_TEXT_CHARS);
    for (owner, file) in [("another-project", restored.runs[0].file_id.as_str()), (pid.as_str(), "another-file")] {
        let foreign = serde_json::json!({"projectId": owner, "fileId": file, "run": info, "text":"private"});
        let bytes = serde_json::to_vec(&foreign).unwrap();
        fs::write(&path, &bytes).unwrap();
        let result = sessions.detail(&pid, &id).await.unwrap();
        assert_eq!(result.info.state, SessionState::Failed);
        assert_ne!(result.runs[0].text, "private");
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    let future = serde_json::json!({"version": crate::drafts::DRAFT_FILE_VERSION + 1, "run": info});
    let bytes = serde_json::to_vec(&future).unwrap();
    fs::write(&path, &bytes).unwrap();
    assert_eq!(sessions.detail(&pid, &id).await.unwrap().info.state, SessionState::Failed);
    assert_eq!(fs::read(&path).unwrap(), bytes);
    fs::write(&path, "incomplete").unwrap();
    let damaged = sessions.detail(&pid, &id).await.unwrap();
    assert_eq!(damaged.info.state, SessionState::Failed);
    assert!(damaged.runs[0].info.session.is_none());
    assert_eq!(fs::read_to_string(&path).unwrap(), "incomplete");
}

/// Listing a waiting review reads its draft's header from the sidecar while the draft is unchanged
/// (drafts run to megabytes and Home lists every waiting run), and from the draft once it changes.
#[tokio::test]
async fn waiting_review_header_comes_from_its_sidecar_until_the_draft_changes() {
    let (_root, sessions, pid) = project().await;
    let mut s = transcript(&sessions, &pid, 1).await;
    let id = s.id.clone();
    let run = &mut s.runs[0];
    run.info.status = RunStatus::AwaitingReview;
    let meta = sessions.ws.project_meta_dir(&pid).await.unwrap();
    let dir = vangogh_store::fs::layout::drafts(&meta, &run.file_id);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{}.json", run.info.run_id));
    let info = run.info.clone();
    sessions.save(&pid, s).await.unwrap();
    let draft = serde_json::json!({"run": info, "text": "from the draft", "ops": vec!["heavy"; 4000]});
    fs::write(&path, serde_json::to_vec(&draft).unwrap()).unwrap();

    assert_eq!(sessions.detail(&pid, &id).await.unwrap().runs[0].text, "from the draft");
    assert!(crate::jsonl::sidecar(&path).is_file(), "the first read keeps the header");

    // Same draft generation: the listing takes the sidecar's header without parsing the draft.
    let stamp = crate::jsonl::stamp(&fs::File::open(&path).unwrap()).unwrap();
    crate::jsonl::cache(&path, &stamp, &serde_json::json!({"run": info, "text": "from the sidecar"}));
    assert_eq!(sessions.detail(&pid, &id).await.unwrap().runs[0].text, "from the sidecar");

    // A changed draft is read again.
    let changed = serde_json::json!({"run": info, "text": "changed draft"});
    fs::write(&path, serde_json::to_vec(&changed).unwrap()).unwrap();
    assert_eq!(sessions.detail(&pid, &id).await.unwrap().runs[0].text, "changed draft");
}
