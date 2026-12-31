//! The budgeted scenarios. Each times one user-level action through the public APIs the server
//! uses: commands run through `Registry::exec` (plan → `Doc::apply`, which includes the auto
//! layout pass), undo through `History`, files through `vangogh-io`, frames through `vangogh-render`.
//! Command arguments are built as JSON outside the timed region, like a client's request; parsing
//! them is timed, like the server's.

use crate::fixtures::{self, FLAT_COLUMNS, FLAT_PITCH};
use crate::{Outcome, Run, Scenario, Unit, alloc};
use serde_json::{Value, json};
use std::sync::OnceLock;
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Applied, Doc, History, IdGen};
use vangogh_geometry::Rect;

/// Every scenario, in report order. `budgets.toml` has one entry per name.
pub const ALL: &[Scenario] = &[
    Scenario { name: "relayout", unit: Unit::Ms, run: relayout },
    Scenario { name: "variables", unit: Unit::Ms, run: variables },
    Scenario { name: "components", unit: Unit::Ms, run: components },
    Scenario { name: "nested-components", unit: Unit::Ms, run: nested_components },
    Scenario { name: "drag", unit: Unit::Ms, run: drag },
    Scenario { name: "typing", unit: Unit::Ms, run: typing },
    Scenario { name: "undo-redo-1k", unit: Unit::Ms, run: undo_redo_1k },
    Scenario { name: "bulk-delete", unit: Unit::Ms, run: bulk_delete },
    Scenario { name: "bulk-delete-undo", unit: Unit::Ms, run: bulk_delete_undo },
    Scenario { name: "load", unit: Unit::Ms, run: load },
    Scenario { name: "save", unit: Unit::Ms, run: save },
    Scenario { name: "render-frame", unit: Unit::Ms, run: render_frame },
    Scenario { name: "memory", unit: Unit::MiB, run: memory },
];

/// Scenario edits come from this session (fixtures use [`fixtures::FIXTURE_SESSION`]).
const SESSION: u32 = 2;

fn registry() -> &'static Registry {
    static R: OnceLock<Registry> = OnceLock::new();
    R.get_or_init(Registry::standard)
}

fn user() -> Actor {
    Actor::User { id: "bench".into() }
}

fn exec(doc: &mut Doc, ids: &mut IdGen, command: &str, args: Value) -> Applied {
    registry().exec(doc, ids, user(), command, args).unwrap_or_else(|e| panic!("{command}: {e}")).0
}

fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// One width change of a leaf deep in 10k nested auto-layout nodes: `node.resize` plus the
/// relayout of its row, section and root.
fn relayout(run: &Run) -> Outcome {
    let mut f = fixtures::nested_auto_layout(run.size(10), run.size(10), run.size(100));
    let leaf = f.targets[0];
    let w = f.doc.get(leaf).unwrap().size.w;
    let mut ids = IdGen::for_session(SESSION, &f.doc);
    let (mut k, mut ops) = (0, 0);
    let samples = run.time(
        20,
        200,
        || {
            k += 1;
            json!({ "ids": [leaf], "w": w + (k % 2) as f64 })
        },
        |args| {
            let applied = exec(&mut f.doc, &mut ids, "node.resize", args.take());
            ops = applied.tx.ops.len();
            applied
        },
    );
    Outcome { samples, note: format!("{} nodes; {ops} ops per edit", thousands(f.node_count())) }
}

/// One edit of a semantic colour in a themed file of 10k bound layers: `variable.setValue` in
/// the Light mode, plus re-resolving its users (the layers bound to it in Light and Dark screens)
/// and storing the values that changed.
fn variables(run: &Run) -> Outcome {
    let mut f = fixtures::themed(run.size(10_000));
    let (var, light) = (f.targets[0], f.targets[fixtures::VAR_SEMANTIC]);
    let users = f.doc.users_of(&vangogh_doc::Ref::Variable(var)).count();
    let mut ids = IdGen::for_session(SESSION, &f.doc);
    let (mut k, mut ops) = (0, 0);
    let samples = run.time(
        20,
        200,
        || {
            k += 1;
            json!({ "id": var, "mode": light, "value": if k % 2 == 0 { "#1473E6" } else { "#E5484D" } })
        },
        |args| {
            let applied = exec(&mut f.doc, &mut ids, "variable.setValue", args.take());
            ops = applied.tx.ops.len();
            applied
        },
    );
    let bindings = f.doc.document().nodes.values().filter_map(|n| n.bound_variables.as_ref()).map(|b| b.len()).sum();
    Outcome {
        samples,
        note: format!("{} bindings; {users} users of the variable; {ops} ops per edit", thousands(bindings)),
    }
}

/// One edit of a main component used by 5k instances: `node.setFill` of the main's background,
/// plus the instance pass bringing every instance's copy up to date (labels overridden).
fn components(run: &Run) -> Outcome {
    let mut f = fixtures::components(run.size(5_000));
    let bg = f.targets[0];
    let instances = f.doc.users_of(&vangogh_doc::Ref::Component(f.doc.get(bg).unwrap().parent.unwrap())).count();
    let mut ids = IdGen::for_session(SESSION, &f.doc);
    let (mut k, mut ops) = (0, 0);
    let samples = run.time(
        20,
        200,
        || {
            k += 1;
            json!({ "ids": [bg], "color": if k % 2 == 0 { "#1473E6" } else { "#E5484D" } })
        },
        |args| {
            let applied = exec(&mut f.doc, &mut ids, "node.setFill", args.take());
            ops = applied.tx.ops.len();
            applied
        },
    );
    Outcome {
        samples,
        note: format!("{} instances, {} nodes; {ops} ops per edit", thousands(instances), thousands(f.node_count())),
    }
}

/// One edit of a main component placed in another that has 5k instances: `node.setFill` of the
/// inner main's background, every outer instance's copy of it updated in the same transaction.
fn nested_components(run: &Run) -> Outcome {
    let mut f = fixtures::nested_components(run.size(5_000));
    let bg = f.targets[0];
    let mut ids = IdGen::for_session(SESSION, &f.doc);
    let (mut k, mut ops) = (0, 0);
    let samples = run.time(
        20,
        200,
        || {
            k += 1;
            json!({ "ids": [bg], "color": if k % 2 == 0 { "#1473E6" } else { "#E5484D" } })
        },
        |args| {
            let applied = exec(&mut f.doc, &mut ids, "node.setFill", args.take());
            ops = applied.tx.ops.len();
            applied
        },
    );
    Outcome { samples, note: format!("{} nodes; {ops} ops per edit", thousands(f.node_count())) }
}

/// One drag step of a layer in a frame of 10k layers: `node.translate` (snapping is TS-side).
fn drag(run: &Run) -> Outcome {
    let mut f = fixtures::big_frame(run.size(10_000));
    let target = f.targets[f.targets.len() / 2];
    let mut ids = IdGen::for_session(SESSION, &f.doc);
    let mut k = 0;
    let samples = run.time(
        20,
        200,
        || {
            k += 1;
            let d = if k % 2 == 0 { 1 } else { -1 };
            json!({ "ids": [target], "dx": d, "dy": d })
        },
        |args| exec(&mut f.doc, &mut ids, "node.translate", args.take()),
    );
    Outcome { samples, note: format!("{} layers in the frame", thousands(f.targets.len())) }
}

/// One keystroke in a 5k-character auto-height text layer: `text.setContent` (append or delete
/// one character), including the Skia re-measurement of the box.
fn typing(run: &Run) -> Outcome {
    let mut f = fixtures::long_text(run.size(5000));
    let id = f.targets[0];
    let base = f.doc.get(id).unwrap().text.as_ref().unwrap().characters.clone();
    let mut ids = IdGen::for_session(SESSION, &f.doc);
    let mut k = 0;
    let samples = run.time(
        10,
        100,
        || {
            k += 1;
            let characters = if k % 2 == 1 { format!("{base}x") } else { base.clone() };
            json!({ "id": id, "characters": characters })
        },
        |args| exec(&mut f.doc, &mut ids, "text.setContent", args.take()),
    );
    Outcome { samples, note: format!("{} characters", thousands(base.len())) }
}

/// Undo, then redo, of moving 1k layers at once (one 1k-op transaction) in a 10k-layer frame.
/// Each sample is one step.
fn undo_redo_1k(run: &Run) -> Outcome {
    let mut f = fixtures::big_frame(run.size(10_000));
    let moved = &f.targets[..run.size(1000)];
    let mut ids = IdGen::for_session(SESSION, &f.doc);
    let mut history = History::new(100);
    let applied = exec(&mut f.doc, &mut ids, "node.translate", json!({ "ids": moved, "dx": 10, "dy": 10 }));
    history.record(&applied);
    let mut k = 0;
    let samples = run.time(
        10,
        100,
        || (),
        |_| {
            k += 1;
            let step = if k % 2 == 1 { history.undo(&mut f.doc, user()) } else { history.redo(&mut f.doc, user()) };
            step.expect("a step to take").expect("the step applies")
        },
    );
    Outcome { samples, note: format!("{} ops per step", thousands(applied.tx.ops.len())) }
}

/// The 100k-sibling page of the renderer budget, and `node.delete` of every layer on it.
fn flat_page_and_delete_args(run: &Run) -> (fixtures::Fixture, Value) {
    let f = fixtures::flat_rects(run.size(100_000));
    let args = json!({ "ids": f.targets });
    (f, args)
}

/// Select all and delete on a page of 100k layers: one `node.delete`.
fn bulk_delete(run: &Run) -> Outcome {
    let (f, args) = flat_page_and_delete_args(run);
    let samples = run.time(
        1,
        5,
        || (f.doc.clone(), IdGen::for_session(SESSION, &f.doc), args.clone()),
        |(doc, ids, args)| exec(doc, ids, "node.delete", args.take()),
    );
    Outcome { samples, note: format!("{} layers", thousands(f.targets.len())) }
}

/// Undo of that delete: 100k layers re-created in one transaction.
fn bulk_delete_undo(run: &Run) -> Outcome {
    let (f, args) = flat_page_and_delete_args(run);
    let mut deleted = f.doc.clone();
    let mut history = History::new(100);
    history.record(&exec(&mut deleted, &mut IdGen::for_session(SESSION, &f.doc), "node.delete", args));
    let samples = run.time(
        1,
        5,
        || (deleted.clone(), history.clone()),
        |(doc, history)| history.undo(doc, user()).expect("a step to undo").expect("the undo applies"),
    );
    Outcome { samples, note: format!("{} layers", thousands(f.targets.len())) }
}

/// Nodes of the ~10 MB file of the load and save budgets (pretty JSON, as `vangogh_io::save`
/// writes it).
const FILE_NODES: usize = 10_800;

/// The ~10 MB design saved in a temporary directory.
struct SavedFile {
    fixture: fixtures::Fixture,
    path: std::path::PathBuf,
    _dir: tempfile::TempDir,
}

impl SavedFile {
    fn new(run: &Run) -> SavedFile {
        let fixture = fixtures::design(run.size(FILE_NODES));
        let dir = tempfile::tempdir().expect("a temporary directory");
        let path = dir.path().join("bench.vangogh");
        vangogh_io::save(&path, fixture.doc.document()).expect("the fixture saves");
        SavedFile { fixture, path, _dir: dir }
    }

    fn note(&self) -> String {
        let bytes = std::fs::metadata(&self.path).map_or(0, |m| m.len());
        format!("{:.1} MB, {} nodes", bytes as f64 / 1e6, thousands(self.fixture.node_count()))
    }
}

/// Open a ~10 MB `.vangogh` file: read, parse, migrate, validate, index (`vangogh_io::load`).
fn load(run: &Run) -> Outcome {
    let file = SavedFile::new(run);
    let samples = run.time(2, 20, || (), |_| vangogh_io::load(&file.path).expect("the file loads"));
    Outcome { samples, note: file.note() }
}

/// Save a ~10 MB document: serialize, write, fsync, rename (`vangogh_io::save`).
fn save(run: &Run) -> Outcome {
    let file = SavedFile::new(run);
    let doc = file.fixture.doc.document();
    let samples = run.time(2, 20, || (), |_| vangogh_io::save(&file.path, doc).expect("the file saves"));
    Outcome { samples, note: file.note() }
}

/// Viewport of the frame budget, CSS px at zoom 1.
const VIEWPORT: (i32, i32) = (1440, 900);

/// One canvas frame of a 100k-layer page at 100%: page culling plus drawing the visible layers
/// into a 1440×900 CPU raster surface (`draw_page_culled`, as the WASM canvas does each frame).
fn render_frame(run: &Run) -> Outcome {
    use vangogh_render::skia_safe::Color;
    let f = fixtures::flat_rects(run.size(100_000));
    let bounds = vangogh_render::PageBounds::new(&f.doc, f.page);
    let rows = f.targets.len().div_ceil(FLAT_COLUMNS);
    let (w, h) = (VIEWPORT.0 as f64, VIEWPORT.1 as f64);
    let center = (FLAT_COLUMNS as f64 * FLAT_PITCH / 2.0, rows as f64 * FLAT_PITCH / 2.0);
    let visible = Rect::new(center.0 - w / 2.0, center.1 - h / 2.0, w, h);
    let mut surface = vangogh_render::raster_surface(VIEWPORT).expect("a raster surface");
    let samples = run.time(
        10,
        100,
        || (),
        |_| {
            let canvas = surface.canvas();
            canvas.clear(Color::from_rgb(30, 30, 30));
            canvas.save();
            canvas.translate((-visible.x as f32, -visible.y as f32));
            vangogh_render::draw_page_culled(canvas, &f.doc, &bounds, visible, &[]);
            canvas.restore();
        },
    );
    let drawn = f.targets.iter().filter(|id| f.doc.world_bounds(**id).is_some_and(|b| b.intersects(&visible))).count();
    Outcome { samples, note: format!("{} layers, {drawn} in view", thousands(f.targets.len())) }
}

/// Heap retained by a loaded 100k-node document (`vangogh_io::parse_document` of the realistic
/// design), counted by the bench binary's allocator.
fn memory(run: &Run) -> Outcome {
    assert!(alloc::installed(), "the memory scenario needs the counting allocator (alloc::Counting)");
    let json = serde_json::to_string(fixtures::design(run.size(100_000)).doc.document()).expect("serializes");
    let before = alloc::snapshot();
    let doc = vangogh_io::parse_document(&json, "bench").expect("the document loads");
    let after = alloc::snapshot();
    let mib = after.live_bytes.saturating_sub(before.live_bytes) as f64 / (1024.0 * 1024.0);
    let note = format!(
        "{} nodes; {} allocations to load",
        thousands(doc.len()),
        thousands(after.allocs.saturating_sub(before.allocs))
    );
    drop(doc);
    // Deterministic: one sample is the measurement.
    Outcome { samples: vec![mib], note }
}
