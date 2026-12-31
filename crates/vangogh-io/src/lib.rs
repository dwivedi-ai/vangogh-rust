//! File I/O for vanGogh documents.
//!
//! v0 format: a `.vangogh` file is the JSON [`Document`] snapshot with `"format": "vangogh/0"`.
//! (The zip-like container with binary snapshot + blobs from docs/03 replaces it later; the
//! `format` tag and [`migrate`] keep old files loadable.) A copy taken out of its project also
//! carries its images: `"blobs": { "<sha256>": "<base64>" }` ([`bundle`], [`unbundle`]).

mod images;
pub use images::{
    CarriedImages, MAX_BLOB_BYTES, checked_unbundle, image_dimensions, load_with_images, save_with_images, sha256_hex,
    snapshot, sniff,
};

use base64::Engine;

use std::fs;
use std::io::Write;
use std::path::Path;
use vangogh_doc::Doc;
use vangogh_schema::{DOCUMENT_FORMAT, Document};

#[derive(Debug, thiserror::Error)]
pub enum IoError {
    #[error("could not read {path}: {source}")]
    Read { path: String, source: std::io::Error },
    #[error("could not write {path}: {source}")]
    Write { path: String, source: std::io::Error },
    #[error("{path} is not a valid vanGogh file: {message}")]
    Invalid { path: String, message: String },
    #[error(
        "{path} uses format {found:?}, which this version of vanGogh cannot read (newest supported: {DOCUMENT_FORMAT})"
    )]
    UnsupportedFormat { path: String, found: String },
}

/// One upgrade step: documents in format `from` become format `to`.
pub struct Migration {
    pub from: &'static str,
    pub to: &'static str,
    /// Rewrites the document JSON in place (the `format` tag is set by [`migrate`]).
    pub upgrade: fn(&mut serde_json::Value) -> Result<(), String>,
}

/// Every upgrade step, oldest first. Adding a format version means: bump `DOCUMENT_FORMAT`, add a
/// step here, and add a fixture of the old version under `fixtures/` (tests load each fixture).
pub const MIGRATIONS: &[Migration] = &[];

/// Bring an older document JSON up to the current format, one step at a time.
pub fn migrate(json: serde_json::Value) -> Result<serde_json::Value, String> {
    migrate_with(json, MIGRATIONS, DOCUMENT_FORMAT)
}

fn migrate_with(mut json: serde_json::Value, steps: &[Migration], current: &str) -> Result<serde_json::Value, String> {
    for _ in 0..=steps.len() {
        let format = json.get("format").and_then(|f| f.as_str()).ok_or("missing \"format\"")?.to_string();
        if format == current {
            return Ok(json);
        }
        let step = steps.iter().find(|m| m.from == format).ok_or_else(|| format!("unsupported format {format:?}"))?;
        (step.upgrade)(&mut json).map_err(|e| format!("upgrading {} → {}: {e}", step.from, step.to))?;
        json["format"] = serde_json::Value::String(step.to.into());
    }
    Err("migration steps form a cycle".into())
}

/// Parse and validate document JSON (from disk, the network, or an import), with its derived
/// geometry brought up to date ([`Doc::normalize_if_stale`]: a file from an older version, or
/// edited by hand, may lack it).
pub fn parse_document(text: &str, path_for_errors: &str) -> Result<Doc, IoError> {
    let raw: serde_json::Value = serde_json::from_str(text)
        .map_err(|e| IoError::Invalid { path: path_for_errors.into(), message: e.to_string() })?;
    parse_value(raw, path_for_errors)
}

fn parse_value(raw: serde_json::Value, path_for_errors: &str) -> Result<Doc, IoError> {
    let invalid = |message: String| IoError::Invalid { path: path_for_errors.into(), message };
    let found = raw.get("format").and_then(|f| f.as_str()).unwrap_or("").to_string();
    let json = migrate(raw).map_err(|_| IoError::UnsupportedFormat { path: path_for_errors.into(), found })?;
    let document: Document = serde_json::from_value(json).map_err(|e| invalid(e.to_string()))?;
    let mut doc = Doc::from_document(document).map_err(|e| invalid(e.message))?;
    // A document whose geometry can't be derived stays as written (still valid); one vanGogh saved
    // under the current rules is already up to date (no full layout pass).
    let _ = doc.normalize_if_stale();
    Ok(doc)
}

/// A `.vangogh` file to take out of its project (P3.4d): the document plus the images it uses,
/// read with `read_blob` (an image it can't read is left out; the file still opens, without it).
pub fn bundle(doc: &Doc, read_blob: impl Fn(&str) -> Option<Vec<u8>>) -> Vec<u8> {
    let blobs: serde_json::Map<String, serde_json::Value> = doc
        .refs()
        .filter_map(|(r, _)| match r {
            vangogh_doc::Ref::Image(hash) => read_blob(hash)
                .map(|bytes| (hash.clone(), base64::engine::general_purpose::STANDARD.encode(bytes).into())),
            _ => None,
        })
        .collect();
    with_images(doc.document(), blobs)
}

fn with_images(doc: &Document, blobs: serde_json::Map<String, serde_json::Value>) -> Vec<u8> {
    let mut json = serde_json::to_value(doc).expect("documents serialize");
    if !blobs.is_empty() {
        json["blobs"] = blobs.into();
    }
    serde_json::to_vec_pretty(&json).expect("documents serialize")
}

/// An image a `.vangogh` file carries: (its hash as the file names it, its bytes).
pub type CarriedBlob = (String, Vec<u8>);

/// A `.vangogh` file's document and the images it carries (none for a file saved in a project):
/// (hash as named in the file, bytes). Checking that a hash is its bytes' is the store's job.
pub fn unbundle(text: &str, path_for_errors: &str) -> Result<(Doc, Vec<CarriedBlob>), IoError> {
    let invalid = |message: String| IoError::Invalid { path: path_for_errors.into(), message };
    let mut raw: serde_json::Value = serde_json::from_str(text).map_err(|e| invalid(e.to_string()))?;
    let carried = match raw.as_object_mut().and_then(|o| o.remove("blobs")) {
        None => vec![],
        Some(serde_json::Value::Object(m)) => m
            .into_iter()
            .map(|(hash, data)| {
                let encoded = data.as_str().ok_or_else(|| invalid("a carried image must be base64".into()))?;
                if encoded.len() > MAX_BLOB_BYTES.div_ceil(3) * 4 {
                    return Err(invalid("a carried image exceeds 32 MB".into()));
                }
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(encoded)
                    .map_err(|_| invalid("a carried image isn't base64".into()))?;
                Ok((hash, bytes))
            })
            .collect::<Result<_, IoError>>()?,
        Some(_) => return Err(invalid("\"blobs\" must map image hashes to base64".into())),
    };
    Ok((parse_value(raw, path_for_errors)?, carried))
}

pub fn load(path: &Path) -> Result<Doc, IoError> {
    let p = path.display().to_string();
    let text = fs::read_to_string(path).map_err(|source| IoError::Read { path: p.clone(), source })?;
    parse_document(&text, &p)
}

/// Write `doc` to `path` atomically (temp file + fsync + rename), so a crash never leaves a
/// half-written file.
pub fn save(path: &Path, doc: &Document) -> Result<(), IoError> {
    write_atomic(path, &to_bytes(doc))
}

/// A document as a `.vangogh` file's bytes.
pub fn to_bytes(doc: &Document) -> Vec<u8> {
    serde_json::to_vec_pretty(doc).expect("documents serialize")
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), IoError> {
    stage(path, bytes)?.commit(path)
}

/// Bytes written and synced to a temp file next to their destination, waiting to replace it
/// ([`Staged::commit`]). Splitting [`write_atomic`] lets the slow part run without holding what
/// guards the destination's name (the server stages snapshots outside its project lock). Dropped
/// uncommitted, the temp file is removed.
#[derive(Debug)]
pub struct Staged(tempfile::NamedTempFile);

fn write_error(path: &Path, source: std::io::Error) -> IoError {
    IoError::Write { path: path.display().to_string(), source }
}

/// Create any missing parent directories before staging. Callers writing
/// inside an existing volume use [`stage_existing`] to avoid recreating it.
pub fn stage(path: &Path, bytes: &[u8]) -> Result<Staged, IoError> {
    fs::create_dir_all(parent_dir(path)).map_err(|e| write_error(path, e))?;
    stage_existing(path, bytes)
}

/// Stage in the destination directory using a private, exclusively created
/// file. A stale temp file or a concurrent save can never be truncated.
pub fn stage_existing(path: &Path, bytes: &[u8]) -> Result<Staged, IoError> {
    let mut temp = tempfile::Builder::new()
        .prefix(".vangogh.tmp-")
        .tempfile_in(parent_dir(path))
        .map_err(|e| write_error(path, e))?;
    temp.write_all(bytes).and_then(|()| temp.as_file().sync_all()).map_err(|e| write_error(path, e))?;
    Ok(Staged(temp))
}

/// A copy of the file at `src`, synced to a temp file next to `path`, waiting to replace it. The
/// kernel copies it (`copy_file_range` on Linux, `fclonefileat` on macOS): on a copy-on-write file
/// system (btrfs, XFS, APFS) that clones the blocks in milliseconds whatever the file's size, and
/// elsewhere the bytes still never pass through this process's memory.
pub fn stage_copy(src: &Path, path: &Path) -> Result<Staged, IoError> {
    let temp = tempfile::Builder::new()
        .prefix(".vangogh.tmp-")
        .tempfile_in(parent_dir(path))
        .map_err(|e| write_error(path, e))?;
    fs::copy(src, temp.path()).and_then(|_| temp.as_file().sync_all()).map_err(|e| write_error(path, e))?;
    Ok(Staged(temp))
}

impl Staged {
    /// Where the staged bytes are until [`Staged::commit`] renames them.
    pub fn path(&self) -> &Path {
        self.0.path()
    }

    /// Keep a source file's ordinary access and execute bits when replacing
    /// it. Never transfer elevated privileges to newly written content.
    pub fn commit_with_permissions(self, path: &Path, mode: fs::Permissions) -> Result<(), IoError> {
        #[cfg(unix)]
        let mode = {
            use std::os::unix::fs::PermissionsExt;
            fs::Permissions::from_mode(mode.mode() & 0o777)
        };
        let file = self.0.as_file();
        file.set_permissions(mode).and_then(|()| file.sync_all()).map_err(|e| write_error(path, e))?;
        self.commit(path)
    }

    /// Replace the existing destination atomically and make the rename durable.
    pub fn commit(self, path: &Path) -> Result<(), IoError> {
        self.0.persist(path).map_err(|e| write_error(path, e.error))?;
        sync_parent(path)
    }

    /// Publish a new file without overwriting a name taken since staging.
    pub fn commit_new(self, path: &Path) -> Result<(), IoError> {
        self.0.persist_noclobber(path).map_err(|e| write_error(path, e.error))?;
        sync_parent(path)
    }
}

fn sync_parent(_path: &Path) -> Result<(), IoError> {
    // The journal can only be truncated once the replacement itself is
    // durable. Directories can't be opened for syncing on Windows.
    #[cfg(unix)]
    fs::File::open(parent_dir(_path)).and_then(|d| d.sync_all()).map_err(|e| write_error(_path, e))?;
    Ok(())
}

fn parent_dir(path: &Path) -> &Path {
    path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_bundle_carries_the_images_it_uses_and_unbundles_to_the_same_document() {
        // P3.4d: a copy taken out of its project keeps its pictures.
        let mut doc = Doc::new_with_page("Page 1");
        let page = doc.pages()[0];
        let used = "ab".repeat(32);
        let index = vangogh_schema::FractionalIndex::first();
        let mut n = vangogh_schema::Node::new(
            vangogh_schema::NodeId::new(1, 1),
            vangogh_schema::NodeKind::Rectangle,
            Some(page),
            index,
            "Photo",
        );
        n.fills = vec![vangogh_schema::Paint::Image {
            hash: used.clone(),
            width: 2,
            height: 1,
            scale_mode: Default::default(),
            scale: 1.0,
            crop: None,
            rotation: None,
            filters: None,
            opacity: 1.0,
            visible: true,
        }];
        doc.apply(vangogh_doc::Transaction::new(vec![vangogh_doc::Op::create(n)], vangogh_doc::Actor::System, "t"))
            .unwrap();
        let bytes = bundle(&doc, |h| (h == used).then(|| vec![1, 2, 3]));
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("\"blobs\""));
        let (back, blobs) = unbundle(&text, "x.vangogh").unwrap();
        assert_eq!(back.document(), doc.document());
        assert_eq!(blobs, vec![(used, vec![1, 2, 3])]);
        // A plain file carries none; a broken one is refused.
        let (_, none) = unbundle(&String::from_utf8(to_bytes(doc.document())).unwrap(), "x").unwrap();
        assert!(none.is_empty());
        assert!(unbundle(&text.replace("\"AQID\"", "\"*\""), "x").is_err());
        let unread = String::from_utf8(bundle(&doc, |_| None)).unwrap();
        assert!(
            !unread.contains("\"blobs\"") && unbundle(&unread, "x").unwrap().1.is_empty(),
            "an image it can't read is left out"
        );
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/Login.vangogh");
        let doc = Doc::new_with_page("Page 1");
        save(&path, doc.document()).unwrap();
        assert_eq!(load(&path).unwrap().document(), doc.document());
        assert!(
            fs::read_dir(path.parent().unwrap()).unwrap().all(|e| !e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".tmp-"))
        );
    }

    #[test]
    fn loading_brings_stale_derived_geometry_up_to_date() {
        // A file written before group refits and stored auto layout (or edited by hand): its
        // groups and auto layout are made current on load, without a new version.
        use vangogh_doc::{Actor, Op, Transaction};
        use vangogh_schema::{Affine, AutoLayout, MainAlign, Node, NodeId, NodeKind, Size};
        let mut doc = Doc::new_with_page("Page 1");
        let page = doc.pages()[0];
        let id = |c| NodeId::new(1, c);
        let node = |doc: &Doc, c, kind, parent: NodeId, x: f64| {
            let mut n = Node::new(id(c), kind, Some(parent), doc.index_for_append(parent), "n");
            (n.transform, n.size) = (Affine::translate(x, 0.0), Size::new(10.0, 10.0));
            n
        };
        let mut row = node(&doc, 1, NodeKind::Frame, page, 0.0);
        row.auto_layout = Some(AutoLayout { gap: 5.0, ..Default::default() });
        let ops = vec![Op::create(row)];
        doc.apply(Transaction::new(ops, Actor::System, "row")).unwrap();
        for (c, kind, parent) in
            [(2, NodeKind::Rectangle, id(1)), (3, NodeKind::Rectangle, id(1)), (4, NodeKind::Group, page)]
        {
            let n = node(&doc, c, kind, parent, 0.0);
            doc.apply(Transaction::new(vec![Op::create(n)], Actor::System, "add")).unwrap();
        }
        let r = node(&doc, 5, NodeKind::Rectangle, id(4), 50.0);
        doc.apply(Transaction::new(vec![Op::create(r)], Actor::System, "add")).unwrap();
        let current = doc.document().clone();
        assert_eq!(current.derived, Some(vangogh_doc::DERIVE_RULES), "edits keep a document current");
        // Written before a rule existed, or edited by hand: no stamp.
        let mut stale = current.clone();
        Arc::make_mut(stale.nodes.get_mut(&id(3)).unwrap()).transform = Affine::IDENTITY;
        Arc::make_mut(stale.nodes.get_mut(&id(4)).unwrap()).size = Size::new(1.0, 1.0);
        stale.derived = None;
        let mut loaded = parse_document(&serde_json::to_string(&stale).unwrap(), "stale.vangogh").unwrap();
        assert_eq!(loaded.document(), &current, "normalized and stamped");
        assert_eq!(loaded.version(), 0);
        assert_eq!(loaded.normalize().unwrap(), 0, "a current document has nothing to change");
        // Stamped with older rules: normalized again.
        stale.derived = Some(vangogh_doc::DERIVE_RULES - 1);
        let again = parse_document(&serde_json::to_string(&stale).unwrap(), "old.vangogh").unwrap();
        assert_eq!(again.document(), &current);
        // Stamped as current: trusted, loaded as stored (no layout pass).
        stale.derived = Some(vangogh_doc::DERIVE_RULES);
        let trusted = parse_document(&serde_json::to_string(&stale).unwrap(), "saved.vangogh").unwrap();
        assert_eq!(trusted.document(), &stale);

        // Rule 1 still placed the second box at x=15 when switching to Auto,
        // retaining the old 5 px minimum even in a row that did not wrap.
        let mut old_row = current;
        old_row.derived = Some(1);
        let align = MainAlign::SpaceBetween;
        Arc::make_mut(old_row.nodes.get_mut(&id(1)).unwrap()).auto_layout.as_mut().unwrap().main_align = align;
        let mut loaded = parse_document(&serde_json::to_string(&old_row).unwrap(), "row.vangogh").unwrap();
        doc.apply(Transaction::new(vec![Op::set(id(1), "autoLayout.mainAlign", align)], Actor::System, "Auto"))
            .unwrap();
        assert_eq!(loaded.document(), doc.document());
        assert_eq!(loaded.get(id(3)).unwrap().transform.e, 10.);
        assert_eq!(loaded.version(), 0);
        assert_eq!(loaded.normalize_if_stale().unwrap(), 0);
    }

    #[test]
    fn staged_writes_replace_on_commit_and_clean_up_otherwise() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.vangogh");
        fs::write(&path, b"old").unwrap();
        let temps = || {
            fs::read_dir(dir.path())
                .unwrap()
                .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().contains(".tmp-"))
                .count()
        };
        // Two stagings of the same file don't collide; an uncommitted one leaves nothing behind.
        let (a, b) = (stage(&path, b"new").unwrap(), stage(&path, b"other").unwrap());
        assert_eq!(temps(), 2);
        drop(b);
        assert_eq!(fs::read(&path).unwrap(), b"old");
        a.commit(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(temps(), 0);
        // A failed commit (the destination is a directory) removes the temp file too.
        let blocked = dir.path().join("blocked");
        fs::create_dir_all(blocked.join("inside")).unwrap();
        assert!(stage(&blocked, b"x").unwrap().commit(&blocked).is_err());
        assert_eq!(temps(), 0);
    }

    #[test]
    fn existing_volume_staging_never_recreates_its_parent_or_overwrites_a_concurrent_file() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("disconnected");
        assert!(stage_existing(&missing.join("a.vangogh"), b"new").is_err());
        assert!(!missing.exists());
        let path = dir.path().join("a.vangogh");
        let staged = stage_existing(&path, b"new").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(staged.0.as_file().metadata().unwrap().permissions().mode() & 0o077, 0);
        }
        fs::write(&path, b"original").unwrap();
        assert!(
            matches!(staged.commit_new(&path), Err(IoError::Write { source, .. }) if source.kind() == std::io::ErrorKind::AlreadyExists)
        );
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        let second = dir.path().join("b.vangogh");
        stage_existing(&second, b"new").unwrap().commit_new(&second).unwrap();
        assert_eq!(fs::read(second).unwrap(), b"new");
    }

    #[test]
    fn migrations_run_step_by_step() {
        fn add_name(v: &mut serde_json::Value) -> Result<(), String> {
            v["name"] = "added".into();
            Ok(())
        }
        fn fail(_: &mut serde_json::Value) -> Result<(), String> {
            Err("broken".into())
        }
        let steps = [
            Migration {
                from: "t/1",
                to: "t/2",
                upgrade: |v| {
                    v["steps"] = 1.into();
                    Ok(())
                },
            },
            Migration { from: "t/0", to: "t/1", upgrade: add_name },
        ];
        let out = migrate_with(serde_json::json!({"format": "t/0"}), &steps, "t/2").unwrap();
        assert_eq!(out, serde_json::json!({"format": "t/2", "name": "added", "steps": 1}));
        assert!(migrate_with(serde_json::json!({"format": "t/9"}), &steps, "t/2").unwrap_err().contains("unsupported"));
        let bad = [Migration { from: "t/0", to: "t/1", upgrade: fail }];
        assert_eq!(
            migrate_with(serde_json::json!({"format": "t/0"}), &bad, "t/1").unwrap_err(),
            "upgrading t/0 → t/1: broken"
        );
        let cycle = [
            Migration { from: "t/0", to: "t/1", upgrade: add_name },
            Migration { from: "t/1", to: "t/0", upgrade: add_name },
        ];
        assert!(migrate_with(serde_json::json!({"format": "t/0"}), &cycle, "t/2").unwrap_err().contains("cycle"));
    }

    /// Every fixture (one per format version, `fixtures/<format>.vangogh`) still loads, migrated to
    /// the current format, and the current one round-trips unchanged.
    #[test]
    fn fixtures_of_every_format_load() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures");
        let mut seen = vec![];
        for e in fs::read_dir(&dir).unwrap() {
            let path = e.unwrap().path();
            let doc = load(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert_eq!(doc.document().format, DOCUMENT_FORMAT);
            let raw: serde_json::Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
            seen.push(raw["format"].as_str().unwrap().to_string());
            if raw["format"] == DOCUMENT_FORMAT {
                let text = fs::read_to_string(&path).unwrap();
                assert_eq!(
                    serde_json::to_string_pretty(doc.document()).unwrap(),
                    text.trim_end(),
                    "{} round-trips",
                    path.display()
                );
            }
        }
        let mut want: Vec<String> = MIGRATIONS.iter().map(|m| m.from.to_string()).collect();
        want.push(DOCUMENT_FORMAT.into());
        for f in want {
            assert!(seen.contains(&f), "missing a fixture for format {f}");
        }
    }

    #[test]
    fn rejects_garbage_future_formats_and_invalid_trees() {
        assert!(matches!(parse_document("nope", "x"), Err(IoError::Invalid { .. })));
        assert!(matches!(
            parse_document(r#"{"format":"vangogh/99","nodes":{}}"#, "x"),
            Err(IoError::UnsupportedFormat { .. })
        ));
        // Structurally broken: no pages.
        let broken = r#"{"format":"vangogh/0","nodes":{"0:0":{"id":"0:0","kind":"document","parent":null,"index":"V","name":"D"}}}"#;
        assert!(matches!(parse_document(broken, "x"), Err(IoError::Invalid { .. })));
    }
}
