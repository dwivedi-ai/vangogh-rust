//! Local storage contracts and byte-for-byte compatibility with the server's workspace.

use async_trait::async_trait;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use vangogh_doc::{Actor, Doc, Op, Transaction};
use vangogh_schema::{FractionalIndex, Node, NodeId, NodeKind};
use vangogh_store::fs::{FsFile, FsLayout, FsStore, layout};
use vangogh_store::{BlobStore, DocStore, Error, Record, Snapshot};

/// A project index like the server's Workspace: project id → folder, file id → (folder, name).
struct Index {
    projects: HashMap<String, PathBuf>,
    files: HashMap<String, FsFile>,
}

#[async_trait]
impl FsLayout for Index {
    async fn file(&self, file_id: &str) -> Option<FsFile> {
        self.files.get(file_id).cloned()
    }
    async fn project_dir(&self, project_id: &str) -> Option<PathBuf> {
        self.projects.get(project_id).cloned()
    }
}

fn index(root: &Path) -> Arc<Index> {
    let dir = |p: &str| root.join(p);
    let file = |p: &str, name: &str| FsFile { project_dir: dir(p), file_name: name.into() };
    Arc::new(Index {
        projects: [("P1".into(), dir("Web")), ("P2".into(), dir("Brand"))].into(),
        files: [("F1".into(), file("Web", "Login.vangogh")), ("F2".into(), file("Web", "Home.vangogh"))].into(),
    })
}

fn rec(lsn: u64) -> Record {
    Record::new(lsn, format!("{{\"lsn\":{lsn},\"tx\":\"é\"}}"))
}

fn conflict<T: std::fmt::Debug>(r: vangogh_store::Result<T>, step: &str) {
    assert!(matches!(r, Err(Error::Conflict(_))), "{step}: expected a conflict, got {r:?}");
}

#[tokio::test]
async fn files_have_independent_logs_snapshots_and_session_counters() {
    let dir = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(dir.path()));
    let [a, b] = ["F1", "F2"];
    let lsns = |l: &vangogh_store::Loaded| l.tail.iter().map(|r| r.lsn).collect::<Vec<_>>();
    let empty = store.load(a).await.unwrap();
    assert_eq!((empty.snapshot.is_none(), empty.tail.len(), empty.next_lsn()), (true, 0, 1), "a new file is empty");

    store.append(a, vec![]).await.unwrap();
    store.append(a, vec![rec(1), rec(2)]).await.unwrap();
    store.append(a, vec![rec(3)]).await.unwrap();
    let l = store.load(a).await.unwrap();
    assert_eq!(l.tail, vec![rec(1), rec(2), rec(3)], "records come back in order, byte for byte");
    assert_eq!(l.next_lsn(), 4);

    conflict(store.append(a, vec![rec(5)]).await, "a gap");
    conflict(store.append(a, vec![rec(3)]).await, "a repeated lsn");
    conflict(store.append(a, vec![rec(4), rec(6)]).await, "a gap inside a batch");
    conflict(store.append(b, vec![rec(2)]).await, "a log starts at 1");
    assert_eq!(lsns(&store.load(a).await.unwrap()), [1, 2, 3], "a refused batch writes nothing");

    store.append(b, vec![rec(1)]).await.unwrap();
    assert_eq!(lsns(&store.load(b).await.unwrap()), [1], "files are independent");

    store.put_snapshot(a, Snapshot { lsn: 2, data: b"doc@2".to_vec() }).await.unwrap();
    let l = store.load(a).await.unwrap();
    assert_eq!(l.snapshot, Some(Snapshot { lsn: 2, data: b"doc@2".to_vec() }));
    assert_eq!(lsns(&l), [3], "the records after the snapshot are kept, the ones it covers are not");
    conflict(store.put_snapshot(a, Snapshot { lsn: 1, data: b"x".to_vec() }).await, "a snapshot older than the base");
    conflict(store.put_snapshot(a, Snapshot { lsn: 4, data: b"x".to_vec() }).await, "a snapshot past the log");
    assert_eq!(store.load(a).await.unwrap().snapshot.unwrap().data, b"doc@2", "a refused snapshot changes nothing");

    store.append(a, vec![rec(4)]).await.unwrap();
    store.put_snapshot(a, Snapshot { lsn: 4, data: b"doc@4".to_vec() }).await.unwrap();
    let l = store.load(a).await.unwrap();
    assert_eq!(
        (l.snapshot.as_ref().unwrap().lsn, l.tail.len(), l.next_lsn()),
        (4, 0, 5),
        "a snapshot of the whole log"
    );
    store.put_snapshot(a, Snapshot { lsn: 4, data: b"doc@4 again".to_vec() }).await.unwrap();
    assert_eq!(store.load(a).await.unwrap().snapshot.unwrap().data, b"doc@4 again", "a snapshot may be replaced");
    store.append(a, vec![rec(5)]).await.unwrap();
    assert_eq!(lsns(&store.load(a).await.unwrap()), [5]);

    assert_eq!(store.session_counter(a).await.unwrap(), None);
    store.set_session_counter(a, 32).await.unwrap();
    store.set_session_counter(a, 64).await.unwrap();
    assert_eq!(store.session_counter(a).await.unwrap(), Some(64));
    assert_eq!(store.session_counter(b).await.unwrap(), None);

    store.purge(a).await.unwrap();
    let l = store.load(a).await.unwrap();
    assert_eq!((l.snapshot, l.tail.len()), (None, 0), "purged");
    assert_eq!(store.session_counter(a).await.unwrap(), None);
    store.append(a, vec![rec(1)]).await.unwrap();
    assert_eq!(lsns(&store.load(b).await.unwrap()), [1], "purging one file leaves the others");
}

#[tokio::test]
async fn blobs_are_content_addressed_and_project_scoped() {
    let dir = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(dir.path()));
    let [p, q] = ["P1", "P2"];
    let (one, two) = (b"\x89PNG one".to_vec(), b"\x89PNG two!".to_vec());
    let h1 = store.put(p, one.clone()).await.unwrap();
    assert_eq!(h1, vangogh_store::sha256_hex(&one), "content-addressed by SHA-256");
    assert_eq!(store.put(p, one.clone()).await.unwrap(), h1, "stored once");
    let h2 = store.put(p, two.clone()).await.unwrap();
    assert_eq!(store.get(p, &h1).await.unwrap(), Some(one.clone()));
    assert!(store.exists(p, &h2).await.unwrap());
    let list = store.list(p).await.unwrap();
    let mut want = vec![(h1.clone(), one.len() as u64), (h2.clone(), two.len() as u64)];
    want.sort();
    assert_eq!(list.iter().map(|b| (b.hash.clone(), b.size)).collect::<Vec<_>>(), want, "listed by hash");
    assert!(list.iter().all(|b| b.stored_at > 0));

    assert_eq!(store.get(q, &h1).await.unwrap(), None, "projects are separate");
    assert!(!store.exists(q, &h1).await.unwrap());
    assert!(store.list(q).await.unwrap().is_empty());
    let bad = store.get(p, "../../etc/passwd").await;
    assert!(matches!(bad, Err(Error::Invalid(_))), "only hashes are names: {bad:?}");

    store.delete(p, &h1).await.unwrap();
    store.delete(p, &h1).await.unwrap();
    assert_eq!(store.get(p, &h1).await.unwrap(), None);
    assert_eq!(store.list(p).await.unwrap().len(), 1);
    assert_eq!(store.put(p, one).await.unwrap(), h1, "a deleted blob can come back");
}

#[tokio::test]
async fn unknown_files_and_projects_are_not_found() {
    let dir = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(dir.path()));
    assert!(matches!(store.load("F9").await, Err(vangogh_store::Error::NotFound(_))));
    assert!(matches!(store.put("P9", vec![1]).await, Err(vangogh_store::Error::NotFound(_))));
}

fn edits(doc: &mut Doc) -> Vec<Transaction> {
    let page = doc.pages()[0];
    let id = NodeId::new(1, 1);
    let mut rect = Node::new(id, NodeKind::Rectangle, Some(page), FractionalIndex::first(), "Card «é»");
    rect.size = vangogh_schema::Size::new(120.0, 80.5);
    let txs = [
        Transaction::new(vec![Op::create(rect)], Actor::User { id: "s1".into() }, "Add card"),
        Transaction::new(vec![Op::set(id, "opacity", 0.25)], Actor::System, "Fade"),
        Transaction::new(vec![Op::set(id, "name", "Hero\ncard")], Actor::User { id: "s1".into() }, "Rename"),
    ];
    txs.into_iter().map(|tx| doc.apply(tx).unwrap().tx).collect()
}

/// What `docs.rs::append_oplog` writes for each transaction.
fn today_log_line(tx: &Transaction) -> Vec<u8> {
    let mut line = serde_json::to_vec(tx).unwrap();
    line.push(b'\n');
    line
}

#[tokio::test]
async fn writes_exactly_what_the_server_writes_today() {
    let dir = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(dir.path()));
    let web = dir.path().join("Web");
    let meta = layout::meta_dir(&web);

    // A new file: its first snapshot (`vangogh_io::save` of the new document).
    let mut doc = Doc::new_with_page("Page 1");
    store.put_snapshot("F1", Snapshot { lsn: 0, data: vangogh_io::to_bytes(doc.document()) }).await.unwrap();
    assert_eq!(std::fs::read(web.join("Login.vangogh")).unwrap(), vangogh_io::to_bytes(doc.document()));

    // Commits: one line per transaction, appended and synced.
    let base = doc.clone();
    let txs = edits(&mut doc);
    for (i, tx) in txs.iter().enumerate() {
        store.append("F1", vec![Record::new(i as u64 + 1, serde_json::to_vec(tx).unwrap())]).await.unwrap();
    }
    let log = std::fs::read(meta.join("oplog").join("F1.log")).unwrap();
    assert_eq!(log, txs.iter().flat_map(today_log_line).collect::<Vec<u8>>(), "the op log, byte for byte");

    // Recovery reads it back as the server's replay does.
    let loaded = store.load("F1").await.unwrap();
    let mut replayed =
        vangogh_io::parse_document(std::str::from_utf8(&loaded.snapshot.unwrap().data).unwrap(), "x").unwrap();
    assert_eq!(replayed.document(), base.document());
    for r in loaded.tail {
        replayed.apply(serde_json::from_slice(&r.data).unwrap()).unwrap();
    }
    assert_eq!(replayed.document(), doc.document());

    // The snapshot after the quiet period: the document's bytes, and the log truncated to an
    // empty file (`File::create`), as today.
    store.put_snapshot("F1", Snapshot { lsn: 3, data: vangogh_io::to_bytes(doc.document()) }).await.unwrap();
    assert_eq!(std::fs::read(web.join("Login.vangogh")).unwrap(), vangogh_io::to_bytes(doc.document()));
    assert_eq!(vangogh_io::load(&web.join("Login.vangogh")).unwrap().document(), doc.document());
    assert_eq!(std::fs::read(meta.join("oplog").join("F1.log")).unwrap(), b"", "truncated, not removed");

    // The session counter (`docs.rs::save_session_lease`).
    store.set_session_counter("F1", 32).await.unwrap();
    assert_eq!(std::fs::read(meta.join("ids").join("F1.json")).unwrap(), br#"{"nextSession":32}"#);

    // Blobs: `<project>/.vangogh/blobs/<sha256>`, the bytes as uploaded, no temp files left.
    let png = b"\x89PNG\r\n\x1a\n pixels".to_vec();
    let hash = store.put("P1", png.clone()).await.unwrap();
    assert_eq!(std::fs::read(meta.join("blobs").join(&hash)).unwrap(), png);
    assert_eq!(std::fs::read_dir(meta.join("blobs")).unwrap().count(), 1);

    // Nothing else appeared in the project folder.
    let relative = |p: PathBuf| p.strip_prefix(&web).unwrap().display().to_string().replace('\\', "/");
    let mut tree: Vec<String> = walk(&web).into_iter().map(relative).collect();
    tree.sort();
    assert_eq!(
        tree,
        [
            ".vangogh/blobs/".to_string() + &hash,
            ".vangogh/ids/F1.json".into(),
            ".vangogh/oplog/F1.log".into(),
            "Login.vangogh".into()
        ]
    );
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() { out.extend(walk(&p)) } else { out.push(p) }
    }
    out
}

#[tokio::test]
async fn reads_logs_the_server_wrote_and_survives_a_torn_line() {
    let dir = tempfile::tempdir().unwrap();
    let web = dir.path().join("Web");
    let mut doc = Doc::new_with_page("Page 1");
    vangogh_io::save(&web.join("Login.vangogh"), doc.document()).unwrap();
    let txs = edits(&mut doc);
    // Written by today's server, then a crash mid-append: half a line, a multi-byte char cut.
    let mut log: Vec<u8> = txs[..2].iter().flat_map(today_log_line).collect();
    let torn = today_log_line(&txs[2]);
    log.extend_from_slice(&torn[..torn.len() / 2]);
    std::fs::create_dir_all(web.join(".vangogh/oplog")).unwrap();
    std::fs::write(web.join(".vangogh/oplog/F1.log"), &log).unwrap();

    let store = FsStore::new(index(dir.path()));
    let loaded = store.load("F1").await.unwrap();
    assert_eq!(loaded.snapshot.as_ref().unwrap().lsn, 0, "after a restart the snapshot on disk is lsn 0");
    assert_eq!(loaded.tail.iter().map(|r| r.lsn).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(loaded.tail[1].data, serde_json::to_vec(&txs[1]).unwrap());
    assert_eq!(loaded.dropped, 1, "the torn line");

    // Recovery as today: snapshot the recovered state (truncating the log), then go on.
    store.put_snapshot("F1", Snapshot { lsn: 2, data: b"recovered".to_vec() }).await.unwrap();
    store.append("F1", vec![Record::new(3, b"{\"n\":3}".to_vec())]).await.unwrap();
    assert_eq!(std::fs::read(web.join(".vangogh/oplog/F1.log")).unwrap(), b"{\"n\":3}\n");

    // A new process numbers from its snapshot again.
    let restarted = FsStore::new(index(dir.path()));
    let again = restarted.load("F1").await.unwrap();
    assert_eq!((again.snapshot.unwrap().lsn, again.tail.iter().map(|r| r.lsn).collect::<Vec<_>>()), (0, vec![1]));
    restarted.append("F1", vec![Record::new(2, b"{\"n\":4}".to_vec())]).await.unwrap();
    assert_eq!(std::fs::read(web.join(".vangogh/oplog/F1.log")).unwrap(), b"{\"n\":3}\n{\"n\":4}\n");
}

#[tokio::test]
async fn damaged_journal_never_skips_a_complete_line_or_republishes_its_snapshot() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let web = dir.path().join("Web");
    let path = web.join(".vangogh/oplog/F1.log");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(web.join("Login.vangogh"), b"snapshot").unwrap();
    fs::write(path.with_extension("base"), b"replay base").unwrap();
    for damaged in [
        b"{\"n\":1}\n{\"bad\":\n{\"n\":3}\n".as_slice(),
        b"{\"n\":1}\n{\"bad\":\n",
        b"{\"n\":1}\n{\"bad\":!}",
        b"{\"n\":1}\n\"\xff\"\n",
    ] {
        let store = FsStore::new(index(dir.path()));
        fs::write(&path, damaged).unwrap();
        assert!(matches!(store.load("F1").await, Err(Error::Corrupt(_))));
        assert!(store.put_snapshot("F1", Snapshot { lsn: 1, data: b"discard".to_vec() }).await.is_err());
        assert!(store.append("F1", vec![rec(2)]).await.is_err());
        assert_eq!(fs::read(&path).unwrap(), damaged);
        assert_eq!(fs::read(path.with_extension("base")).unwrap(), b"replay base");
        assert_eq!(fs::read(web.join("Login.vangogh")).unwrap(), b"snapshot");
    }
}

#[tokio::test]
async fn a_zero_filled_torn_append_is_dropped_like_any_torn_append() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Web/.vangogh/oplog/F1.log");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let complete = [rec(1).data, b"\n".to_vec(), rec(2).data, b"\n".to_vec()].concat();
    // Power loss on FAT/exFAT (or ext4 data=writeback): the size grew, the bytes are zeros, or a
    // partial record runs into zeros.
    for tail in [vec![0u8; 64], [&rec(3).data[..5], &[0u8; 32][..]].concat()] {
        fs::write(&path, [complete.clone(), tail].concat()).unwrap();
        let store = FsStore::new(index(dir.path()));
        let loaded = store.load("F1").await.unwrap();
        assert_eq!((loaded.tail, loaded.dropped), (vec![rec(1), rec(2)], 1));
        store.append("F1", vec![rec(3)]).await.unwrap();
        let again = FsStore::new(index(dir.path())).load("F1").await.unwrap();
        assert_eq!((again.tail, again.dropped), (vec![rec(1), rec(2), rec(3)], 0));
    }
    // Zeros inside a complete line are still damage, never skipped.
    let damaged = [rec(1).data, b"\n\0\0\n".to_vec(), rec(2).data, b"\n".to_vec()].concat();
    fs::write(&path, &damaged).unwrap();
    assert!(matches!(FsStore::new(index(dir.path())).load("F1").await, Err(Error::Corrupt(_))));
}

fn journal_changed<T: std::fmt::Debug>(r: vangogh_store::Result<T>, step: &str) {
    assert!(matches!(r, Err(Error::JournalChanged)), "{step}: expected an edit journal conflict, got {r:?}");
}

#[tokio::test]
async fn journal_ending_distinguishes_complete_no_newline_and_stale_torn_fragments() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Web/.vangogh/oplog/F1.log");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, rec(1).data).unwrap();
    let store = FsStore::new(index(dir.path()));
    assert_eq!(store.load("F1").await.unwrap().tail, [rec(1)]);
    store.append("F1", vec![rec(2)]).await.unwrap();
    let mut damaged = fs::read(&path).unwrap();
    damaged.extend_from_slice(b"{\"label\":\"Caf\xc3");
    fs::write(&path, &damaged).unwrap();
    let store = FsStore::new(index(dir.path()));
    let loaded = store.load("F1").await.unwrap();
    assert_eq!(loaded.tail, [rec(1), rec(2)]);
    assert_eq!(loaded.dropped, 1);
    *damaged.last_mut().unwrap() = b'x';
    fs::write(&path, &damaged).unwrap();
    journal_changed(store.append("F1", vec![rec(3)]).await, "changed after load");
    assert_eq!(fs::read(&path).unwrap(), damaged);
    let fresh = FsStore::new(index(dir.path()));
    fresh.append("F1", vec![rec(3)]).await.unwrap();
    let recovered = fresh.load("F1").await.unwrap();
    assert_eq!(recovered.tail, [rec(1), rec(2), rec(3)]);
    assert_eq!(recovered.dropped, 0);
}

#[tokio::test]
async fn stale_journal_cannot_be_extended_or_compacted_even_after_a_same_size_replacement() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(dir.path()));
    let file = dir.path().join("Web/Login.vangogh");
    let path = dir.path().join("Web/.vangogh/oplog/F1.log");
    store.put_snapshot("F1", Snapshot { lsn: 0, data: b"before".to_vec() }).await.unwrap();
    let base = store.snapshot_revision("F1").await.unwrap();
    store.append_checked("F1", vec![rec(1)], Some(&base)).await.unwrap();
    let prior = fs::read(&path).unwrap();
    let mut replaced = rec(9).data;
    replaced.push(b'\n');
    assert_eq!(prior.len(), replaced.len());
    let alternate = path.with_extension("replacement");
    fs::write(&alternate, &replaced).unwrap();
    #[cfg(unix)]
    fs::File::open(&alternate).unwrap().set_modified(path.metadata().unwrap().modified().unwrap()).unwrap();
    #[cfg(not(unix))]
    fs::OpenOptions::new().write(true).open(&alternate).unwrap().set_modified(std::time::UNIX_EPOCH).unwrap();
    fs::rename(alternate, &path).unwrap();
    let after = Snapshot { lsn: 1, data: b"after".to_vec() };
    journal_changed(store.append("F1", vec![rec(2)]).await, "append after replacement");
    journal_changed(store.put_snapshot_checked("F1", after, Some((&base, false))).await, "save after replacement");
    assert_eq!(fs::read(&path).unwrap(), replaced);
    assert_eq!(fs::read(path.with_extension("base")).unwrap(), b"before");
    assert_eq!(fs::read(&file).unwrap(), b"before");

    // A byte-exact restore or permission repair may change metadata.
    fs::write(&path, &prior).unwrap();
    let normal = path.metadata().unwrap().permissions();
    let mut locked = normal.clone();
    locked.set_readonly(true);
    fs::set_permissions(&path, locked).unwrap();
    fs::set_permissions(&path, normal).unwrap();
    store.append("F1", vec![rec(2)]).await.unwrap();
    let final_doc = Snapshot { lsn: 2, data: b"after both".to_vec() };
    store.put_snapshot_checked("F1", final_doc, Some((&base, false))).await.unwrap();
    assert_eq!(fs::read(&file).unwrap(), b"after both");
    assert!(fs::read(&path).unwrap().is_empty());
    assert!(!path.with_extension("base").exists());
    store.append("F1", vec![rec(3)]).await.unwrap();
    assert_eq!(store.load("F1").await.unwrap().tail, [rec(3)]);
}

#[tokio::test]
async fn a_cold_preview_cannot_rebind_a_writer_to_a_different_journal_at_the_same_lsn() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(dir.path()));
    store.append("F1", vec![rec(1)]).await.unwrap();
    let file = dir.path().join("Web/Login.vangogh");
    let log = dir.path().join("Web/.vangogh/oplog/F1.log");
    // An editor has loaded its input but has not finished opening. An
    // overlapping cold preview sees a valid replacement with the same LSN.
    let writer = store.load("F1").await.unwrap();
    assert_eq!(writer.tail, [rec(1)]);
    let changed = Record::new(1, r#"{"lsn":1,"tx":"ñ"}"#);
    let mut replaced = changed.data.clone();
    replaced.push(b'\n');
    let path = log.with_extension("replacement");
    fs::write(&path, &replaced).unwrap();
    fs::OpenOptions::new().write(true).open(&path).unwrap().set_modified(std::time::UNIX_EPOCH).unwrap();
    fs::rename(&path, &log).unwrap();
    assert_eq!(store.inspect("F1").await.unwrap().tail, [changed]);
    journal_changed(store.append("F1", vec![rec(2)]).await, "append after a preview");
    let snapshot = Snapshot { lsn: 1, data: b"editor state".to_vec() };
    journal_changed(store.put_snapshot("F1", snapshot).await, "compaction after a preview");
    assert_eq!(fs::read(&log).unwrap(), replaced);
    assert!(!file.exists());
}

#[tokio::test]
async fn journal_generation_guards_partial_rotation_removal_and_a_new_unseen_log() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(dir.path()));
    let file = dir.path().join("Web/Login.vangogh");
    let path = dir.path().join("Web/.vangogh/oplog/F1.log");
    assert!(store.load("F1").await.unwrap().tail.is_empty());
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"external").unwrap();
    journal_changed(store.append("F1", vec![rec(1)]).await, "unseen log");
    assert_eq!(fs::read(&path).unwrap(), b"external");
    fs::remove_file(&path).unwrap();
    store.append("F1", vec![rec(1), rec(2), rec(3)]).await.unwrap();
    let original = fs::read(&path).unwrap();
    let mut changed = original.clone();
    changed.extend_from_slice(b"more\n");
    fs::write(&path, &changed).unwrap();
    let snapshot = Snapshot { lsn: 2, data: b"partial".to_vec() };
    journal_changed(store.put_snapshot("F1", snapshot.clone()).await, "changed tail");
    assert!(!file.exists());
    assert_eq!(fs::read(&path).unwrap(), changed);
    fs::write(&path, original).unwrap();
    store.put_snapshot("F1", snapshot).await.unwrap();
    store.append("F1", vec![rec(4)]).await.unwrap();
    let tail = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    journal_changed(store.append("F1", vec![rec(5)]).await, "removed tail");
    let stale = Snapshot { lsn: 4, data: b"stale".to_vec() };
    journal_changed(store.put_snapshot("F1", stale).await, "removed before compaction");
    assert!(!path.exists());
    assert_eq!(fs::read(&file).unwrap(), b"partial");
    fs::write(&path, tail).unwrap();
    store.append("F1", vec![rec(5)]).await.unwrap();
    assert_eq!(store.load("F1").await.unwrap().tail, [rec(3), rec(4), rec(5)]);
}

#[tokio::test]
async fn a_partial_snapshot_keeps_the_later_lines() {
    let dir = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(dir.path()));
    let lines: Vec<Record> = (1..=4).map(|n| Record::new(n, format!("{{\"n\":{n}}}"))).collect();
    store.append("F1", lines).await.unwrap();
    store.put_snapshot("F1", Snapshot { lsn: 3, data: b"doc".to_vec() }).await.unwrap();
    let log = dir.path().join("Web/.vangogh/oplog/F1.log");
    assert_eq!(std::fs::read(&log).unwrap(), b"{\"n\":4}\n");
    // A record must be one line: the log is line-delimited.
    let bad = store.append("F1", vec![Record::new(5, b"{\n}".to_vec())]).await;
    assert!(matches!(bad, Err(vangogh_store::Error::Invalid(_))), "{bad:?}");
}

#[tokio::test]
async fn a_damaged_session_counter_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(dir.path()));
    std::fs::create_dir_all(dir.path().join("Web/.vangogh/ids")).unwrap();
    std::fs::write(dir.path().join("Web/.vangogh/ids/F1.json"), b"{nope").unwrap();
    assert!(matches!(store.session_counter("F1").await, Err(vangogh_store::Error::Corrupt(_))));
}

#[tokio::test]
async fn torn_append_during_a_disk_conflict_does_not_swallow_the_next_edit() {
    let dir = tempfile::tempdir().unwrap();
    let open = || FsStore::new(index(dir.path()));
    let file = dir.path().join("Web/Login.vangogh");
    let log = dir.path().join("Web/.vangogh/oplog/F1.log");
    let store = open();
    store.put_snapshot("F1", Snapshot { lsn: 0, data: b"base".to_vec() }).await.unwrap();
    let base = store.snapshot_revision("F1").await.unwrap();
    store.append_checked("F1", vec![rec(1)], Some(&base)).await.unwrap();
    let mut broken = std::fs::read(&log).unwrap();
    broken.extend_from_slice(br#"{"torn":"#);
    std::fs::write(&log, broken).unwrap();
    std::fs::write(&file, b"external").unwrap();

    let restarted = open();
    let state = restarted.load("F1").await.unwrap();
    assert_eq!(state.snapshot.unwrap().data, b"base");
    assert_eq!(state.dropped, 1);
    let recovered = Snapshot { lsn: 1, data: b"local".to_vec() };
    assert!(matches!(
        restarted.put_snapshot_checked("F1", recovered, Some((&base, false))).await,
        Err(Error::ExternalChange(_))
    ));
    restarted.append("F1", vec![rec(2)]).await.unwrap();
    assert_eq!(open().load("F1").await.unwrap().tail, [rec(1), rec(2)]);
    assert_eq!(std::fs::read(file).unwrap(), b"external");
}

#[tokio::test]
async fn restart_after_snapshot_rename_before_log_truncation() {
    let dir = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(dir.path()));
    store.put_snapshot("F1", Snapshot { lsn: 0, data: b"base".to_vec() }).await.unwrap();
    let base = store.snapshot_revision("F1").await.unwrap();
    store.append_checked("F1", vec![rec(1)], Some(&base)).await.unwrap();
    let new = Snapshot { lsn: 1, data: b"local".to_vec() };
    std::fs::write(dir.path().join("Web/Login.vangogh"), &new.data).unwrap();
    let restarted = FsStore::new(index(dir.path()));
    assert_eq!(restarted.load("F1").await.unwrap().tail, [rec(1)]);
    restarted.put_snapshot_checked("F1", new.clone(), Some((&base, false))).await.unwrap();
    let state = restarted.load("F1").await.unwrap();
    assert_eq!(state.snapshot, Some(new));
    assert!(state.tail.is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn a_linked_journal_cannot_be_appended_or_truncated_by_a_snapshot() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(dir.path()));
    let snapshot = dir.path().join("Web/Login.vangogh");
    let journal = dir.path().join("Web/.vangogh/oplog/F1.log");
    let copy = dir.path().join("other-file");
    store.put_snapshot("F1", Snapshot { lsn: 0, data: b"base".to_vec() }).await.unwrap();
    store.append("F1", vec![rec(1)]).await.unwrap();
    fs::hard_link(&journal, &copy).unwrap();
    let original = fs::read(&copy).unwrap();
    assert!(store.append("F1", vec![rec(2)]).await.is_err());
    let updated = Snapshot { lsn: 1, data: b"updated".to_vec() };
    assert!(store.put_snapshot("F1", updated.clone()).await.is_err());
    assert_eq!(fs::read(&copy).unwrap(), original);
    assert_eq!(fs::read(&snapshot).unwrap(), b"base", "reject before publishing the visible file");
    fs::remove_file(&copy).unwrap();
    store.put_snapshot("F1", updated).await.unwrap();
    assert_eq!(fs::read(&snapshot).unwrap(), b"updated");
    assert!(fs::read(&journal).unwrap().is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn immutable_copies_can_share_bytes_but_upload_cannot_touch_an_alias() {
    use std::{fs, time::SystemTime};
    let dir = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(dir.path()));
    let bytes = b"image".to_vec();
    let hash = store.put("P1", bytes.clone()).await.unwrap();
    let blob = dir.path().join("Web/.vangogh/blobs").join(&hash);
    let copy = dir.path().join("other-file");
    fs::hard_link(&blob, &copy).unwrap();
    fs::File::open(&copy).unwrap().set_modified(SystemTime::UNIX_EPOCH).unwrap();
    let modified = copy.metadata().unwrap().modified().unwrap();
    assert_eq!(store.get("P1", &hash).await.unwrap(), Some(bytes.clone()));
    assert_eq!(store.put("P1", bytes.clone()).await.unwrap(), hash);
    assert!(store.put_upload("P1", bytes).await.is_err());
    assert_eq!(copy.metadata().unwrap().modified().unwrap(), modified);
}

#[tokio::test]
async fn a_stale_guard_detects_rewritten_bytes_even_with_restored_size_and_time() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(dir.path()));
    let path = dir.path().join("Web/Login.vangogh");
    let base = vec![1; 128 * 1024 + 3];
    store.put_snapshot("F1", Snapshot { lsn: 0, data: base.clone() }).await.unwrap();
    let expected = store.snapshot_revision("F1").await.unwrap();
    assert_eq!(expected, vangogh_store::sha256_hex(&base));
    let modified = path.metadata().unwrap().modified().unwrap();
    let mut external = base;
    *external.last_mut().unwrap() = 2;
    fs::write(&path, &external).unwrap();
    fs::File::options().write(true).open(&path).unwrap().set_modified(modified).unwrap();
    assert_eq!(path.metadata().unwrap().modified().unwrap(), modified);
    let actual = vangogh_store::sha256_hex(&external);
    assert_eq!(store.snapshot_revision("F1").await.unwrap(), actual);
    for backup in [false, true] {
        let proposed = Snapshot { lsn: 0, data: b"new".to_vec() };
        let result = store.put_snapshot_checked("F1", proposed, Some((&expected, backup))).await;
        assert!(matches!(result, Err(Error::ExternalChange(ref hash)) if hash == &actual), "{result:?}");
        assert_eq!(fs::read(&path).unwrap(), external);
    }
}

#[tokio::test]
async fn a_corrupted_immutable_blob_is_not_reported_as_valid_or_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(dir.path()));
    let original = b"asset".to_vec();
    let hash = store.put("P1", original.clone()).await.unwrap();
    let file = dir.path().join("Web/.vangogh/blobs").join(&hash);
    std::fs::write(&file, b"changed").unwrap();
    assert!(matches!(store.get("P1", &hash).await, Err(Error::Corrupt(_))));
    assert!(matches!(store.put("P1", original).await, Err(Error::Corrupt(_))));
    assert_eq!(std::fs::read(&file).unwrap(), b"changed");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    assert!(matches!(store.list("P1").await, Err(Error::Corrupt(_))));
}

#[tokio::test]
async fn only_an_explicit_upload_renews_the_placement_grace_period() {
    use std::time::{Duration, SystemTime};

    let root = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(root.path()));
    let bytes = b"picture".to_vec();
    let hash = store.put("P1", bytes.clone()).await.unwrap();
    let file = root.path().join("Web/.vangogh/blobs").join(&hash);
    let old = SystemTime::now() - Duration::from_secs(2 * 86400);
    std::fs::OpenOptions::new().write(true).open(&file).unwrap().set_modified(old).unwrap();
    let modified = || file.metadata().unwrap().modified().unwrap();
    let before = modified();
    assert_eq!(store.put("P1", bytes.clone()).await.unwrap(), hash);
    assert_eq!(modified(), before);
    assert_eq!(store.put_upload("P1", bytes.clone()).await.unwrap(), hash);
    assert!(modified().elapsed().unwrap() < Duration::from_secs(86400));
    assert_eq!(store.get("P1", &hash).await.unwrap(), Some(bytes));
}

#[cfg(unix)]
#[tokio::test]
async fn blobs_reject_fifos_oversize_data_and_redirected_directories() {
    let root = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(root.path()));
    let bytes = b"picture".to_vec();
    let hash = store.put("P1", bytes.clone()).await.unwrap();
    let dir = root.path().join("Web/.vangogh/blobs");
    let file = dir.join(&hash);
    std::fs::OpenOptions::new()
        .write(true)
        .open(&file)
        .unwrap()
        .set_len(vangogh_store::fs::MAX_BLOB_BYTES as u64 + 1)
        .unwrap();
    assert!(matches!(store.get("P1", &hash).await, Err(Error::Corrupt(_))));
    assert!(store.exists("P1", &hash).await.is_err());
    std::fs::remove_file(&file).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(&file).status().unwrap().success());
    assert!(store.exists("P1", &hash).await.is_err());
    assert!(matches!(store.get("P1", &hash).await, Err(Error::Corrupt(_))));
    assert!(store.put_upload("P1", bytes.clone()).await.is_err());
    let other = tempfile::tempdir().unwrap();
    std::fs::write(other.path().join(&hash), &bytes).unwrap();
    std::fs::remove_file(&file).unwrap();
    std::fs::remove_dir(&dir).unwrap();
    std::os::unix::fs::symlink(other.path(), &dir).unwrap();
    assert!(store.get("P1", &hash).await.is_err());
    assert!(store.put_upload("P1", bytes).await.is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn storage_rejects_links_out_of_the_project_and_leaves_original_data_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(dir.path()));
    let web = dir.path().join("Web");
    std::fs::create_dir(&web).unwrap();
    std::os::unix::fs::symlink(other.path(), web.join(".vangogh")).unwrap();
    assert!(store.append("F1", vec![rec(1)]).await.is_err());
    assert!(store.set_session_counter("F1", 1).await.is_err());
    assert!(store.put("P1", b"image".to_vec()).await.is_err());
    assert_eq!(std::fs::read_dir(other.path()).unwrap().count(), 0);
    std::fs::remove_file(web.join(".vangogh")).unwrap();
    let log = web.join(".vangogh/oplog/F1.log");
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    let outside = other.path().join("untouched");
    std::fs::write(&outside, b"external").unwrap();
    std::os::unix::fs::symlink(&outside, &log).unwrap();
    assert!(store.load("F1").await.is_err());
    assert!(store.append("F1", vec![rec(1)]).await.is_err());
    assert_eq!(std::fs::read(outside).unwrap(), b"external");
}

/// No temp files left beside a design or its log.
fn leftovers(dir: &Path) -> Vec<PathBuf> {
    walk(dir).into_iter().filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(".vangogh.tmp-")).collect()
}

/// Wait until the store has hashed its own write off the lock (settled; see `fs/revision.rs`).
async fn settled() {
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
}

#[tokio::test]
async fn a_staged_snapshot_publishes_like_a_direct_one() {
    let dir = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(dir.path()));
    store.put_snapshot("F1", Snapshot { lsn: 0, data: b"base".to_vec() }).await.unwrap();
    let base = store.snapshot_revision("F1").await.unwrap();
    store.append_checked("F1", vec![rec(1), rec(2)], Some(&base)).await.unwrap();
    let data = b"after two edits".to_vec();
    let revision = vangogh_store::sha256_hex(&data);
    let staged = store.stage_snapshot("F1", data.clone(), revision.clone()).await.unwrap();
    assert_eq!(staged.revision(), revision);
    assert_eq!(std::fs::read(dir.path().join("Web/Login.vangogh")).unwrap(), b"base", "staging publishes nothing");
    store.put_staged("F1", 2, staged, Some((&base, false))).await.unwrap();
    let state = FsStore::new(index(dir.path())).load("F1").await.unwrap();
    assert_eq!(state.snapshot.unwrap().data, data);
    assert!(state.tail.is_empty());
    assert!(!dir.path().join("Web/.vangogh/oplog/F1.base").exists());
    assert_eq!(leftovers(dir.path()), Vec::<PathBuf>::new());
}

#[tokio::test]
async fn a_change_made_while_a_snapshot_was_staged_is_not_overwritten() {
    let dir = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(dir.path()));
    let path = dir.path().join("Web/Login.vangogh");
    store.put_snapshot("F1", Snapshot { lsn: 0, data: b"base".to_vec() }).await.unwrap();
    settled().await;
    let base = store.snapshot_revision("F1").await.unwrap();
    let staged = store.stage_snapshot("F1", b"ours".to_vec(), vangogh_store::sha256_hex(b"ours")).await.unwrap();
    // Same size, written in place, while the snapshot waited to be published.
    std::fs::write(&path, b"them").unwrap();
    let result = store.put_staged("F1", 0, staged, Some((&base, false))).await;
    assert!(
        matches!(result, Err(Error::ExternalChange(ref h)) if h == &vangogh_store::sha256_hex(b"them")),
        "{result:?}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"them");
    assert_eq!(leftovers(dir.path()), Vec::<PathBuf>::new(), "the staged bytes are removed");
}

#[tokio::test]
async fn the_first_edit_after_a_save_pins_the_saved_bytes_and_still_sees_outside_changes() {
    let dir = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(dir.path()));
    let path = dir.path().join("Web/Login.vangogh");
    let saved = vec![7u8; 300 * 1024];
    let revision = vangogh_store::sha256_hex(&saved);
    let staged = store.stage_snapshot("F1", saved.clone(), revision.clone()).await.unwrap();
    store.put_staged("F1", 0, staged, Some(("missing", false))).await.unwrap();
    // Straight after the save (not settled yet) and once settled, the pin is the saved bytes.
    store.append_checked("F1", vec![rec(1)], Some(&revision)).await.unwrap();
    assert_eq!(std::fs::read(dir.path().join("Web/.vangogh/oplog/F1.base")).unwrap(), saved);
    store.put_snapshot_checked("F1", Snapshot { lsn: 1, data: saved.clone() }, Some((&revision, false))).await.unwrap();
    settled().await;
    store.append_checked("F1", vec![rec(2)], Some(&revision)).await.unwrap();
    assert_eq!(std::fs::read(dir.path().join("Web/.vangogh/oplog/F1.base")).unwrap(), saved);
    // Recovery replays on the pinned bytes even if another program replaced the file.
    std::fs::write(&path, b"replaced").unwrap();
    let state = FsStore::new(index(dir.path())).load("F1").await.unwrap();
    assert_eq!(state.snapshot.unwrap().data, saved);
    // After a restart the log's lines are numbered from 1 again.
    assert_eq!(state.tail.iter().map(|r| r.data.clone()).collect::<Vec<_>>(), [rec(2).data]);
    assert_eq!(leftovers(dir.path()), Vec::<PathBuf>::new());

    // Settled and then rewritten in place with the same size: the first edit refuses it.
    let fresh = tempfile::tempdir().unwrap();
    let store = FsStore::new(index(fresh.path()));
    let path = fresh.path().join("Web/Login.vangogh");
    store.put_snapshot("F1", Snapshot { lsn: 0, data: saved.clone() }).await.unwrap();
    settled().await;
    assert_eq!(store.snapshot_revision("F1").await.unwrap(), revision);
    let mut external = saved.clone();
    external[0] = 8;
    std::fs::write(&path, &external).unwrap();
    let result = store.append_checked("F1", vec![rec(1)], Some(&revision)).await;
    assert!(
        matches!(result, Err(Error::ExternalChange(ref h)) if h == &vangogh_store::sha256_hex(&external)),
        "{result:?}"
    );
    assert!(!fresh.path().join("Web/.vangogh/oplog/F1.base").exists());
}

#[tokio::test]
async fn a_snapshot_staged_before_its_file_moved_is_published_at_the_new_place() {
    let dir = tempfile::tempdir().unwrap();
    let before = FsStore::new(index(dir.path()));
    let staged = before.stage_snapshot("F1", b"moved".to_vec(), vangogh_store::sha256_hex(b"moved")).await.unwrap();
    // The same file id, now in another project folder.
    let moved = Arc::new(Index {
        projects: [("P2".into(), dir.path().join("Brand"))].into(),
        files: [("F1".into(), FsFile { project_dir: dir.path().join("Brand"), file_name: "Login.vangogh".into() })]
            .into(),
    });
    FsStore::new(moved).put_staged("F1", 0, staged, None).await.unwrap();
    assert_eq!(std::fs::read(dir.path().join("Brand/Login.vangogh")).unwrap(), b"moved");
    assert!(!dir.path().join("Web/Login.vangogh").exists());
    assert_eq!(leftovers(dir.path()), Vec::<PathBuf>::new());
}
