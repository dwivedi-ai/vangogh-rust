use std::cell::Cell;
use std::io::Read as _;

use proptest::prelude::*;
use serde_json::{Value, json};

use super::*;

fn me() -> Person {
    Person::new("Ankit", "ankit@example.com")
}

fn manual(summary: &str) -> CommitMeta {
    CommitMeta::new(VersionKind::Manual, summary, me())
}

fn no_images(_: &str) -> Option<Vec<u8>> {
    None
}

fn doc(names: &[&str]) -> Vec<u8> {
    let mut nodes = serde_json::Map::new();
    nodes.insert("0:0".into(), json!({"id": "0:0", "kind": "document", "name": "Document"}));
    for (i, n) in names.iter().enumerate() {
        let id = format!("0:{}", i + 1);
        nodes.insert(id.clone(), json!({"id": id, "kind": "rect", "name": n, "x": i as f64 * 1.5, "parent": "0:0"}));
    }
    serde_json::to_vec_pretty(&json!({"format": "vangogh/0", "nodes": nodes})).unwrap()
}

fn created(o: CommitOutcome) -> VersionInfo {
    match o {
        CommitOutcome::Created { version, .. } => *version,
        CommitOutcome::Unchanged => panic!("expected a new version"),
    }
}

fn setup() -> (tempfile::TempDir, Versions) {
    let dir = tempfile::tempdir().unwrap();
    let v = Versions::open(&dir.path().join(".vangogh")).unwrap();
    (dir, v)
}

fn parse(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap()
}

/// Files of the repository whose bytes, raw or zlib-inflated, contain `needle`.
fn repo_contains(git_dir: &Path, needle: &[u8]) -> Vec<PathBuf> {
    fn walk(p: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(p).unwrap().flatten() {
            if e.file_type().unwrap().is_dir() {
                walk(&e.path(), out);
            } else {
                out.push(e.path());
            }
        }
    }
    let mut files = Vec::new();
    walk(git_dir, &mut files);
    let has = |hay: &[u8]| hay.windows(needle.len()).any(|w| w == needle);
    files
        .into_iter()
        .filter(|f| {
            let raw = std::fs::read(f).unwrap();
            let mut inflated = Vec::new();
            let _ = flate2::read::ZlibDecoder::new(&raw[..]).read_to_end(&mut inflated);
            has(&raw) || has(&inflated)
        })
        .collect()
}

/// The `git` binary, isolated from the user's config (tests only; vanGogh never needs it).
fn git_cli(git_dir: &Path, args: &[&str]) -> Option<std::process::Output> {
    let home = git_dir.parent().unwrap();
    std::process::Command::new("git")
        .arg("--git-dir")
        .arg(git_dir)
        .args(args)
        .env("HOME", home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .ok()
}

#[test]
fn commit_and_read_round_trip() {
    let (_d, v) = setup();
    assert_eq!(v.head().unwrap(), None);
    let a = doc(&["Hero", "Button"]);
    let info = created(v.commit(&[Change::design("Home.vangogh", a.clone())], &manual("First"), no_images).unwrap());
    assert_eq!(info.parent, None);
    assert_eq!(info.summary, "First");
    assert_eq!(info.author, me());
    assert_eq!(info.kind, VersionKind::Manual);
    assert_eq!(info.changes, vec![FileChange { path: "Home.vangogh".into(), change: ChangeKind::Added }]);
    let back = v.read(&info.id, "Home.vangogh").unwrap().unwrap();
    assert_eq!(back, canonical_json(&a).unwrap());
    assert_eq!(parse(&back), parse(&a));
    assert_eq!(v.read(&info.id, "Other.vangogh").unwrap(), None);
    assert_eq!(v.files(&info.id).unwrap(), vec!["Home.vangogh".to_string()]);
    assert_eq!(v.head().unwrap(), Some(info.id.clone()));
    assert!(matches!(v.read(&VersionId("0".repeat(40)), "Home.vangogh"), Err(Error::UnknownVersion(_))));
    assert!(matches!(v.read(&VersionId("nope".into()), "Home.vangogh"), Err(Error::UnknownVersion(_))));
}

#[test]
fn unchanged_content_is_not_committed() {
    let (_d, v) = setup();
    let a = doc(&["Hero"]);
    created(v.commit(&[Change::design("Home.vangogh", a.clone())], &manual("1"), no_images).unwrap());
    // The same JSON with other whitespace and key order: still unchanged.
    let compact = serde_json::to_vec(&parse(&a)).unwrap();
    let o = v.commit(&[Change::design("Home.vangogh", compact)], &manual("2"), no_images).unwrap();
    assert_eq!(o, CommitOutcome::Unchanged);
    assert_eq!(v.commit(&[], &manual("3"), no_images).unwrap(), CommitOutcome::Unchanged);
    assert_eq!(v.list(&ListQuery::default()).unwrap().versions.len(), 1);
}

#[test]
fn meta_kinds_round_trip() {
    let (_d, v) = setup();
    let meta = CommitMeta {
        kind: VersionKind::RunAccepted { run_id: "r_1".into(), session_id: "s_1".into(), accepted_by: me() },
        summary: "Bolder hero".into(),
        author: Person::vangogh_ai("r_1"),
        co_authors: vec![me()],
        time: Some(1_760_000_000),
    };
    let info = created(v.commit(&[Change::design("a.vangogh", doc(&["x"]))], &meta, no_images).unwrap());
    assert_eq!(info.kind, meta.kind);
    assert_eq!(info.time, 1_760_000_000);
    assert_eq!(info.author, Person::vangogh_ai("r_1"));
    assert_eq!(info.co_authors, vec![me()]);
    assert_eq!(v.get(&info.id).unwrap(), info);
    let cp = CommitMeta::new(VersionKind::Checkpoint { reason: CheckpointReason::Idle }, "Checkpoint", me());
    let info = created(v.commit(&[Change::design("a.vangogh", doc(&["y"]))], &cp, no_images).unwrap());
    assert_eq!(info.kind, VersionKind::Checkpoint { reason: CheckpointReason::Idle });
}

#[test]
fn files_diff_and_paths() {
    let (_d, v) = setup();
    let one = created(
        v.commit(
            &[Change::design("Home.vangogh", doc(&["a"])), Change::design("pages/100%/Nested.vangogh", doc(&["b"]))],
            &manual("1"),
            no_images,
        )
        .unwrap(),
    );
    assert_eq!(v.files(&one.id).unwrap(), vec!["Home.vangogh".to_string(), "pages/100%/Nested.vangogh".to_string()]);
    let changes = [
        Change::remove("Home.vangogh"),
        Change::raw("notes.txt", b"hi\n".to_vec()),
        Change::design("pages/100%/Nested.vangogh", doc(&["c"])),
    ];
    let two = created(v.commit(&changes, &manual("2"), no_images).unwrap());
    let d = v.diff(Some(&one.id), &two.id).unwrap();
    assert_eq!(
        d,
        vec![
            FileChange { path: "Home.vangogh".into(), change: ChangeKind::Removed },
            FileChange { path: "notes.txt".into(), change: ChangeKind::Added },
            FileChange { path: "pages/100%/Nested.vangogh".into(), change: ChangeKind::Modified },
        ]
    );
    assert_eq!(two.changes, d);
    assert_eq!(v.diff(None, &one.id).unwrap().len(), 2);
    assert_eq!(v.read(&two.id, "notes.txt").unwrap().unwrap(), b"hi\n");
    for bad in ["", "/abs", "a//b", "../x", "a/./b", "a\\b", "trailing/"] {
        let r = v.commit(&[Change::raw(bad, b"x".to_vec())], &manual("x"), no_images);
        assert!(matches!(r, Err(Error::InvalidPath(_))), "{bad}");
    }
    let r = v.commit(&[Change::design("x.vangogh", b"{oops".to_vec())], &manual("x"), no_images);
    assert!(matches!(r, Err(Error::InvalidJson(_))));
    assert_eq!(v.head().unwrap(), Some(two.id));
}

#[test]
fn list_filters_by_file_and_pages() {
    let (_d, v) = setup();
    let mut ids = Vec::new();
    for i in 0..7 {
        let file = if i % 2 == 0 { "a.vangogh" } else { "b.vangogh" };
        let name = format!("n{i}");
        let o = v.commit(&[Change::design(file, doc(&[&name]))], &manual(&format!("v{i}")), no_images).unwrap();
        ids.push(created(o).id);
    }
    let summaries = |p: Page| p.versions.into_iter().map(|x| x.summary).collect::<Vec<_>>();
    assert_eq!(summaries(v.list(&ListQuery::default()).unwrap()), ["v6", "v5", "v4", "v3", "v2", "v1", "v0"]);

    let mut seen = Vec::new();
    let mut q = ListQuery { file: Some("a.vangogh".into()), limit: 2, after: None };
    loop {
        let page = v.list(&q).unwrap();
        assert!(page.versions.len() <= 2);
        let next = page.next.clone();
        seen.extend(summaries(page));
        match next {
            Some(n) => q.after = Some(n),
            None => break,
        }
    }
    assert_eq!(seen, ["v6", "v4", "v2", "v0"]);
    let b = v.list(&ListQuery { file: Some("b.vangogh".into()), ..Default::default() }).unwrap();
    assert_eq!(summaries(b), ["v5", "v3", "v1"]);
    let page = v.list(&ListQuery { limit: 3, ..Default::default() }).unwrap();
    assert_eq!(page.next, Some(ids[4].clone()));
    let last = v.list(&ListQuery { limit: 10, after: Some(ids[1].clone()), ..Default::default() }).unwrap();
    assert_eq!(last.versions.len(), 1);
    assert_eq!(last.next, None);
}

#[test]
fn images_are_stored_with_their_file_and_loaded_once() {
    let (_d, v) = setup();
    let png = b"\x89PNG fake image bytes".to_vec();
    let hash = sha256_hex(&png);
    let bogus = "ab".repeat(32); // a 64-hex string that is no image
    let json =
        serde_json::to_vec(&json!({"format":"vangogh/0","nodes":{"0:1":{"fills":[{"image":hash}],"note":bogus}}}))
            .unwrap();
    let loads = Cell::new(0);
    let loader = |h: &str| {
        loads.set(loads.get() + 1);
        (h == hash).then(|| png.clone())
    };
    let o = v.commit(&[Change::design("a.vangogh", json)], &manual("1"), loader).unwrap();
    let CommitOutcome::Created { version, missing_images } = o else { panic!("not created") };
    assert_eq!(missing_images, vec![bogus.clone()]);
    assert_eq!(v.images(&version.id, "a.vangogh").unwrap(), vec![hash.clone()]);
    assert_eq!(v.read_image(&version.id, "a.vangogh", &hash).unwrap(), Some(png.clone()));
    assert_eq!(v.read_image(&version.id, "a.vangogh", &bogus).unwrap(), None);
    assert_eq!(loads.get(), 2);

    // The same image in another file: taken from the history, not loaded again.
    loads.set(0);
    let json_b = serde_json::to_vec(&json!({"nodes":{"9:1":{"fills":[{"image":hash}]}}})).unwrap();
    let two = created(v.commit(&[Change::design("b.vangogh", json_b)], &manual("2"), loader).unwrap());
    assert_eq!(loads.get(), 0);
    assert_eq!(v.read_image(&two.id, "b.vangogh", &hash).unwrap(), Some(png.clone()));

    // Bytes that don't match their hash are refused.
    let wrong = |_: &str| Some(b"other".to_vec());
    let h2 = sha256_hex(b"real");
    let json_c = serde_json::to_vec(&json!({"nodes":{"1:1":{"image":h2}}})).unwrap();
    let o = v.commit(&[Change::design("c.vangogh", json_c)], &manual("3"), wrong).unwrap();
    let CommitOutcome::Created { missing_images, .. } = o else { panic!("not created") };
    assert_eq!(missing_images, vec![h2]);
}

#[test]
fn named_versions() {
    let (_d, v) = setup();
    let one = created(v.commit(&[Change::design("a.vangogh", doc(&["1"]))], &manual("1"), no_images).unwrap());
    let two = created(v.commit(&[Change::design("a.vangogh", doc(&["2"]))], &manual("2"), no_images).unwrap());
    let t = v.create_tag(&one.id, "Before client review", "first pass", &me()).unwrap();
    assert_eq!(t.name, "Before client review");
    assert_eq!(t.version, one.id);
    let t2 = v.create_tag(&two.id, "  Final  ", "", &me()).unwrap();
    assert_eq!(t2.name, "Final");
    assert_ne!(t.id, t2.id);
    let all = v.tags().unwrap();
    assert_eq!(all.len(), 2);
    assert!(all.contains(&t) && all.contains(&t2));
    assert_eq!(v.get(&one.id).unwrap().tags, vec![t.clone()]);
    let listed = v.list(&ListQuery::default()).unwrap();
    assert_eq!(listed.versions[1].tags, vec![t.clone()]);

    let r = v.rename_tag(&t.id, "Client review v1", None, &me()).unwrap();
    assert_eq!(
        (r.id.as_str(), r.name.as_str(), r.description.as_str()),
        (t.id.as_str(), "Client review v1", "first pass")
    );
    assert_eq!(v.get(&one.id).unwrap().tags, vec![r.clone()]);
    let r = v.rename_tag(&t.id, "Client review v1", Some("new notes"), &me()).unwrap();
    assert_eq!(r.description, "new notes");

    assert!(matches!(v.create_tag(&one.id, "", "", &me()), Err(Error::InvalidName(_))));
    assert!(matches!(v.create_tag(&one.id, "a\nb", "", &me()), Err(Error::InvalidName(_))));
    assert!(matches!(v.create_tag(&VersionId("1".repeat(40)), "x", "", &me()), Err(Error::UnknownVersion(_))));
    assert!(matches!(v.rename_tag("v-nope", "x", None, &me()), Err(Error::UnknownTag(_))));
    assert!(matches!(v.delete_tag("../../HEAD"), Err(Error::UnknownTag(_))));

    v.delete_tag(&t.id).unwrap();
    assert_eq!(v.tags().unwrap(), vec![t2]);
    assert!(v.get(&one.id).unwrap().tags.is_empty());
    assert!(matches!(v.delete_tag(&t.id), Err(Error::UnknownTag(_))));
}

#[test]
fn purge_removes_every_trace_of_a_middle_version() {
    let (_d, v) = setup();
    let secret = "TOP-SECRET-LAYER-4f1c2e";
    let png = format!("pixels of {secret}").into_bytes();
    let img = sha256_hex(&png);
    let shared_png = b"logo pixels".to_vec();
    let logo = sha256_hex(&shared_png);
    let loader = |h: &str| {
        if h == img {
            Some(png.clone())
        } else if h == logo {
            Some(shared_png.clone())
        } else {
            None
        }
    };
    let one =
        created(v.commit(&[Change::design("a.vangogh", doc(&["Hero", "Logo"]))], &manual("one"), loader).unwrap());
    let with_secret =
        serde_json::to_vec(&json!({"nodes":{"0:1":{"name": secret, "image": img}, "0:2":{"image": logo}}})).unwrap();
    let meta = CommitMeta::new(VersionKind::Manual, format!("summary mentions {secret}"), me());
    let two = created(v.commit(&[Change::design("a.vangogh", with_secret)], &meta, loader).unwrap());
    let tag_on_two = v.create_tag(&two.id, &format!("name {secret}"), "", &me()).unwrap();
    let after = serde_json::to_vec(&json!({"nodes":{"0:1":{"name": "Clean"}, "0:2":{"image": logo}}})).unwrap();
    let three = created(v.commit(&[Change::design("a.vangogh", after.clone())], &manual("three"), loader).unwrap());
    let four = created(v.commit(&[Change::design("b.vangogh", doc(&["B"]))], &manual("four"), loader).unwrap());
    let tag_on_four = v.create_tag(&four.id, "Final", "", &me()).unwrap();
    assert!(!repo_contains(v.git_dir(), secret.as_bytes()).is_empty());

    let report = v.purge(&two.id).unwrap();
    assert_eq!(report.removed, two.id);
    assert_eq!(report.tags_removed, vec![tag_on_two.id.clone()]);
    assert_eq!(report.rewritten.len(), 2);
    assert_eq!(report.rewritten[0].0, three.id);
    assert_eq!(report.rewritten[1].0, four.id);
    assert!(report.gc.objects_deleted > 0);

    let hits = repo_contains(v.git_dir(), secret.as_bytes());
    assert!(hits.is_empty(), "secret still in {hits:?}");
    assert!(repo_contains(v.git_dir(), &png).is_empty());
    assert!(matches!(v.get(&two.id), Err(Error::UnknownVersion(_))));

    // The rest of the history is intact.
    let page = v.list(&ListQuery::default()).unwrap();
    let summaries: Vec<&str> = page.versions.iter().map(|x| x.summary.as_str()).collect();
    assert_eq!(summaries, ["four", "three", "one"]);
    let new_three = &report.rewritten[0].1;
    let new_four = &report.rewritten[1].1;
    assert_eq!(page.versions[1].parent, Some(one.id.clone()));
    assert_eq!(v.read(new_three, "a.vangogh").unwrap().unwrap(), canonical_json(&after).unwrap());
    assert_eq!(v.read_image(new_four, "a.vangogh", &logo).unwrap(), Some(shared_png));
    assert_eq!(v.read(&one.id, "a.vangogh").unwrap().unwrap(), canonical_json(&doc(&["Hero", "Logo"])).unwrap());
    let tags = v.tags().unwrap();
    assert_eq!(tags.len(), 1);
    assert_eq!(
        (tags[0].id.as_str(), tags[0].name.as_str(), &tags[0].version),
        (tag_on_four.id.as_str(), "Final", new_four)
    );

    if let Some(out) = git_cli(v.git_dir(), &["fsck", "--full", "--strict", "--no-dangling"]) {
        assert!(out.status.success(), "git fsck: {}", String::from_utf8_lossy(&out.stderr));
    }
}

#[test]
fn purge_head_root_and_only_version() {
    let (_d, v) = setup();
    let a = created(v.commit(&[Change::design("a.vangogh", doc(&["1"]))], &manual("1"), no_images).unwrap());
    let b = created(v.commit(&[Change::design("a.vangogh", doc(&["2"]))], &manual("2"), no_images).unwrap());
    let c = created(v.commit(&[Change::design("a.vangogh", doc(&["3"]))], &manual("3"), no_images).unwrap());
    // The latest: the history ends at the previous version, nothing rewritten.
    let r = v.purge(&c.id).unwrap();
    assert!(r.rewritten.is_empty());
    assert_eq!(v.head().unwrap(), Some(b.id.clone()));
    // The first: the next version becomes the first.
    let r = v.purge(&a.id).unwrap();
    let new_b = r.rewritten[0].1.clone();
    assert_eq!(v.get(&new_b).unwrap().parent, None);
    assert_eq!(
        v.get(&new_b).unwrap().changes,
        vec![FileChange { path: "a.vangogh".into(), change: ChangeKind::Added }]
    );
    // The only one: the history is empty again, and still usable.
    v.purge(&new_b).unwrap();
    assert_eq!(v.head().unwrap(), None);
    assert!(v.list(&ListQuery::default()).unwrap().versions.is_empty());
    let d = created(v.commit(&[Change::design("a.vangogh", doc(&["4"]))], &manual("4"), no_images).unwrap());
    assert_eq!(v.head().unwrap(), Some(d.id));
    assert!(matches!(v.purge(&a.id), Err(Error::UnknownVersion(_))));
}

#[test]
fn purge_and_gc_unpack_packs_made_by_git() {
    let (_d, v) = setup();
    if git_cli(v.git_dir(), &["--version"]).is_none() {
        return; // no git binary: a packed repository can't be produced without it
    }
    let secret = "PACKED-SECRET-91ab";
    let one = created(v.commit(&[Change::design("a.vangogh", doc(&["x"]))], &manual("1"), no_images).unwrap());
    let two = created(v.commit(&[Change::design("a.vangogh", doc(&[secret]))], &manual("2"), no_images).unwrap());
    created(v.commit(&[Change::design("a.vangogh", doc(&["y"]))], &manual("3"), no_images).unwrap());
    v.create_tag(&one.id, "First", "", &me()).unwrap();
    let out = git_cli(v.git_dir(), &["gc", "--aggressive", "--prune=now"]).unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(std::fs::read_dir(v.git_dir().join("objects/pack")).unwrap().count() > 0);
    assert!(v.git_dir().join("packed-refs").exists());
    // Still readable while packed.
    assert_eq!(v.read(&one.id, "a.vangogh").unwrap().unwrap(), canonical_json(&doc(&["x"])).unwrap());

    let r = v.purge(&two.id).unwrap();
    assert!(r.gc.packs_deleted >= 1);
    assert!(repo_contains(v.git_dir(), secret.as_bytes()).is_empty());
    assert!(!v.git_dir().join("packed-refs").exists());
    assert_eq!(v.tags().unwrap()[0].version, one.id);
    assert_eq!(v.list(&ListQuery::default()).unwrap().versions.len(), 2);
    let out = git_cli(v.git_dir(), &["fsck", "--full", "--strict"]).unwrap();
    assert!(out.status.success(), "git fsck: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn readable_by_plain_git() {
    let (_d, v) = setup();
    let meta = CommitMeta {
        kind: VersionKind::RunApplied { run_id: "r9".into(), session_id: "s9".into() },
        summary: "Applied".into(),
        author: Person::vangogh_ai("r9"),
        co_authors: vec![me()],
        time: None,
    };
    created(v.commit(&[Change::design("a.vangogh", doc(&["x"]))], &meta, no_images).unwrap());
    let fmt = "--format=%an|%s|%(trailers:key=Co-authored-by,valueonly)";
    let Some(out) = git_cli(v.git_dir(), &["log", fmt, "main"]) else { return };
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let log = String::from_utf8_lossy(&out.stdout);
    assert!(log.starts_with("vanGogh AI · run r9|Applied|Ankit <ankit@example.com>"), "{log}");
    let out = git_cli(v.git_dir(), &["fsck", "--full", "--strict"]).unwrap();
    assert!(out.status.success(), "git fsck: {}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn crash_leftovers_do_not_block_or_corrupt() {
    let dir = tempfile::tempdir().unwrap();
    let meta = dir.path().join(".vangogh");
    // An init interrupted before its rename.
    std::fs::create_dir_all(meta.join("versions.git.init-99999/objects")).unwrap();
    let v = Versions::open(&meta).unwrap();
    assert!(!meta.join("versions.git.init-99999").exists());
    let one = created(v.commit(&[Change::design("a.vangogh", doc(&["1"]))], &manual("1"), no_images).unwrap());

    // A commit that died after writing objects but before moving the ref, leaving git's ref lock
    // file and a half-written temp object behind.
    let orphan_secret = "ORPHANED-CONTENT-77";
    gix::open(v.git_dir()).unwrap().write_blob(orphan_secret.as_bytes()).unwrap();
    std::fs::write(v.git_dir().join("refs/heads/main.lock"), b"garbage").unwrap();
    std::fs::write(v.git_dir().join("objects/.tmpAbCdEf"), b"half").unwrap();
    assert_eq!(v.head().unwrap(), Some(one.id.clone())); // the history is unaffected

    let two = created(v.commit(&[Change::design("a.vangogh", doc(&["2"]))], &manual("2"), no_images).unwrap());
    assert_eq!(two.parent, Some(one.id.clone()));
    assert!(!v.git_dir().join("refs/heads/main.lock").exists());
    assert!(!v.git_dir().join("objects/.tmpAbCdEf").exists());

    // gc removes the orphan; nothing reachable is lost.
    assert!(!repo_contains(v.git_dir(), orphan_secret.as_bytes()).is_empty());
    let r = v.gc().unwrap();
    assert!(r.objects_deleted >= 1);
    assert!(repo_contains(v.git_dir(), orphan_secret.as_bytes()).is_empty());
    assert_eq!(v.read(&one.id, "a.vangogh").unwrap().unwrap(), canonical_json(&doc(&["1"])).unwrap());
    assert_eq!(v.list(&ListQuery::default()).unwrap().versions.len(), 2);

    // A reopened handle sees the same history.
    drop(v);
    let v = Versions::open(&meta).unwrap();
    assert_eq!(v.head().unwrap(), Some(two.id));
}

#[test]
fn concurrent_writers_serialize_and_lose_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let meta = dir.path().join(".vangogh");
    Versions::open(&meta).unwrap();
    let threads: Vec<_> = (0..4)
        .map(|t| {
            let meta = meta.clone();
            std::thread::spawn(move || {
                // Separate handles, as separate processes would have.
                let v = Versions::open(&meta).unwrap();
                for i in 0..8 {
                    let name = format!("{t}-{i}");
                    let o =
                        v.commit(&[Change::design(format!("t{t}.vangogh"), doc(&[&name]))], &manual(&name), no_images);
                    created(o.unwrap());
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    let v = Versions::open(&meta).unwrap();
    let all = v.list(&ListQuery { limit: 100, ..Default::default() }).unwrap();
    assert_eq!(all.versions.len(), 32);
    let head = &all.versions[0].id;
    for t in 0..4 {
        let last = v.read(head, &format!("t{t}.vangogh")).unwrap().unwrap();
        assert_eq!(last, canonical_json(&doc(&[&format!("{t}-7")])).unwrap());
    }
}

#[test]
fn a_shared_handle_works_across_threads() {
    let (_d, v) = setup();
    let v = std::sync::Arc::new(v);
    let hs: Vec<_> = (0..3)
        .map(|t| {
            let v = v.clone();
            std::thread::spawn(move || {
                for i in 0..5 {
                    let name = format!("{t}/{i}");
                    v.commit(&[Change::design(format!("f{t}.vangogh"), doc(&[&name]))], &manual(&name), no_images)
                        .unwrap();
                    v.list(&ListQuery::default()).unwrap();
                }
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
    assert_eq!(v.list(&ListQuery { limit: 100, ..Default::default() }).unwrap().versions.len(), 15);
}

fn arb_doc() -> impl Strategy<Value = Value> {
    let node = ("[a-zA-Z \\n\"]{0,12}", -1e6f64..1e6, any::<bool>());
    prop::collection::btree_map("[0-9]:[0-9]{1,3}", node, 0..40).prop_map(|nodes| {
        let nodes: serde_json::Map<String, Value> = nodes
            .into_iter()
            .map(|(id, (name, x, vis))| (id.clone(), json!({"id": id, "name": name, "x": x, "visible": vis})))
            .collect();
        json!({"format": "vangogh/0", "nodes": nodes})
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]
    #[test]
    fn every_version_reads_back_what_was_committed(docs in prop::collection::vec((arb_doc(), 0usize..3), 1..8)) {
        let (_d, v) = setup();
        let mut expected: Vec<(VersionId, BTreeMap<String, Vec<u8>>)> = Vec::new();
        let mut current: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for (i, (d, f)) in docs.iter().enumerate() {
            let file = format!("f{f}.vangogh");
            let bytes = serde_json::to_vec_pretty(d).unwrap();
            let canon = canonical_json(&bytes).unwrap();
            let same = current.get(&file) == Some(&canon);
            current.insert(file.clone(), canon);
            match v.commit(&[Change::design(file, bytes)], &manual(&format!("{i}")), no_images).unwrap() {
                CommitOutcome::Created { version, .. } => {
                    prop_assert!(!same);
                    expected.push((version.id, current.clone()));
                }
                CommitOutcome::Unchanged => prop_assert!(same),
            }
        }
        for (id, files) in &expected {
            prop_assert_eq!(v.files(id).unwrap(), files.keys().cloned().collect::<Vec<_>>());
            for (f, bytes) in files {
                let back = v.read(id, f).unwrap().unwrap();
                prop_assert_eq!(&back, bytes);
            }
        }
        let n = v.list(&ListQuery { limit: 100, ..Default::default() }).unwrap().versions.len();
        prop_assert_eq!(n, expected.len());
    }
}

#[test]
fn backup_reads_unique_image_chunks_without_initializing_or_repairing_history() {
    let temp = tempfile::tempdir().unwrap();
    let meta = temp.path().join(".vangogh");
    let reads = Cell::new(0);
    let inspect = |key: &str, value: &[u8]| -> Result<HashSet<String>> {
        assert_eq!(key, "0:2");
        reads.set(reads.get() + 1);
        Ok(HashSet::from([parse(value)["fill"]["hash"].as_str().unwrap().into()]))
    };
    assert!(unavailable_images(&meta, 100, inspect).unwrap().is_empty());
    assert!(!meta.exists());
    let history = Versions::open(&meta).unwrap();
    let local = b"local";
    let embedded = sha256_hex(local);
    let lost = sha256_hex(b"lost");
    let document = |hash: &str| {
        let obj = json!({"nodes":{"0:1":{"text": sha256_hex(b"not an image")}, "0:2":{"fill":{"hash":hash}}}});
        serde_json::to_vec(&obj).unwrap()
    };
    let first = created(
        history.commit(&[Change::design("x.vangogh", document(&lost))], &manual("offline"), no_images).unwrap(),
    );
    history.create_tag(&first.id, "Offline", "", &me()).unwrap();
    let design = document(&embedded);
    history
        .commit(
            &[Change::design("x.vangogh", design.clone()), Change::design("y.vangogh", design)],
            &manual("two files"),
            |h| (h == embedded).then(|| local.to_vec()),
        )
        .unwrap();
    history.commit(&[Change::remove("y.vangogh")], &manual("retire"), no_images).unwrap();
    assert_eq!(unavailable_images(&meta, 100, inspect).unwrap(), HashSet::from([lost]));
    assert_eq!(reads.get(), 2, "one decode per distinct image-bearing chunk");
    assert!(unavailable_images(&meta, 1, inspect).is_err());
    drop(history);
    let lock = meta.join(LOCK_FILE);
    std::fs::rename(&lock, temp.path().join("saved")).unwrap();
    assert!(unavailable_images(&meta, 100, inspect).is_err());
    assert!(!lock.exists(), "never create a missing lock in the backup");
}
