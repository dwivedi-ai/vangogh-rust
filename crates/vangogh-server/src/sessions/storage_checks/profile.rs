//! Run in isolation. Measure the public page path, including storage resolution,
//! separately from the large native message log exercised by replay::tests.
use super::*;
use crate::jsonl::process_read_bytes;
use std::time::Instant;

fn memory() -> String {
    fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .filter(|line| line.starts_with("VmRSS:") || line.starts_with("VmHWM:"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[tokio::test]
#[ignore = "long session metadata, process counters need --ignored --test-threads=1"]
async fn history_profile_session_pages() {
    let (_root, sessions, project) = project().await;
    let other = sessions.ws.create_project("Independent", "").await.unwrap().id;
    let mut anchor = None;
    let mut rows = 0;
    let mut bytes = 0;
    for level in 0..=8 {
        let count = if level == 0 { 3_000 } else { 1_000 };
        let mut source = transcript(&sessions, &project, count).await;
        for run in &mut source.runs {
            run.info.prompt = "x".repeat(1_000);
        }
        let id = source.id.clone();
        let path = sessions.path(&project, &id).await.unwrap();
        source.fork_of = anchor;
        source.inherited_runs = (rows > 0).then_some(rows);
        rows += count;
        anchor = Some(ForkRef { session_id: id.clone(), run_id: source.runs.last().unwrap().info.run_id.clone() });
        // Generate each already-dehydrated owner directly, so fixture creation
        // does not warm a page cache or exercise earlier owners repeatedly.
        fs::write(&path, serde_json::to_vec_pretty(&source).unwrap()).unwrap();
        drop(source);
        bytes += path.metadata().unwrap().len();
        if !matches!(level, 0 | 8) {
            continue;
        }
        let other_run = sessions.begin_run(&other, None, "other", "Other project", tests::run).await.unwrap();
        let mut done = tests::entry(&other_run, &other);
        done.info.status = RunStatus::Completed;
        sessions.note_run("other", &done);
        let before = process_read_bytes();
        let start = Instant::now();
        let (cold, other_elapsed) = tokio::join!(biased; sessions.transcript_page(&project, &id, None, Some(20)), async {
            sessions.retry_pending_for(&other).await.unwrap();
            start.elapsed()
        });
        let cold = cold.unwrap();
        let cold_ms = start.elapsed();
        let cold_read = process_read_bytes() - before;
        assert_eq!(cold.runs.len(), 20);
        assert_eq!(cold.info.run_count, count);
        assert!(cold.runs.iter().all(|run| run.text.len() == 4_000 && run.info.prompt.len() == 1_000));
        let before = process_read_bytes();
        let start = Instant::now();
        let warm = sessions.transcript_page(&project, &id, None, Some(20)).await.unwrap();
        let warm_ms = start.elapsed();
        let warm_read = process_read_bytes() - before;
        assert_eq!(serde_json::to_value(&warm).unwrap(), serde_json::to_value(&cold).unwrap());
        let before = process_read_bytes();
        let start = Instant::now();
        let older = sessions.transcript_page(&project, &id, warm.older.as_deref(), Some(20)).await.unwrap();
        let older_ms = start.elapsed();
        let older_read = process_read_bytes() - before;
        assert_eq!(older.runs.len(), 20);
        assert_ne!(older.older, warm.older);
        eprintln!(
            "Session {rows} rows {bytes} B, latest {cold_ms:?} {cold_read} B, independent flush {other_elapsed:?}, warm {warm_ms:?} {warm_read} B, older {older_ms:?} {older_read} B, {}",
            memory()
        );
        assert!(cold_read >= bytes);
        assert!(warm_read < 200_000 && older_read < 200_000, "a warm page reread unrelated run metadata");
        let before = process_read_bytes();
        let start = Instant::now();
        let source = sessions.load(&project, &id).await.unwrap();
        let load = start.elapsed();
        let read = process_read_bytes() - before;
        assert_eq!(source.runs.len(), rows);
        let start = Instant::now();
        sessions.save(&project, source).await.unwrap();
        let save = start.elapsed();
        let written = path.metadata().unwrap().len();
        eprintln!("Session {rows} rows full load {load:?} {read} B, own save {save:?} {written} B, {}", memory());
    }
}
