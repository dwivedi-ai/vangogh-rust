//! Never compact edits replayed against a damaged or ambiguous base.
use std::fs;
use std::path::PathBuf;
use vangogh_doc::{Actor, Op, Transaction};
use vangogh_schema::{FractionalIndex, Node, NodeId, NodeKind};
use vangogh_server::{AppState, workspace::Workspace};

struct Fixture {
    home: tempfile::TempDir,
    file: String,
    snapshot: PathBuf,
    log: PathBuf,
    base: Vec<u8>,
    first: Vec<u8>,
    last: Vec<u8>,
    result: Vec<u8>,
}

async fn fixture() -> Fixture {
    let home = tempfile::tempdir().unwrap();
    let ws = Workspace::open(home.path()).await.unwrap();
    let project = ws.create_project("Shop", "").await.unwrap();
    let file = ws.create_file(&project.id, Some("Payment")).await.unwrap().id;
    let (snapshot, log) = ws.file_paths(&file).await.unwrap();
    let base = fs::read(&snapshot).unwrap();
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    fs::write(log.with_extension("base"), &base).unwrap();
    let mut doc = vangogh_io::load(&snapshot).unwrap();
    let id = NodeId::new(7, 1);
    let card = Node::new(id, NodeKind::Rectangle, Some(doc.pages()[0]), FractionalIndex::first(), "Card");
    let mut record = |op| {
        let change = doc.apply(Transaction::new(vec![op], Actor::User { id: "7".into() }, "Edit")).unwrap();
        let mut data = serde_json::to_vec(&change.tx).unwrap();
        data.push(b'\n');
        data
    };
    let first = record(Op::create(card));
    let last = record(Op::set(id, "name", "Pay now"));
    let result = vangogh_io::to_bytes(doc.document());
    Fixture { home, file, snapshot, log, base, first, last, result }
}

#[tokio::test]
async fn damaged_middle_record_keeps_every_byte_and_allows_exact_repair() {
    let case = fixture().await;
    let mut invalid = serde_json::to_vec(&Transaction::new(
        vec![Op::set(NodeId::new(12, 345), "name", "Missing")],
        Actor::System,
        "Invalid",
    ))
    .unwrap();
    invalid.push(b'\n');
    for bad in [b"{\"truncated\":\n".as_slice(), b"{}\n", &invalid] {
        let damaged = [case.first.as_slice(), bad, &case.last].concat();
        fs::write(&case.log, &damaged).unwrap();
        let app = AppState::open(case.home.path()).await.unwrap();
        let inspect = app.hub.peek_document(&case.file).await.unwrap_err();
        assert_eq!(inspect.status.as_u16(), 409);
        assert_eq!(inspect.code, "damaged_journal");
        let edit = app.hub.open(&case.file).await.err().expect("no editable partial replay");
        assert_eq!(edit.code, "damaged_journal");
        assert!(edit.message.contains(".vangogh/oplog/"));
        app.hub.flush_all().await.unwrap();
        assert_eq!(fs::read(&case.log).unwrap(), damaged);
        assert_eq!(fs::read(case.log.with_extension("base")).unwrap(), case.base);
        assert_eq!(fs::read(&case.snapshot).unwrap(), case.base);
    }
    // A recovery tool replaces only the damaged log with a known-good copy.
    fs::write(&case.log, [case.first, case.last].concat()).unwrap();
    let app = AppState::open(case.home.path()).await.unwrap();
    app.hub.open(&case.file).await.unwrap();
    assert_eq!(fs::read(&case.snapshot).unwrap(), case.result);
    assert!(fs::read(case.log).unwrap().is_empty());
}

#[tokio::test]
async fn crash_after_snapshot_uses_the_pinned_base_but_never_guesses_on_a_legacy_duplicate() {
    let case = fixture().await;
    let records = [case.first, case.last].concat();
    fs::write(&case.log, &records).unwrap();
    fs::write(&case.snapshot, &case.result).unwrap();
    let pinned = case.log.with_extension("base");
    fs::remove_file(&pinned).unwrap();
    let app = AppState::open(case.home.path()).await.unwrap();
    let error = app.hub.open(&case.file).await.err().expect("ambiguous duplicate");
    assert_eq!(error.code, "damaged_journal");
    assert_eq!(fs::read(&case.log).unwrap(), records);
    assert_eq!(fs::read(&case.snapshot).unwrap(), case.result);
    fs::write(&pinned, &case.base).unwrap();
    app.hub.open(&case.file).await.unwrap();
    assert_eq!(fs::read(&case.snapshot).unwrap(), case.result);
    assert!(fs::read(&case.log).unwrap().is_empty());
    assert!(!pinned.exists());
}

#[tokio::test]
async fn a_changed_active_journal_preserves_the_open_design_through_export_and_repair() {
    use axum::http::{Method, StatusCode};
    let home = tempfile::tempdir().unwrap();
    let app = AppState::open(home.path()).await.unwrap();
    let project = app.ws.create_project("Shop", "").await.unwrap();
    let file = app.ws.create_file(&project.id, Some("Payment")).await.unwrap().id;
    let (snapshot, log) = app.ws.file_paths(&file).await.unwrap();
    let initial = fs::read(&snapshot).unwrap();
    let doc = app.hub.open(&file).await.unwrap();
    let session = app.hub.join(&doc).await.session;
    let page = vangogh_io::load(&snapshot).unwrap().pages()[0];
    let id = NodeId::new(session, 1);
    let card = Node::new(id, NodeKind::Rectangle, Some(page), FractionalIndex::first(), "Still visible");
    app.hub.apply_ops(&doc, session, vec![Op::create(card)], "Add card").await.unwrap();
    let original = fs::read(&log).unwrap();
    fs::write(&log, b"external").unwrap();
    let err = app.hub.snapshot(&doc).await.unwrap_err();
    assert_eq!(err.status, StatusCode::CONFLICT);
    assert_eq!(err.code, "journal_changed");
    assert!(!err.message.contains(home.path().to_str().unwrap()));
    let edit = app.hub.apply_ops(&doc, session, vec![Op::set(id, "name", "Refused")], "Rename").await.unwrap_err();
    assert_eq!(edit.code, "journal_changed");
    assert_eq!(app.hub.close(&file).await.unwrap_err().code, "journal_changed");
    let again = app.hub.open(&file).await.unwrap();
    assert!(std::sync::Arc::ptr_eq(&doc, &again));
    assert_eq!(fs::read(log.with_extension("base")).unwrap(), initial);
    assert_eq!(fs::read(&snapshot).unwrap(), initial);
    assert_eq!(fs::read(&log).unwrap(), b"external");

    let (status, bytes) = crate::support::call_raw(
        &vangogh_server::router(app.clone()),
        Method::GET,
        &format!("/api/files/{file}/export/vangogh"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (copy, _) = vangogh_io::checked_unbundle(std::str::from_utf8(&bytes).unwrap(), "Export").unwrap();
    assert_eq!(copy.get(id).unwrap().name, "Still visible");

    fs::write(&log, original).unwrap();
    app.hub.snapshot(&doc).await.unwrap();
    assert_eq!(vangogh_io::load(&snapshot).unwrap().get(id).unwrap().name, "Still visible");
    assert!(fs::read(log).unwrap().is_empty());
    app.hub.close(&file).await.unwrap();
}
