//! Size and speed of the version history on a ~10 MB design file over 200 versions.
//!
//! `cargo run --release -p vangogh-versions --example measure [-- <dir> <nodes> <versions>]`
//! (default dir: a temp dir; 20 000 nodes ≈ 10 MB; 200 versions). Each version edits a few
//! layers, like an idle checkpoint or an AI run does; every 20th adds 50 layers.

use std::time::Instant;

use serde_json::{Value, json};
use vangogh_versions::{Change, CommitMeta, CommitOutcome, ListQuery, Person, VersionKind, Versions};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let tmp = tempfile::tempdir().unwrap();
    let dir = args.get(1).map(std::path::PathBuf::from).unwrap_or_else(|| tmp.path().to_path_buf());
    let n: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(20_000);
    let versions: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(200);

    let mut rng = 0x2545_f491_4f6c_dd1du64;
    let mut next = move || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    let mut doc = json!({"format": "vangogh/0", "derived": 3, "nodes": {}});
    let mut count = 0;
    let mut add = |doc: &mut Value, next: &mut dyn FnMut() -> u64| {
        count += 1;
        let id = format!("1:{count}");
        let r = (next() % 1000) as f64 / 1000.0;
        doc["nodes"][&id] = json!({
            "id": id, "kind": "rectangle", "name": format!("Layer {count}"), "parent": "0:1",
            "index": format!("a{count:06}"), "visible": true, "locked": false, "opacity": 1.0,
            "transform": [1.0, 0.0, 0.0, 1.0, (next() % 4000) as f64 + 0.5, (next() % 9000) as f64 + 0.25],
            "size": [(next() % 400) as f64 + 10.0, (next() % 200) as f64 + 10.0],
            "fills": [{"type": "solid", "color": {"r": r, "g": 0.42, "b": 0.9, "a": 1.0}, "visible": true}],
            "strokes": [], "effects": [], "cornerRadius": [8.0, 8.0, 8.0, 8.0],
            "constraints": {"horizontal": "left", "vertical": "top"}, "blendMode": "normal",
            "layoutChild": {"grow": 0, "alignSelf": "auto", "absolute": false}
        });
    };
    for _ in 0..n {
        add(&mut doc, &mut next);
    }
    let first = serde_json::to_vec_pretty(&doc).unwrap();
    println!("design file: {} nodes, {:.1} MB (pretty JSON as vangogh-io writes it)", n, first.len() as f64 / 1e6);

    if std::env::var_os("PROF").is_some() {
        prof(&first);
        prof(&first);
    }
    let v = Versions::open(&dir.join(".vangogh")).unwrap();
    let me = Person::new("Bench", "bench@vangogh.local");
    let mut times = Vec::new();
    for i in 0..versions {
        if i > 0 {
            for _ in 0..3 {
                let k = format!("1:{}", next() % n as u64 + 1);
                doc["nodes"][&k]["transform"][4] = json!((next() % 4000) as f64);
                doc["nodes"][&k]["name"] = json!(format!("Edited {i}"));
            }
            if i % 20 == 0 {
                for _ in 0..50 {
                    add(&mut doc, &mut next);
                }
            }
        }
        let bytes = serde_json::to_vec_pretty(&doc).unwrap();
        let meta = CommitMeta::new(VersionKind::Manual, format!("v{i}"), me.clone());
        let t = Instant::now();
        let o = v.commit(&[Change::design("Design.vangogh", bytes)], &meta, |_| None).unwrap();
        times.push(t.elapsed().as_secs_f64() * 1000.0);
        assert!(matches!(o, CommitOutcome::Created { .. }));
    }
    let size = disk_size(v.git_dir());
    let alloc = allocated(v.git_dir());
    times[1..].sort_by(|a, b| a.partial_cmp(b).unwrap());
    let rest = &times[1..];
    let pct = |p: f64| rest[((rest.len() - 1) as f64 * p) as usize];
    println!("first commit: {:.0} ms", times[0]);
    println!("later commits: p50 {:.0} ms, p95 {:.0} ms, max {:.0} ms", pct(0.5), pct(0.95), pct(1.0));
    println!(
        "repository after {versions} versions: {:.1} MB on disk ({:.1} KB per version after the first)",
        size as f64 / 1e6,
        size as f64 / 1e3 / versions as f64
    );
    println!(
        "  allocated on a 4 KB-block filesystem: {:.1} MB (loose objects round up to a block)",
        alloc as f64 / 1e6
    );

    let page = v.list(&ListQuery { limit: 50, ..Default::default() }).unwrap();
    let t = Instant::now();
    let _ = v.list(&ListQuery { limit: 50, ..Default::default() }).unwrap();
    println!("list 50 versions: {:.0} ms", t.elapsed().as_secs_f64() * 1000.0);
    let head = page.versions[0].id.clone();
    let t = Instant::now();
    let bytes = v.read(&head, "Design.vangogh").unwrap().unwrap();
    println!(
        "read latest ({:.1} MB canonical): {:.0} ms",
        bytes.len() as f64 / 1e6,
        t.elapsed().as_secs_f64() * 1000.0
    );
    let mid = page.versions[25].id.clone();
    let t = Instant::now();
    let r = v.purge(&mid).unwrap();
    println!(
        "purge a version 25 back: {:.0} ms ({} later versions rewritten, {} objects deleted, {} kept)",
        t.elapsed().as_secs_f64() * 1000.0,
        r.rewritten.len(),
        r.gc.objects_deleted,
        r.gc.objects_kept
    );
    println!("repository after purge: {:.1} MB", disk_size(v.git_dir()) as f64 / 1e6);
}

/// Bytes the filesystem allocated (what `du` reports).
/// Bytes of the files under `p` (the repository's size budget).
fn disk_size(p: &std::path::Path) -> u64 {
    let mut n = 0;
    for e in std::fs::read_dir(p).unwrap().flatten() {
        let m = e.metadata().unwrap();
        n += if m.is_dir() { disk_size(&e.path()) } else { m.len() };
    }
    n
}

fn allocated(p: &std::path::Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    let mut n = 0;
    for e in std::fs::read_dir(p).unwrap().flatten() {
        let m = e.metadata().unwrap();
        n += if m.is_dir() { allocated(&e.path()) } else { m.blocks() * 512 };
    }
    n
}
fn prof(bytes: &[u8]) {
    let t = Instant::now();
    let v: Value = serde_json::from_slice(bytes).unwrap();
    let p = t.elapsed();
    let t = Instant::now();
    let c = vangogh_versions::canonical_value(&v);
    eprintln!("parse {:?} write {:?} ({} bytes)", p, t.elapsed(), c.len());
}
