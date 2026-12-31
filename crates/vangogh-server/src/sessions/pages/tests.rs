use super::*;
use crate::sessions::storage_checks::project;
#[cfg(unix)]
use crate::sessions::storage_checks::transcript;
use crate::sessions::tests::{entry, run};
#[cfg(unix)]
use std::fs;
use std::time::Duration;

#[tokio::test]
async fn a_blocked_session_does_not_stall_or_supersede_a_matching_run_in_another_project() {
    let (_dir, sessions, first) = project().await;
    let second = sessions.ws.create_project("Second", "").await.unwrap().id;
    let a = sessions.begin_run(&first, None, "file", "One", run).await.unwrap();
    let b = sessions
        .begin_run(&second, None, "file", "Two", |s| RunInfo { run_id: a.run_id.clone(), ..run(s) })
        .await
        .unwrap();
    let held = sessions.locked(&first).await.unwrap();
    for (owner, info, status) in [(&first, &a, RunStatus::Rejected), (&second, &b, RunStatus::Completed)] {
        let mut done = entry(info, owner);
        done.info.status = status;
        sessions.note_run("file", &done);
    }
    let independent = async {
        sessions.flush_project(&second).await;
        sessions.transcript_page(&second, b.session_id.as_deref().unwrap(), None, Some(1)).await.unwrap()
    };
    let page = tokio::time::timeout(Duration::from_secs(3), independent).await.expect("unrelated project blocked");
    assert_eq!(page.runs[0].info.status, RunStatus::Completed);
    assert!(sessions.locks.get(&first).try_lock().is_err());
    assert!(sessions.live.lock().unwrap().contains(&(first.clone(), a.run_id.clone())));
    drop(held);
    sessions.retry_pending().await.unwrap();
    let page = sessions.detail(&first, a.session_id.as_deref().unwrap()).await.unwrap();
    assert_eq!(page.runs[0].info.status, RunStatus::Rejected);
    assert!(sessions.live.lock().unwrap().is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn pages_follow_deep_fork_boundaries_and_reject_replaced_or_damaged_sources() {
    let (_dir, sessions, pid) = project().await;
    let s = transcript(&sessions, &pid, 16).await;
    let root = s.id.clone();
    let a = s.runs[12].info.run_id.clone();
    let b = s.runs[9].info.run_id.clone();
    let cursor = s.runs[3].info.run_id.clone();
    sessions.save(&pid, s).await.unwrap();
    let first = sessions.fork(&pid, &root, &a).await.unwrap();
    let branch = sessions.fork(&pid, &first.id, &b).await.unwrap().id;
    for _ in 0..2 {
        let page = sessions.transcript_page(&pid, &branch, None, Some(3)).await.unwrap();
        assert_eq!(page.info.run_count, 0);
        assert_eq!(page.runs[0].info.prompt, "Title 7");
        assert_eq!(page.runs.last().unwrap().info.run_id, b);
        let older = sessions.transcript_page(&pid, &branch, page.older.as_deref(), Some(4)).await.unwrap();
        assert_eq!(older.older.as_ref(), Some(&cursor));
        let oldest = sessions.transcript_page(&pid, &branch, Some(&cursor), Some(10)).await.unwrap();
        assert_eq!(oldest.runs.len(), 3);
        assert!(oldest.older.is_none());
    }
    let index = sessions.pages.take(&pid, &branch).expect("settled branch indexed");
    assert_eq!(index.rows.len(), 10);
    sessions.pages.put(index);
    assert!(sessions.transcript_page(&pid, &branch, Some(&a), Some(3)).await.is_err());
    assert!(sessions.transcript_page(&pid, &branch, None, Some(201)).await.is_err());
    let path = sessions.path(&pid, &root).await.unwrap();
    let original = fs::read_to_string(&path).unwrap();
    let modified = path.metadata().unwrap().modified().unwrap();
    let replace = |content: &str| {
        let replacement = path.with_extension("replacement");
        assert_eq!(content.len(), original.len());
        fs::write(&replacement, content).unwrap();
        fs::File::open(&replacement).unwrap().set_modified(modified).unwrap();
        fs::rename(replacement, &path).unwrap();
    };
    replace(&original.replace("Title 9", "Later 9"));
    let page = sessions.transcript_page(&pid, &branch, None, Some(1)).await.unwrap();
    assert_eq!(page.info.last_prompt.as_deref(), Some("Later 9"));
    assert_eq!(page.runs[0].info.prompt, "Later 9");
    replace(&original.replace(&b, &crate::model::new_id()));
    assert!(sessions.transcript_page(&pid, &branch, None, Some(1)).await.is_err());
    replace(&original);
    sessions.transcript_page(&pid, &branch, None, Some(1)).await.unwrap();
    replace(&original.replacen('{', "!", 1));
    assert!(sessions.transcript_page(&pid, &branch, None, Some(1)).await.is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), original.replacen('{', "!", 1));
}

#[cfg(unix)]
#[tokio::test]
async fn cached_pages_recover_visible_and_latest_applied_receipts() {
    let (_dir, sessions, pid) = project().await;
    let mut s = transcript(&sessions, &pid, 8).await;
    let id = s.id.clone();
    let file = s.runs[0].file_id.clone();
    let log = vangogh_store::fs::layout::runs(&sessions.ws.project_meta_dir(&pid).await.unwrap(), &file);
    let mut receipts = vec![];
    for i in [0, 7] {
        s.runs[i].info.status = RunStatus::Applied;
        let mut applied = entry(&s.runs[i].info, &pid);
        applied.reverse.push(vangogh_doc::Op::set(vangogh_schema::ROOT_ID, "name", "Before"));
        assert!(crate::runs::append_record(&log, &mut applied));
        receipts.push(applied);
    }
    sessions.save(&pid, s).await.unwrap();
    let page = sessions.transcript_page(&pid, &id, None, Some(8)).await.unwrap();
    assert_eq!(page.info.state, SessionState::Applied);
    assert_eq!(sessions.pages.0.lock().unwrap().len(), 1);
    for (i, mut receipt) in receipts.into_iter().enumerate() {
        receipt.info.status = RunStatus::Reverted;
        receipt.reverse.clear();
        assert!(crate::runs::append_record(&log, &mut receipt));
        let page = sessions.transcript_page(&pid, &id, None, Some(8)).await.unwrap();
        assert_eq!(page.info.state, if i == 0 { SessionState::Applied } else { SessionState::Idle });
        assert_eq!(page.runs[i * 7].info.status, RunStatus::Reverted);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn display_cache_has_bounded_entries_and_skips_unsettled_legacy_or_oversized_records() {
    let (_dir, sessions, pid) = project().await;
    let mut first = None;
    for _ in 0..=ENTRIES {
        let s = transcript(&sessions, &pid, 5).await;
        let id = s.id.clone();
        first.get_or_insert(id.clone());
        sessions.save(&pid, s).await.unwrap();
        sessions.transcript_page(&pid, &id, None, Some(1)).await.unwrap();
    }
    assert_eq!(sessions.pages.0.lock().unwrap().len(), ENTRIES);
    assert!(sessions.pages.take(&pid, first.as_ref().unwrap()).is_none());
    for kind in ["legacy", "failed", "large", "duplicate"] {
        let mut s = transcript(&sessions, &pid, 5).await;
        let id = s.id.clone();
        match kind {
            "legacy" => {
                s.fork_of = Some(ForkRef { session_id: crate::model::new_id(), run_id: crate::model::new_id() })
            }
            "failed" => s.runs[0].info.status = RunStatus::Failed,
            "large" => s.runs[4].info.prompt = "p".repeat(MAX_SUMMARY),
            _ => s.runs[0].info.run_id = s.runs[1].info.run_id.clone(),
        }
        sessions.save(&pid, s).await.unwrap();
        let page = sessions.transcript_page(&pid, &id, None, Some(2)).await.unwrap();
        assert_eq!(page.runs.len(), 2);
        assert!(sessions.pages.take(&pid, &id).is_none(), "{kind}");
    }
}
