//! P1.X2 (Phase 1 exit): every registered command, run with generated valid arguments on
//! random documents, undoes exactly and redoes exactly — also inside a run of other commands.
//! A command without an argument generator here fails `every_command_is_generated`, so a new
//! command can't skip the check.

use proptest::prelude::*;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::sync::OnceLock;
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, History, IdGen, layout::FreeStack};
use vangogh_schema::{Document, NodeId, NodeKind, VariableType};

fn registry() -> &'static Registry {
    static R: OnceLock<Registry> = OnceLock::new();
    R.get_or_init(Registry::standard)
}

/// xorshift64*: deterministic choices from the proptest seed.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
    /// A value in `lo..hi`, often whole, sometimes with a fraction (as designers' files have).
    fn num(&mut self, lo: f64, hi: f64) -> f64 {
        let v = lo + (hi - lo) * (self.next() % 10_000) as f64 / 10_000.0;
        if self.chance(70) { v.round() } else { (v * 4.0).round() / 4.0 }
    }
    fn pick<T: Clone>(&mut self, items: &[T]) -> Option<T> {
        (!items.is_empty()).then(|| items[self.below(items.len())].clone())
    }
    fn some<T: Clone>(&mut self, items: &[T], max: usize) -> Vec<T> {
        let mut pool = items.to_vec();
        let n = 1 + self.below(max.min(pool.len()).max(1));
        let mut out = vec![];
        while out.len() < n && !pool.is_empty() {
            out.push(pool.remove(self.below(pool.len())));
        }
        out
    }
    fn hex(&mut self) -> String {
        format!("#{:06X}", self.next() & 0xFF_FFFF)
    }
}

struct World {
    doc: Doc,
    ids: IdGen,
}

impl World {
    fn run(&mut self, name: &str, args: Value) -> Vec<NodeId> {
        let actor = Actor::User { id: "test".into() };
        let (_, select) = registry()
            .exec(&mut self.doc, &mut self.ids, actor, name, args.clone())
            .unwrap_or_else(|e| panic!("building the document: {name} {args}: {e}"));
        select.unwrap_or_default()
    }

    fn one(&mut self, name: &str, args: Value) -> String {
        self.run(name, args)[0].to_string()
    }
}

/// `random_doc` plus a free column of three rectangles whose gaps a spacing correction can set.
/// Added afterwards so the pinned seeds of `random_doc` still select the same layers.
fn doc_with_free_column(seed: u64) -> Doc {
    let doc = random_doc(seed);
    let ids = IdGen::for_session(1, &doc);
    let mut w = World { doc, ids };
    let page = w.doc.pages()[0].to_string();
    let column = w.one("frame.create", json!({"parent": page, "x": 1100, "y": 0, "w": 120, "h": 300}));
    for i in 0..3u64 {
        let y = i as f64 * 60.0 + ((seed ^ i) % 9) as f64;
        w.run("shape.createRectangle", json!({"parent": column, "x": 10, "y": y, "w": 100, "h": 40}));
    }
    w.doc
}

/// A document with a bit of everything: two pages, a phone screen with a card (shapes, rich
/// text, a constrained child), an auto-layout row with text, a group, a line, a polygon, a star,
/// a vector, a boolean, a mask, an image and a rotated layer. Sizes and places vary with `seed`.
fn random_doc(seed: u64) -> Doc {
    let mut r = Rng::new(seed);
    let doc = Doc::new_with_page("Page 1");
    let ids = IdGen::for_session(1, &doc);
    let mut w = World { doc, ids };
    let page = w.doc.pages()[0].to_string();
    w.run("page.create", json!({"name": "Page 2"}));
    let screen = w.one("frame.create", json!({"parent": page, "device": "phone", "x": r.num(0.0, 50.0), "y": 0}));
    let card = w.one(
        "frame.create",
        json!({"parent": screen, "x": 16, "y": r.num(40.0, 120.0), "w": r.num(200.0, 340.0), "h": r.num(120.0, 300.0), "fill": r.hex()}),
    );
    for i in 0..2 + r.below(3) {
        let kind = if r.chance(50) { "shape.createRectangle" } else { "shape.createEllipse" };
        w.run(
            kind,
            json!({"parent": card, "x": r.num(0.0, 150.0), "y": r.num(0.0, 80.0), "w": r.num(4.0, 80.0), "h": r.num(4.0, 80.0), "fill": r.hex(), "name": format!("Shape {i}")}),
        );
    }
    let label = w.one(
        "text.create",
        json!({"parent": card, "x": 12, "y": 12, "characters": "Hello wonderful world", "fontSize": r.num(12.0, 24.0)}),
    );
    // The first word has a color of its own, #D9D9D9: what "node.replaceColor" looks for.
    let v = 217.0 / 255.0;
    let gray = json!([{"type": "solid", "color": {"r": v, "g": v, "b": v, "a": 1}}]);
    w.run("text.setRangeStyle", json!({"id": label, "start": 0, "end": 5, "fontWeight": 700, "fills": gray}));
    w.run("node.setConstraints", json!({"ids": [label], "horizontal": "stretch"}));
    let row = w.one(
        "frame.create",
        json!({"parent": page, "x": 500, "y": r.num(0.0, 100.0), "w": 300, "h": 80, "fill": "", "screen": true}),
    );
    for i in 0..3 {
        w.run(
            "shape.createRectangle",
            json!({"parent": row, "x": i as f64 * 70.0, "y": 10, "w": r.num(20.0, 60.0), "h": 40}),
        );
    }
    w.run("text.create", json!({"parent": row, "x": 220, "y": 10, "characters": "Row label"}));
    w.run("autoLayout.add", json!({"ids": [row], "gap": r.num(0.0, 16.0)}));
    let a = w.one("shape.createRectangle", json!({"parent": page, "x": 900, "y": 0, "w": 40, "h": 40}));
    let b = w.one("shape.createEllipse", json!({"parent": page, "x": 960, "y": 20, "w": 40, "h": 40}));
    w.run("node.group", json!({"ids": [a, b]}));
    w.run("shape.createLine", json!({"parent": page, "x1": 0, "y1": 900, "x2": r.num(50.0, 300.0), "y2": 950}));
    w.run(
        "shape.createPolygon",
        json!({"parent": page, "x": 0, "y": 1000, "w": 60, "h": 60, "pointCount": 3 + r.below(5)}),
    );
    w.run("shape.createStar", json!({"parent": page, "x": 100, "y": 1000, "w": 60, "h": 60}));
    w.run(
        "shape.createVector",
        json!({"parent": page, "x": 200, "y": 1000, "path": "M0 0 L40 0 L20 30 Z", "fill": r.hex()}),
    );
    let e1 = w.one("shape.createEllipse", json!({"parent": page, "x": 300, "y": 1000, "w": 50, "h": 50}));
    let e2 = w.one("shape.createEllipse", json!({"parent": page, "x": 330, "y": 1000, "w": 50, "h": 50}));
    w.run("boolean.create", json!({"ids": [e1, e2], "op": "union"}));
    let holder = w.one("frame.create", json!({"parent": page, "x": 0, "y": 1200, "w": 120, "h": 120}));
    let mask = w.one("shape.createEllipse", json!({"parent": holder, "x": 0, "y": 0, "w": 100, "h": 100}));
    w.run("shape.createRectangle", json!({"parent": holder, "x": 20, "y": 20, "w": 90, "h": 90, "fill": r.hex()}));
    w.run("node.useAsMask", json!({"ids": [mask]}));
    w.run(
        "image.place",
        json!({"parent": page, "hash": "ab".repeat(32), "width": 64, "height": 48, "x": 200, "y": 1200}),
    );
    let tilted = w.one("shape.createRectangle", json!({"parent": page, "x": 400, "y": 1200, "w": 80, "h": 30}));
    w.run("node.rotate", json!({"ids": [tilted], "degrees": 5.0 + r.num(0.0, 80.0)}));
    // Variables (5.2): Primitives ← Theme {Light, Dark}, bound to the card, its shapes, the label
    // and the row; the screen set to Dark.
    let prim = w.one("variable.createCollection", json!({"name": "Primitives"}));
    let blue =
        w.one("variable.create", json!({"collection": prim, "name": "blue/500", "type": "color", "value": r.hex()}));
    let theme = w.one("variable.createCollection", json!({"name": "Theme", "modes": ["Light", "Dark"]}));
    let modes: Vec<String> = w
        .doc
        .get(theme.parse().unwrap())
        .unwrap()
        .variable_collection
        .as_ref()
        .unwrap()
        .modes
        .iter()
        .map(|m| m.mode_id.to_string())
        .collect();
    let bg = w.one(
        "variable.create",
        json!({"collection": theme, "name": "color/bg", "type": "color",
        "values": {&modes[0]: {"type": "variableAlias", "id": blue}, &modes[1]: r.hex()}}),
    );
    let radius = w.one(
        "variable.create",
        json!({"collection": theme, "name": "radius", "type": "float",
        "values": {&modes[0]: r.num(0.0, 8.0), &modes[1]: r.num(8.0, 16.0)}}),
    );
    let gap = w.one("variable.create", json!({"collection": theme, "name": "space/gap", "type": "float", "value": r.num(0.0, 24.0), "scopes": ["gap"]}));
    let size = w.one(
        "variable.create",
        json!({"collection": prim, "name": "type/body", "type": "float", "value": r.num(12.0, 20.0)}),
    );
    w.one(
        "variable.create",
        json!({"collection": theme, "name": "label", "type": "string", "value": "Hello variable world"}),
    );
    w.run("variable.bind", json!({"ids": [card], "path": "fills.0.color", "variable": bg}));
    for shape in w.doc.children(card.parse().unwrap()).to_vec() {
        if w.doc.get(shape).unwrap().kind == NodeKind::Rectangle {
            w.run("variable.bind", json!({"ids": [shape.to_string()], "path": "cornerRadius", "variable": radius}));
        }
    }
    w.run("variable.bind", json!({"ids": [label], "path": "text.fontSize", "variable": size}));
    w.run("variable.bind", json!({"ids": [row], "path": "autoLayout.gap", "variable": gap}));
    w.run("node.setMode", json!({"ids": [screen], "collection": theme, "mode": modes[1]}));
    // Styles (5.3): a fill style from the card (taking its variable), a text style from the label.
    w.run("style.create", json!({"type": "fill", "name": "Surface/Card", "from": card}));
    w.run("style.create", json!({"type": "fill", "name": "Surface/Raised", "paints": [{"type": "solid", "color": {"r": 0.9, "g": 0.9, "b": 0.9, "a": 1}}]}));
    w.run("style.create", json!({"type": "text", "name": "Body", "from": label}));
    w.run("style.create", json!({"type": "effect", "name": "Elevation/1", "effects": [
        {"type": "dropShadow", "color": {"r": 0, "g": 0, "b": 0, "a": 0.2}, "x": 0, "y": 2, "blur": r.num(2.0, 12.0)}]}));
    // Components (5.4): a Badge nested in the card, the card made a main (bound, styled), its
    // instances on the page and in the auto-layout row with an override, and an instance whose
    // main was deleted.
    let badge_shape =
        w.one("shape.createRectangle", json!({"parent": page, "x": 700, "y": 1400, "w": 30, "h": 16, "fill": r.hex()}));
    let badge = w.one("component.create", json!({"ids": [badge_shape], "name": "Badge"}));
    w.run("instance.create", json!({"component": badge, "parent": card, "x": 4, "y": 4}));
    let card_main = w.one("component.create", json!({"ids": [card]}));
    let inst = w.one("instance.create", json!({"component": card_main, "parent": page, "x": 0, "y": 1500}));
    w.run("instance.create", json!({"component": card_main, "parent": row, "position": 1}));
    let copy = w.doc.subtree(inst.parse().unwrap()).into_iter().find(|d| w.doc.get(*d).unwrap().kind == NodeKind::Text);
    w.run("text.setContent", json!({"id": copy.unwrap().to_string(), "characters": "Overridden"}));
    let ghost_shape =
        w.one("shape.createEllipse", json!({"parent": page, "x": 800, "y": 1400, "w": 20, "h": 20, "fill": r.hex()}));
    let ghost = w.one("component.create", json!({"ids": [ghost_shape], "name": "Ghost"}));
    w.run("instance.create", json!({"component": ghost, "parent": page, "x": 900, "y": 1400}));
    w.run("node.delete", json!({"ids": [ghost]}));
    // Variants and properties (5.6): a Chip set (Size=Sm / Lg) with a text property wired to its
    // label, an instance of it; the card's label wired to a text property.
    let mut chips = vec![];
    for (i, size) in ["Sm", "Lg"].iter().enumerate() {
        let f = w.one("frame.create", json!({"parent": page, "x": 1000 + i * 120, "y": 1600, "w": 100, "h": 30, "fill": r.hex(), "name": format!("Size={size}")}));
        w.run("text.create", json!({"parent": f, "x": 8, "y": 6, "characters": "Chip", "name": "Label"}));
        chips.push(w.one("component.create", json!({"ids": [f]})));
    }
    let chip_set = w.one("componentSet.combineAsVariants", json!({"ids": chips, "name": "Chip"}));
    w.run("component.addProperty", json!({"id": chip_set, "name": "Text", "type": "text", "defaultValue": "Chip"}));
    w.run("component.addProperty", json!({"id": chip_set, "name": "Dot", "type": "boolean", "defaultValue": true}));
    for c in &chips {
        let label =
            w.doc.children(c.parse().unwrap()).iter().copied().find(|x| w.doc.get(*x).unwrap().text.is_some()).unwrap();
        w.run("component.bindProperty", json!({"layer": label.to_string(), "field": "characters", "key": "Text"}));
    }
    w.run("instance.create", json!({"component": chip_set, "parent": page, "x": 1000, "y": 1700}));
    // A Chip nested in the card main, which has instances: switching its variant or swapping it
    // is an edit of the main that reaches them.
    w.run("instance.create", json!({"component": chip_set, "parent": card_main, "x": 40, "y": 4}));
    w.run(
        "component.addProperty",
        json!({"id": card_main, "name": "Title", "type": "text", "defaultValue": "Hello wonderful world"}),
    );
    // Libraries (5.9): the Chip set and the card as if from a library "lib" (its own definitions
    // copied in under library ids), enabled, with an instance of the copied Chip.
    let items: Vec<NodeId> = [&chip_set, &card_main].iter().map(|i| i.parse().unwrap()).collect();
    let definitions = w.doc.definitions_of(&items);
    w.run("library.import", json!({"file": "lib", "version": "1", "definitions": definitions}));
    w.run("library.enable", json!({"file": "lib", "name": "Lib"}));
    let chip_copy = vangogh_doc::library_id("lib", chips[0].parse().unwrap());
    w.run("instance.create", json!({"component": chip_copy.to_string(), "parent": page, "x": 1200, "y": 1700}));
    w.doc
}

/// A literal value of a variable type, as JSON.
fn literal(t: VariableType, r: &mut Rng) -> Value {
    match t {
        VariableType::Color => json!(r.hex()),
        VariableType::Float => json!(r.num(0.0, 32.0)),
        VariableType::String => json!(format!("Text {}", r.below(100))),
        VariableType::Boolean => json!(r.chance(50)),
    }
}

fn variables(doc: &Doc) -> Vec<NodeId> {
    of(doc, &[NodeKind::Variable])
}

fn collections(doc: &Doc) -> Vec<NodeId> {
    of(doc, &[NodeKind::VariableCollection])
}

fn mode_ids(doc: &Doc, col: NodeId) -> Vec<NodeId> {
    doc.get(col).unwrap().variable_collection.as_ref().unwrap().modes.iter().map(|m| m.mode_id).collect()
}

fn var_data(doc: &Doc, id: NodeId) -> &vangogh_schema::VariableData {
    doc.get(id).unwrap().variable.as_deref().unwrap()
}

/// A name no variable in `col` has.
fn fresh_var_name(doc: &Doc, col: NodeId, r: &mut Rng) -> String {
    loop {
        let name = format!("group/v{}", r.below(10_000));
        if !doc.children(col).iter().any(|v| doc.get(*v).unwrap().name == name) {
            return name;
        }
    }
}

/// Valid `variable.bind` arguments: a layer, a property of it and a variable its type and scopes fit.
fn binding(doc: &Doc, r: &mut Rng) -> Option<Value> {
    let paths = [
        "fills.0.color",
        "strokes.0.color",
        "cornerRadius",
        "opacity",
        "visible",
        "strokeWeight",
        "autoLayout.gap",
        "autoLayout.padding.left",
        "text.fontSize",
        "text.characters",
        "effects.0.blur",
    ];
    let vars = variables(doc);
    let mut options = vec![];
    for id in scene(doc) {
        let n = doc.get(id).unwrap();
        let json = serde_json::to_value(n).unwrap();
        for path in paths {
            let Some(field) = vangogh_schema::bindable_field(n.kind, path) else { continue };
            if vangogh_doc::path::lookup(&json, path).is_none() {
                continue;
            }
            for v in &vars {
                let d = var_data(doc, *v);
                if d.resolved_type == field.resolved_type && field.offers(&d.scopes) {
                    options.push((id, path, *v));
                }
            }
        }
    }
    let (id, path, v) = r.pick(&options)?;
    Some(json!({"ids": [id.to_string()], "path": path, "variable": v.to_string()}))
}

fn all(doc: &Doc, keep: impl Fn(&vangogh_schema::Node) -> bool) -> Vec<NodeId> {
    doc.document().nodes.values().filter(|n| keep(n)).map(|n| n.id).collect()
}

/// Scene layers that take any styling (slices refuse paints and effects).
fn scene(doc: &Doc) -> Vec<NodeId> {
    all(doc, |n| n.kind.is_scene() && n.kind != NodeKind::Slice)
}

/// Scene layers that aren't copies inside an instance: those that can be placed, moved,
/// deleted or constrained (an instance's layers can't, Figma; `overrides.rs` refuses it).
fn own(doc: &Doc) -> Vec<NodeId> {
    all(doc, |n| n.kind.is_scene() && n.kind != NodeKind::Slice && n.instance_source.is_none())
}

/// Moving layers can introduce a cycle or violate the parent's child rules.
/// In particular, sections belong on pages and in other sections.
fn move_targets(doc: &Doc, ids: &[NodeId]) -> Vec<NodeId> {
    containers(doc)
        .into_iter()
        .filter(|p| {
            let parent = doc.get(*p).unwrap();
            parent.instance_source.is_none()
                && ids.iter().all(|id| {
                    id != p && !doc.is_ancestor(*id, *p) && parent.kind.accepts_child(doc.get(*id).unwrap().kind)
                })
        })
        .collect()
}

fn of(doc: &Doc, kinds: &[NodeKind]) -> Vec<NodeId> {
    all(doc, |n| kinds.contains(&n.kind))
}

fn containers(doc: &Doc) -> Vec<NodeId> {
    of(doc, &[NodeKind::Page, NodeKind::Frame, NodeKind::Group])
}

/// Up to `max` (at least `min`) scene layers that share a parent, none of them copied from a main
/// (an instance's layers keep the place their main gives them). `in_booleans`: a boolean's
/// operands may be picked (not for what wraps them in a frame or group: a boolean holds shapes).
fn siblings(
    doc: &Doc,
    r: &mut Rng,
    min: usize,
    max: usize,
    accepts: impl Fn(NodeKind) -> bool,
    in_booleans: bool,
) -> Option<Vec<NodeId>> {
    let booleans = if in_booleans { of(doc, &[NodeKind::BooleanOp]) } else { vec![] };
    let parents: Vec<Vec<NodeId>> = containers(doc)
        .into_iter()
        .chain(booleans)
        .map(|p| {
            doc.children(p)
                .iter()
                .copied()
                .filter(|c| doc.get(*c).is_some_and(|n| n.instance_source.is_none() && accepts(n.kind)))
                .collect::<Vec<_>>()
        })
        .filter(|kids| kids.len() >= min)
        .collect();
    let kids = r.pick(&parents)?;
    let mut picked = r.some(&kids, max);
    if picked.len() < min {
        picked = kids[..min].to_vec();
    }
    Some(picked)
}

fn s(ids: &[NodeId]) -> Vec<String> {
    ids.iter().map(NodeId::to_string).collect()
}

const SHAPES: &[NodeKind] =
    &[NodeKind::Rectangle, NodeKind::Ellipse, NodeKind::Polygon, NodeKind::Star, NodeKind::Vector, NodeKind::BooleanOp];

/// The same arbitrary frames and sibling selections for explicit reflow and inference.
fn layout_selection(doc: &Doc, r: &mut Rng) -> Option<Vec<NodeId>> {
    let plain = all(doc, |n| n.kind == NodeKind::Frame && n.auto_layout.is_none());
    match r.chance(50).then(|| r.pick(&plain)).flatten() {
        Some(f) => Some(vec![f]),
        None => siblings(doc, r, 2, 3, |k| SHAPES.contains(&k), false),
    }
}

/// Valid arguments for `name` on `doc`, or `None` when the document has nothing it applies to.
fn args_for(name: &str, doc: &Doc, r: &mut Rng) -> Option<Value> {
    let any = scene(doc);
    let mine = own(doc);
    let texts = of(doc, &[NodeKind::Text]);
    let frames = of(doc, &[NodeKind::Frame]);
    let al: Vec<NodeId> = all(doc, |n| n.auto_layout.is_some());
    let pages = doc.pages().to_vec();
    let screens: Vec<NodeId> = frames.iter().copied().filter(|f| doc.is_screen(*f)).collect();
    let color = |r: &mut Rng| json!({"r": (r.below(256) as f32) / 255.0, "g": (r.below(256) as f32) / 255.0, "b": 0.5});
    let paint = |r: &mut Rng| {
        if r.chance(70) {
            json!({"type": "solid", "color": color(r)})
        } else {
            json!({"type": "gradient", "kind": "linear", "handles": [{"x": 0, "y": 0}, {"x": 1, "y": 1}, {"x": 0, "y": 1}],
                   "stops": [{"position": 0, "color": color(r)}, {"position": 1, "color": color(r)}]})
        }
    };
    Some(match name {
        // Arbitrary shapes need not form a stack. Exercise intentional normalization
        // here, and the exact same inputs without overrides in the property below.
        "autoLayout.add" => json!({"ids": s(&layout_selection(doc, r)?), "gap": 8, "crossAlign": "start"}),
        "autoLayout.remove" => json!({"ids": s(&r.some(&al, 2))}),
        "autoLayout.set" => {
            let mode = r.pick(&["horizontal", "vertical", "grid"])?;
            let mut a = json!({"ids": s(&r.some(&al, 2)), "mode": mode, "gap": r.num(0.0, 24.0),
                               "padding": r.num(0.0, 20.0)});
            // A grid has no wrap or space-between; asking for them is refused.
            if mode == "grid" {
                a["mainAlign"] = json!(r.pick(&["start", "center", "end"])?);
            } else {
                a["wrap"] = json!(r.chance(30));
                a["mainAlign"] = json!(r.pick(&["start", "center", "end", "spaceBetween"])?);
            }
            a
        }
        "boolean.create" => json!({"ids": s(&siblings(doc, r, 2, 3, |k| SHAPES[..5].contains(&k), true)?),
                                   "op": r.pick(&["union", "subtract", "intersect", "exclude"])?}),
        "boolean.setOp" => json!({"ids": s(&of(doc, &[NodeKind::BooleanOp])), "op": r.pick(&["subtract", "exclude"])?}),
        "document.setDefaultFont" => json!({"family": r.pick(&[Some("Book"), Some("Mono"), None])?}),
        "document.setColorProfile" => json!({"profile": r.pick(&["srgb", "displayP3"])?}),
        "frame.create" => json!({"parent": r.pick(&containers(doc))?.to_string(), "x": r.num(0.0, 200.0),
                                 "y": r.num(0.0, 200.0), "w": r.num(10.0, 300.0), "h": r.num(10.0, 300.0)}),
        "image.place" => json!({"parent": r.pick(&containers(doc))?.to_string(), "hash": "cd".repeat(32),
                                "width": 100, "height": 50, "x": r.num(0.0, 100.0), "y": 5}),
        "line.setCaps" => json!({"ids": s(&of(doc, &[NodeKind::Line])), "endCap": r.pick(&["arrow", "none"])?}),
        "line.setPoints" => json!({"id": r.pick(&of(doc, &[NodeKind::Line]))?.to_string(), "x1": r.num(0.0, 50.0),
                                   "y1": r.num(0.0, 50.0), "x2": r.num(60.0, 200.0), "y2": r.num(0.0, 200.0)}),
        "markup.apply" => json!({"parent": r.pick(&containers(doc))?.to_string(), "markup":
            format!("<Frame name=\"Made\" w={} h=60 fill=\"{}\" layout=\"row\" gap=8><Rect w=20 h=20/><Text>Made by markup</Text></Frame>",
                    r.num(80.0, 200.0), r.hex())}),
        "node.align" => json!({"ids": s(&siblings(doc, r, 2, 4, |_| true, true)?),
                               "edge": r.pick(&["left", "horizontalCenter", "right", "top", "verticalCenter", "bottom"])?}),
        "node.applyStyle" => {
            json!({"ids": s(&r.some(&any, 3)), "opacity": 0.5, "fills": [paint(r)], "cornerRadius": r.num(0.0, 12.0)})
        }
        "node.delete" => json!({"ids": s(&r.some(&mine, 3))}),
        "node.distribute" => {
            json!({"ids": s(&siblings(doc, r, 3, 5, |_| true, true)?), "axis": r.pick(&["horizontal", "vertical"])?})
        }
        "node.duplicate" => json!({"ids": s(&r.some(&mine, 2)), "dx": r.num(-20.0, 20.0), "dy": r.num(0.0, 30.0)}),
        "node.flatten" => {
            let shapes: Vec<NodeId> = of(doc, SHAPES).into_iter().filter(|x| mine.contains(x)).collect();
            json!({"ids": s(&r.some(&shapes, 2))})
        }
        "node.setStackGaps" => {
            let stacks: Vec<FreeStack> =
                containers(doc).into_iter().filter_map(|p| FreeStack::current(doc, p)).collect();
            let stack = stacks.get(r.below(stacks.len().max(1)))?;
            let i = r.below(stack.items.len() - 1);
            let start = r.below(i + 1);
            let from = stack.gap(i);
            json!({"start": stack.items[start].0.to_string(), "order": stack.order(start), "gaps": [{
                "before": stack.items[i].0.to_string(), "after": stack.items[i + 1].0.to_string(),
                "from": from, "to": from + r.num(1.0, 12.0)}]})
        }
        "node.flip" => json!({"ids": s(&r.some(&mine, 2)), "axis": r.pick(&["horizontal", "vertical"])?}),
        "node.frame" => json!({"ids": s(&siblings(doc, r, 1, 3, |k| NodeKind::Frame.accepts_child(k), false)?)}),
        "node.group" => json!({"ids": s(&siblings(doc, r, 1, 3, |k| NodeKind::Group.accepts_child(k), false)?)}),
        "node.move" => {
            let id = r.pick(&mine)?;
            let parents = move_targets(doc, &[id]);
            json!({"ids": [id.to_string()], "parent": r.pick(&parents)?.to_string(), "position": r.chance(50).then_some(0)})
        }
        "node.organize" => {
            let ids = siblings(doc, r, 1, 4, |_| true, false)?;
            let from = doc.get(ids[0])?.parent?;
            let parent = r.pick(&move_targets(doc, &ids))?;
            let remaining = doc.children(parent).iter().filter(|id| !ids.contains(id)).count();
            let mut groups = vec![json!({"from":from,"ids":s(&ids),"parent":parent,"position":r.below(remaining + 1)})];
            // The destination may move in the same step, though not into what moves into it.
            if mine.contains(&parent) && r.chance(50) {
                let mut outer = move_targets(doc, &[parent]);
                outer.retain(|o| !ids.iter().any(|id| id == o || doc.is_ancestor(*id, *o)));
                if let Some(o) = r.pick(&outer) {
                    groups.push(json!({"from":doc.get(parent)?.parent,"ids":[parent],"parent":o}));
                }
            }
            json!({"groups": groups})
        }
        "node.outlineStroke" => {
            let stroked = all(doc, |n| matches!(n.kind, NodeKind::Line | NodeKind::Vector) && !n.strokes.is_empty());
            json!({"ids": s(&r.some(&stroked, 2))})
        }
        "library.setHidden" => {
            let own = all(doc, |n| {
                n.library.is_none()
                    && n.instance_source.is_none()
                    && (n.kind == NodeKind::Style
                        || n.kind == NodeKind::ComponentSet
                        || (n.kind == NodeKind::Component
                            && n.parent.and_then(|p| doc.get(p)).is_some_and(|p| p.kind != NodeKind::ComponentSet)))
            });
            json!({"ids": s(&r.some(&own, 2)), "hidden": r.chance(70)})
        }
        "library.swap" => {
            // To a library "lib2" publishing the file's own mains (and styles, variables) under
            // the same names as "lib"'s copies.
            let own: Vec<NodeId> =
                of(doc, &[NodeKind::ComponentSet, NodeKind::Component, NodeKind::Style, NodeKind::Variable])
                    .into_iter()
                    .filter(|d| doc.get(*d).is_some_and(|n| n.library.is_none() && n.instance_source.is_none()))
                    .collect();
            let defs = doc.definitions_of(&r.some(&own, 6));
            json!({"from": "lib", "name": "Lib 2", "stylesInInstances": r.chance(50),
                   "to": {"file": "lib2", "version": "1", "definitions": defs}})
        }
        "library.enable" => json!({"file": format!("lib{}", r.below(3)), "name": "Library"}),
        "library.disable" => json!({"file": r.pick(&["lib", "lib1"])?}),
        "library.import" => {
            let defs = of(doc, &[NodeKind::Variable, NodeKind::Style, NodeKind::Component, NodeKind::ComponentSet]);
            let picked: Vec<NodeId> =
                r.some(&defs, 2).into_iter().filter(|d| doc.get(*d).is_some_and(|n| n.library.is_none())).collect();
            json!({"file": format!("other{}", r.below(3)), "version": "1", "definitions": doc.definitions_of(&picked)})
        }
        "library.update" => {
            // The library's items again at version 2: its mains repainted, and sometimes a layer
            // added to one (instances of it nested in other items follow, as the library's own
            // instance pass made them).
            let mains: Vec<NodeId> = of(doc, &[NodeKind::ComponentSet, NodeKind::Component])
                .into_iter()
                .filter(|m| doc.get(vangogh_doc::library_id("lib", *m)).is_some())
                .collect();
            let mut v2 = doc.clone();
            let mut ids = IdGen::for_session(7, &v2);
            let mut edit = |name: &str, args: Value| {
                registry().exec(&mut v2, &mut ids, Actor::System, name, args).expect("editing the library");
            };
            let components: Vec<NodeId> =
                mains.iter().flat_map(|m| std::iter::once(*m).chain(doc.children(*m).iter().copied())).collect();
            let components: Vec<NodeId> =
                components.into_iter().filter(|c| doc.get(*c).is_some_and(|n| n.kind == NodeKind::Component)).collect();
            for c in &components {
                edit("node.setFill", json!({"ids": [c.to_string()], "color": r.hex()}));
            }
            if r.chance(60) {
                let c = r.pick(&components)?;
                edit("shape.createRectangle", json!({"parent": c.to_string(), "x": 2, "y": 2, "w": 6, "h": 6}));
            }
            let defs = v2.definitions_of(&mains);
            // This synthetic world holds both the source and its imported copies. An earlier
            // command can bind a source main to an imported style from the same library. That
            // cannot be published as a new version of itself: source and imported definitions
            // would map to the same destination IDs. Such a world has no valid update to generate.
            if defs.iter().any(|n| n.library.as_ref().is_some_and(|l| l.file_key == "lib")) {
                return None;
            }
            json!({"file": "lib", "version": format!("{}", 2 + r.below(3)), "definitions": defs})
        }
        "node.paste" => {
            let src = r.pick(&of(doc, &[NodeKind::Rectangle, NodeKind::Ellipse, NodeKind::Text]))?;
            let mut node = doc.get(src)?.clone();
            node.parent = Some(NodeId::new(99, 1));
            node.transform = doc.world_transform(src);
            json!({"nodes": [node], "parent": r.pick(&containers(doc))?.to_string(), "dx": 10, "dy": 10})
        }
        "node.rename" => json!({"id": r.pick(&any)?.to_string(), "name": format!("Renamed {}", r.below(99))}),
        "node.renameMany" => {
            let picked = r.some(&any, 3);
            json!({"renames": picked.iter().enumerate().map(|(i, id)| json!({"id": id.to_string(), "name": format!("Item {i}")})).collect::<Vec<_>>()})
        }
        "node.reorder" => {
            json!({"ids": s(&r.some(&mine, 2)), "direction": r.pick(&["forward", "backward", "front", "back"])?})
        }
        "node.replaceColor" => json!({"ids": s(&r.some(&frames, 3)), "from": "#D9D9D9", "to": r.hex()}),
        "node.resize" => {
            json!({"ids": s(&r.some(&any, 2)), "w": r.num(1.0, 300.0), "h": r.num(1.0, 300.0), "ignoreConstraints": r.chance(30)})
        }
        "node.rotate" => json!({"ids": s(&r.some(&mine, 2)), "degrees": r.num(-180.0, 180.0)}),
        "node.scale" => json!({"ids": s(&r.some(&any, 2)), "factor": r.pick(&[0.5, 1.5, 2.0])?}),
        "node.setBlendMode" => json!({"ids": s(&r.some(&any, 2)), "mode": r.pick(&["multiply", "screen", "normal"])?}),
        "node.setConstraints" => {
            let kids: Vec<NodeId> = mine.iter().copied().filter(|id| !doc.is_screen(*id)).collect();
            json!({"ids": s(&r.some(&kids, 2)), "horizontal": r.pick(&["min", "max", "stretch", "center", "scale"])?,
                   "vertical": r.pick(&["min", "max", "center"])?})
        }
        "node.setCornerSmoothing" => {
            json!({"ids": s(&r.some(&of(doc, &[NodeKind::Rectangle, NodeKind::Frame]), 2)), "smoothing": r.num(0.0, 1.0)})
        }
        "ellipse.setArc" => {
            json!({"ids": s(&r.some(&of(doc, &[NodeKind::Ellipse]), 2)), "startingAngle": r.num(-180.0, 180.0),
                                   "endingAngle": r.num(-360.0, 360.0), "innerRadius": r.pick(&[0.0, 0.25, 0.5, 0.75])?})
        }
        "node.setGuides" => {
            let owner = if r.chance(50) { r.pick(&pages)? } else { r.pick(&frames)? };
            json!({"id": owner.to_string(), "guides": [{"axis": r.pick(&["x", "y"])?, "offset": r.num(-50.0, 400.0)}]})
        }
        "node.setLayoutGrids" => json!({"ids": s(&r.some(&frames, 2)), "grids": [
            {"pattern": r.pick(&["columns", "rows", "grid"])?, "count": 1 + r.below(12), "size": r.num(4.0, 40.0),
             "gutter": r.num(0.0, 24.0), "margin": r.num(0.0, 40.0), "color": {"r": 1, "g": 0, "b": 0, "a": 0.1}}]}),
        "section.create" => {
            let parents: Vec<NodeId> = pages.iter().copied().chain(of(doc, &[NodeKind::Section])).collect();
            json!({"parent": r.pick(&parents)?.to_string(), "x": r.num(0.0, 400.0), "y": r.num(1000.0, 1400.0),
                   "w": r.num(100.0, 400.0), "h": r.num(100.0, 400.0)})
        }
        "slice.create" => json!({"parent": r.pick(&containers(doc))?.to_string(), "x": r.num(0.0, 100.0),
                                 "y": r.num(0.0, 100.0), "w": r.num(10.0, 100.0), "h": r.num(10.0, 100.0)}),
        "node.setCornerRadius" => {
            json!({"ids": s(&r.some(&of(doc, &[NodeKind::Rectangle, NodeKind::Frame]), 2)), "radius": r.num(0.0, 20.0)})
        }
        "node.setEffects" => json!({"ids": s(&r.some(&any, 2)), "effects": [
            {"type": "dropShadow", "color": color(r), "x": 0, "y": r.num(0.0, 8.0), "blur": r.num(0.0, 16.0)}]}),
        "node.setExports" => {
            json!({"ids": s(&r.some(&any, 2)), "exports": [{"scale": 2, "format": r.pick(&["png", "svg", "pdf"])?}]})
        }
        "node.setFill" => json!({"ids": s(&r.some(&any, 3)), "color": r.hex()}),
        "node.setGeometry" => {
            let id = r.pick(&mine)?;
            json!({"items": [{"id": id.to_string(), "transform": {"a": 1, "b": 0, "c": 0, "d": 1, "e": r.num(0.0, 100.0), "f": r.num(0.0, 100.0)},
                              "size": {"w": r.num(1.0, 200.0), "h": r.num(1.0, 200.0)}}]})
        }
        "node.setLayout" => {
            let kids: Vec<NodeId> = al.iter().flat_map(|f| doc.children(*f).to_vec()).collect();
            let ids = r.some(&kids, 2);
            // Only auto-layout frames and text hug their content.
            let hugs = ids.iter().all(|id| doc.get(*id).is_some_and(|n| n.auto_layout.is_some() || n.text.is_some()));
            let h = if hugs { r.pick(&["fixed", "hug", "fill"])? } else { r.pick(&["fixed", "fill"])? };
            json!({"ids": s(&ids), "sizingH": h, "sizingV": r.pick(&["fixed", "fill"])?, "absolute": r.chance(20)})
        }
        "node.setLocked" => json!({"ids": s(&r.some(&any, 2)), "value": r.chance(50)}),
        "node.setMask" => {
            json!({"ids": s(&r.some(&of(doc, SHAPES), 1)), "mask": r.pick(&["alpha", "vector", "luminance", "none"])?})
        }
        "node.setOpacity" => json!({"ids": s(&r.some(&any, 3)), "opacity": r.num(0.0, 1.0)}),
        "node.setPaints" => {
            json!({"ids": s(&r.some(&any, 2)), "list": r.pick(&["fills", "strokes"])?, "paints": [paint(r), paint(r)]})
        }
        "node.setPosition" => {
            json!({"id": r.pick(&mine)?.to_string(), "x": r.num(-50.0, 300.0), "y": r.num(-50.0, 300.0)})
        }
        "node.setProperties" => json!({"ids": s(&r.some(&mine, 2)), "properties":
            {"opacity": 0.25, "visible": r.chance(50), "size.w": r.num(1.0, 120.0), "constraints.horizontal": "center"}}),
        "node.setRotation" => json!({"ids": s(&r.some(&mine, 2)), "degrees": r.num(-90.0, 90.0)}),
        "node.setStroke" => json!({"ids": s(&r.some(&any, 2)), "color": r.hex(), "weight": r.num(1.0, 4.0)}),
        "node.setStrokeStyle" => json!({"ids": s(&r.some(&of(doc, &[NodeKind::Rectangle, NodeKind::Frame]), 2)),
                                        "dashes": [4, 2], "join": "round", "weights": if r.chance(50) { json!([1, 2, 3, 4]) } else { json!([]) }}),
        "node.setVisible" => json!({"ids": s(&r.some(&any, 2)), "value": r.chance(50)}),
        "node.tidy" => json!({"ids": s(&siblings(doc, r, 2, 5, |_| true, true)?)}),
        "node.translate" => {
            let ids = r.some(&mine, 2);
            let into = r.chance(30).then(|| r.pick(&move_targets(doc, &ids))).flatten();
            json!({"ids": s(&ids), "dx": r.num(-40.0, 40.0), "dy": r.num(-40.0, 40.0), "parent": into.map(|p| p.to_string())})
        }
        "node.ungroup" => json!({"ids": s(&r.some(&of(doc, &[NodeKind::Group, NodeKind::BooleanOp]), 2))}),
        "node.useAsMask" => json!({"ids": s(&siblings(doc, r, 1, 1, |k| SHAPES.contains(&k), true)?)}),
        "page.create" => json!({"name": format!("Page {}", 3 + r.below(9))}),
        // A document keeps at least one page (refused, `forbidden`).
        "page.delete" if pages.len() > 1 => json!({"id": r.pick(&pages)?.to_string()}),
        "page.delete" => return None,
        "page.duplicate" => json!({"id": r.pick(&pages)?.to_string()}),
        "page.rename" => json!({"id": r.pick(&pages)?.to_string(), "name": "Renamed page"}),
        "page.reorder" => json!({"id": r.pick(&pages)?.to_string(), "position": r.below(pages.len())}),
        "screen.addCaptured" => {
            // A screen's layers as a capture would bring them (its own ids, another page).
            let screen = r.pick(&screens)?;
            let mut nodes: Vec<vangogh_schema::Node> =
                doc.subtree(screen).into_iter().filter_map(|n| doc.get(n).cloned()).collect();
            nodes[0].parent = Some(NodeId::new(99, 1));
            let page = doc.get(screen)?.parent?;
            json!({"page": page.to_string(), "nodes": nodes, "x": r.num(0.0, 2000.0), "y": 0, "route": "/",
                   "variantOf": r.chance(50).then(|| screen.to_string())})
        }
        "screen.duplicateAsDevice" => {
            json!({"id": r.pick(&screens)?.to_string(), "device": r.pick(&["tablet", "desktop", "phone"])?})
        }
        "screen.setDevice" => json!({"id": r.pick(&screens)?.to_string(), "device": r.pick(&["tablet", "desktop"])?}),
        "shape.createEllipse" | "shape.createRectangle" | "shape.createPolygon" | "shape.createStar" => {
            json!({"parent": r.pick(&containers(doc))?.to_string(), "x": r.num(0.0, 200.0), "y": r.num(0.0, 200.0),
                   "w": r.num(1.0, 100.0), "h": r.num(1.0, 100.0)})
        }
        "shape.createLine" => {
            json!({"parent": r.pick(&containers(doc))?.to_string(), "x1": 0, "y1": 0, "x2": r.num(1.0, 100.0), "y2": r.num(0.0, 100.0)})
        }
        "shape.createVector" => json!({"parent": r.pick(&containers(doc))?.to_string(), "x": 10, "y": 10,
                                       "path": "M0 0 C 20 -20 40 20 60 0 L 60 40 Z", "fill": r.hex()}),
        "shape.setPolygon" => {
            json!({"ids": s(&of(doc, &[NodeKind::Polygon, NodeKind::Star])), "pointCount": 3 + r.below(8)})
        }
        "text.create" => json!({"parent": r.pick(&containers(doc))?.to_string(), "x": r.num(0.0, 100.0), "y": 0,
                                "characters": "New words here", "fontSize": r.num(10.0, 32.0)}),
        "text.findReplace" => {
            json!({"find": "o", "replace": r.pick(&["0", "oo", ""])?, "nth": r.chance(50).then_some(0)})
        }
        "text.replaceFonts" => json!({"fonts": [{"from": "Geist", "to": r.pick(&["Inter", "Geist Mono"])?}]}),
        "text.setContent" => {
            json!({"id": r.pick(&texts)?.to_string(), "characters": r.pick(&["Short", "A much longer line of text that wraps", "Two\nlines"])?})
        }
        "text.setList" => json!({"ids": s(&r.some(&texts, 2)), "list": r.pick(&["bullet", "ordered", "none"])?}),
        "text.setRangeStyle" => {
            json!({"id": r.pick(&texts)?.to_string(), "start": 1, "end": 4, "italic": true, "fontSize": r.num(10.0, 30.0)})
        }
        "text.setStyle" => {
            json!({"ids": s(&r.some(&texts, 2)), "fontSize": r.num(10.0, 40.0), "lineHeight": r.pick(&[0.0, 24.0])?,
                                  "letterSpacing": r.num(-1.0, 2.0), "align": r.pick(&["left", "center", "right"])?,
                                  "resize": r.pick(&["autoWidth", "autoHeight", "fixed"])?})
        }
        "vector.setNetwork" => {
            json!({"id": r.pick(&of(doc, &[NodeKind::Vector]))?.to_string(), "path": "M0 0 L 30 0 L 30 30 L 0 30 Z"})
        }
        "variable.createCollection" => {
            json!({"name": format!("Collection {}", r.below(100)), "modes": if r.chance(50) { json!(["One", "Two"]) } else { json!(null) }})
        }
        "variable.renameCollection" => {
            json!({"id": r.pick(&collections(doc))?.to_string(), "name": format!("Tokens {}", r.below(100))})
        }
        "variable.deleteCollection" => json!({"id": r.pick(&collections(doc))?.to_string()}),
        "variable.addMode" => {
            let col = r.pick(&collections(doc))?;
            let from = r.chance(50).then(|| r.pick(&mode_ids(doc, col))).flatten();
            json!({"collection": col.to_string(), "copyFrom": from.map(|m| m.to_string())})
        }
        "variable.renameMode" | "variable.removeMode" | "variable.setDefaultMode" => {
            // A collection keeps at least one mode.
            let cols: Vec<NodeId> = collections(doc)
                .into_iter()
                .filter(|c| name != "variable.removeMode" || mode_ids(doc, *c).len() > 1)
                .collect();
            let col = r.pick(&cols)?;
            let mode = r.pick(&mode_ids(doc, col))?;
            let mut a = json!({"collection": col.to_string(), "mode": mode.to_string()});
            if name == "variable.renameMode" {
                a["name"] = json!(format!("Mode R{}", r.below(10_000)));
            }
            a
        }
        "variable.create" => {
            let col = r.pick(&collections(doc))?;
            let t = r.pick(&[VariableType::Color, VariableType::Float, VariableType::String, VariableType::Boolean])?;
            json!({"collection": col.to_string(), "name": fresh_var_name(doc, col, r), "type": t, "value": literal(t, r)})
        }
        "variable.rename" => {
            let v = r.pick(&variables(doc))?;
            let col = doc.get(v).unwrap().parent.unwrap();
            json!({"id": v.to_string(), "name": fresh_var_name(doc, col, r)})
        }
        "variable.setValue" => {
            let v = r.pick(&variables(doc))?;
            let d = var_data(doc, v);
            // An alias only to a variable that aliases nothing: no cycle.
            let targets: Vec<NodeId> = variables(doc)
                .into_iter()
                .filter(|t| {
                    *t != v
                        && var_data(doc, *t).resolved_type == d.resolved_type
                        && var_data(doc, *t).aliases().next().is_none()
                })
                .collect();
            let value = match r.chance(40).then(|| r.pick(&targets)).flatten() {
                Some(t) => json!({"type": "variableAlias", "id": t.to_string()}),
                None => literal(d.resolved_type, r),
            };
            let mode = r.chance(70).then(|| r.pick(&d.values_by_mode.keys().copied().collect::<Vec<_>>())).flatten();
            json!({"id": v.to_string(), "mode": mode.map(|m| m.to_string()), "value": value})
        }
        "variable.setScopes" => {
            let v = r.pick(&variables(doc))?;
            let scopes = match var_data(doc, v).resolved_type {
                VariableType::Color => {
                    r.pick(&[json!(["frameFill", "shapeFill"]), json!(["allFills"]), json!(["allScopes"])])?
                }
                VariableType::Float => {
                    r.pick(&[json!(["gap", "cornerRadius"]), json!(["fontSize"]), json!(["allScopes"])])?
                }
                VariableType::String => r.pick(&[json!(["textContent"]), json!(["allScopes"])])?,
                VariableType::Boolean => r.pick(&[json!([]), json!(["allScopes"])])?,
            };
            json!({"ids": [v.to_string()], "scopes": scopes})
        }
        "variable.setCodeSyntax" => {
            json!({"id": r.pick(&variables(doc))?.to_string(), "web": format!("--token-{}", r.below(100)), "ios": ""})
        }
        "variable.setDescription" => {
            json!({"id": r.pick(&variables(doc))?.to_string(), "description": format!("Note {}", r.below(100))})
        }
        "variable.setHidden" => {
            let pool: Vec<NodeId> = variables(doc).into_iter().chain(collections(doc)).collect();
            json!({"ids": s(&r.some(&pool, 2)), "hidden": r.chance(70)})
        }
        "variable.delete" => json!({"ids": s(&r.some(&variables(doc), 2))}),
        "variable.bind" => binding(doc, r)?,
        "style.create" => match r.below(3) {
            0 => json!({"type": "fill", "name": format!("Fill/{}", r.below(100)), "from": r.pick(&any)?.to_string(),
                        "source": r.pick(&["fills", "strokes"])?}),
            1 => json!({"type": "text", "name": format!("Text/{}", r.below(100)), "from": r.pick(&texts)?.to_string()}),
            _ => json!({"type": "grid", "name": "Grid", "layoutGrids": [{"pattern": "columns", "count": 4, "gutter": 8,
                        "margin": 8, "color": {"r": 1, "g": 0, "b": 0, "a": 0.1}}]}),
        },
        "style.update" => {
            let st = r.pick(&of(doc, &[NodeKind::Style]))?;
            match doc.get(st)?.style.as_ref()?.style_type {
                vangogh_schema::StyleType::Fill => json!({"id": st.to_string(), "paints": [paint(r)]}),
                vangogh_schema::StyleType::Text => {
                    let mut t = doc.get(st)?.style.as_ref()?.text.clone()?;
                    t.font_size = r.num(10.0, 30.0);
                    json!({"id": st.to_string(), "text": t})
                }
                _ => json!({"id": st.to_string(), "description": format!("Note {}", r.below(100))}),
            }
        }
        "style.apply" => {
            let st = r.pick(&of(doc, &[NodeKind::Style]))?;
            match doc.get(st)?.style.as_ref()?.style_type {
                vangogh_schema::StyleType::Fill => {
                    json!({"ids": s(&r.some(&any, 2)), "style": st.to_string(), "slot": r.pick(&["fill", "stroke"])?})
                }
                vangogh_schema::StyleType::Text => json!({"ids": s(&r.some(&texts, 2)), "style": st.to_string()}),
                vangogh_schema::StyleType::Effect => json!({"ids": s(&r.some(&any, 2)), "style": st.to_string()}),
                vangogh_schema::StyleType::Grid => json!({"ids": s(&r.some(&frames, 2)), "style": st.to_string()}),
            }
        }
        "style.detach" => {
            let linked = all(doc, |n| n.styles.is_some());
            json!({"ids": s(&r.some(&linked, 2)), "slots": if r.chance(50) { json!(null) } else { json!([r.pick(&["fill", "stroke", "text", "effect"])?]) }})
        }
        "style.rename" => {
            json!({"id": r.pick(&of(doc, &[NodeKind::Style]))?.to_string(), "name": format!("Renamed/{}", r.below(100))})
        }
        "style.reorder" => json!({"id": r.pick(&of(doc, &[NodeKind::Style]))?.to_string(), "position": r.below(3)}),
        "variable.reorderModes" => {
            let cols: Vec<NodeId> = collections(doc).into_iter().filter(|c| mode_ids(doc, *c).len() > 1).collect();
            let col = r.pick(&cols)?;
            let mut modes = mode_ids(doc, col);
            let k = 1 + r.below(modes.len() - 1);
            modes.rotate_left(k);
            json!({"collection": col.to_string(), "modes": s(&modes)})
        }
        "variable.reorder" => json!({"id": r.pick(&variables(doc))?.to_string(), "position": r.below(4)}),
        "component.reorderProperties" => {
            let owners = all(doc, |n| n.component.as_ref().is_some_and(|c| c.component_property_definitions.len() > 1));
            let o = r.pick(&owners)?;
            let defs = doc.get(o)?.component.as_ref()?.component_property_definitions.clone();
            let variant = |k: &String| defs[k].kind == vangogh_schema::ComponentPropertyType::Variant;
            let (mut first, mut rest): (Vec<String>, Vec<String>) = defs.keys().cloned().partition(variant);
            let (a, b) = (r.below(first.len().max(1)), r.below(rest.len().max(1)));
            let (fl, rl) = (first.len(), rest.len());
            first.rotate_left(a.min(fl));
            rest.rotate_left(b.min(rl));
            let keys = [first, rest].concat();
            json!({"id": o.to_string(), "keys": keys})
        }
        "style.delete" => json!({"ids": s(&r.some(&of(doc, &[NodeKind::Style]), 2))}),
        "variable.import" => json!({"format": "css", "text": format!(
            ":root {{ --brand: {}; --space-{}: {}px; }}\n[data-theme=dark] {{ --brand: {}; }}",
            r.hex(), r.below(9), r.below(40), r.hex()
        )}),
        "variable.unbind" => {
            let bound = all(doc, |n| n.bound_variables.is_some());
            let id = r.pick(&bound)?;
            let paths: Vec<String> = doc.get(id).unwrap().bound_variables.as_ref().unwrap().keys().cloned().collect();
            json!({"ids": [id.to_string()], "paths": if r.chance(50) { json!(null) } else { json!([r.pick(&paths)?]) }})
        }
        "component.create" | "component.createMultiple" => {
            let free: Vec<NodeId> = any
                .iter()
                .copied()
                .filter(|id| {
                    doc.enclosing_component(*id).is_none()
                        && doc.outer_instance(*id).is_none()
                        // (A boolean holds shapes, not the component around one.)
                        && doc.get(*id).and_then(|n| n.parent).and_then(|p| doc.get(p)).is_some_and(|p| p.kind != NodeKind::BooleanOp)
                        && !doc.subtree(*id).iter().any(|d| {
                            doc.get(*d).is_some_and(|n| matches!(n.kind, NodeKind::Component | NodeKind::Section))
                        })
                        && doc.get(*id).is_some_and(|n| {
                            !matches!(n.kind, NodeKind::ComponentSet | NodeKind::Section | NodeKind::Slice)
                        })
                })
                .collect();
            match r.below(3) {
                0 => json!({"ids": [r.pick(&free)?.to_string()]}),
                _ => {
                    let sibs = siblings(doc, r, 1, 3, |_| true, false)?;
                    if !sibs.iter().all(|x| free.contains(x)) {
                        return None;
                    }
                    json!({"ids": s(&sibs)})
                }
            }
        }
        "instance.create" => {
            let mains = of(doc, &[NodeKind::Component, NodeKind::ComponentSet]);
            let main = r.pick(&mains)?;
            let parent = if r.chance(50) { r.pick(&pages)? } else { r.pick(&frames)? };
            json!({"component": main.to_string(), "parent": parent.to_string(), "x": r.num(0.0, 300.0), "y": r.num(0.0, 300.0)})
        }
        "componentSet.combineAsVariants" => {
            let lone: Vec<NodeId> = of(doc, &[NodeKind::Component])
                .into_iter()
                .filter(|c| {
                    doc.get(*c)
                        .and_then(|n| n.parent)
                        .and_then(|p| doc.get(p))
                        .is_some_and(|p| p.kind != NodeKind::ComponentSet)
                })
                .collect();
            let first = r.pick(&lone)?;
            let parent = doc.get(first)?.parent;
            let sibs: Vec<NodeId> = lone.into_iter().filter(|c| doc.get(*c).unwrap().parent == parent).collect();
            json!({"ids": s(&r.some(&sibs, 3))})
        }
        "variant.add" => json!({"id": r.pick(&of(doc, &[NodeKind::Component, NodeKind::ComponentSet]))?.to_string()}),
        "component.addProperty" => {
            let target = r.pick(&of(doc, &[NodeKind::Component, NodeKind::ComponentSet]))?;
            match r.below(4) {
                0 => {
                    json!({"id": target.to_string(), "name": format!("Show {}", r.below(9)), "type": "boolean", "defaultValue": r.chance(50)})
                }
                1 => json!({"id": target.to_string(), "name": "Note", "type": "text", "defaultValue": "Hi"}),
                2 => {
                    json!({"id": target.to_string(), "name": format!("Tone{}", r.below(9)), "type": "variant", "defaultValue": "Calm"})
                }
                _ => json!({"id": target.to_string(), "name": "Content", "type": "slot"}),
            }
        }
        "component.editProperty" | "component.removeProperty" | "component.bindProperty" => {
            let owners =
                all(doc, |n| n.component.as_ref().is_some_and(|c| !c.component_property_definitions.is_empty()));
            let o = r.pick(&owners)?;
            let defs = doc.get(o)?.component.as_ref()?.component_property_definitions.clone();
            let keys: Vec<String> = defs.keys().cloned().collect();
            let key = r.pick(&keys)?;
            let def = &defs[&key];
            let variant_props =
                defs.values().filter(|d| d.kind == vangogh_schema::ComponentPropertyType::Variant).count();
            match name {
                // A set keeps one variant property (deleting the set is its own action).
                "component.removeProperty"
                    if def.kind == vangogh_schema::ComponentPropertyType::Variant && variant_props == 1 =>
                {
                    return None;
                }
                "component.removeProperty" => json!({"id": o.to_string(), "key": key}),
                "component.editProperty" => match def.kind {
                    vangogh_schema::ComponentPropertyType::Variant => {
                        let from = r.pick(&def.variant_options)?;
                        json!({"id": o.to_string(), "key": key, "renameValue": {"from": from, "to": format!("V{}", r.below(99))}})
                    }
                    vangogh_schema::ComponentPropertyType::Text => {
                        json!({"id": o.to_string(), "key": key, "defaultValue": format!("Text {}", r.below(99))})
                    }
                    _ => json!({"id": o.to_string(), "key": key, "name": format!("Renamed {}", r.below(99))}),
                },
                _ => {
                    let mains: Vec<NodeId> =
                        if doc.get(o)?.kind == NodeKind::ComponentSet { doc.children(o).to_vec() } else { vec![o] };
                    let (field, fits): (&str, fn(&vangogh_schema::Node) -> bool) = match def.kind {
                        vangogh_schema::ComponentPropertyType::Boolean => ("visible", |_| true),
                        vangogh_schema::ComponentPropertyType::Text => ("characters", |n| n.kind == NodeKind::Text),
                        vangogh_schema::ComponentPropertyType::InstanceSwap => {
                            ("mainComponent", |n| n.kind == NodeKind::Instance)
                        }
                        vangogh_schema::ComponentPropertyType::Slot => ("slot", |n| n.kind == NodeKind::Frame),
                        vangogh_schema::ComponentPropertyType::Variant => return None,
                    };
                    let layers: Vec<NodeId> = mains
                        .iter()
                        .flat_map(|m| doc.subtree(*m).into_iter().skip(1))
                        .filter(|d| doc.get(*d).is_some_and(|n| n.instance_source.is_none() && fits(n)))
                        .collect();
                    let layer = r.pick(&layers)?;
                    json!({"layer": layer.to_string(), "field": field, "key": if r.chance(80) { json!(key) } else { json!(null) }})
                }
            }
        }
        "component.setDescription" => {
            json!({"id": r.pick(&of(doc, &[NodeKind::Component, NodeKind::ComponentSet]))?.to_string(),
            "description": format!("Use for {}", r.below(99)), "documentationLinks": ["https://example.com/doc"]})
        }
        "component.setExposed" => {
            let nested = all(doc, |n| {
                n.kind == NodeKind::Instance && n.instance_source.is_none() && doc.enclosing_component(n.id).is_some()
            });
            json!({"ids": [r.pick(&nested)?.to_string()], "exposed": r.chance(70)})
        }
        "instance.setProperties" => {
            let insts = all(doc, |n| n.kind == NodeKind::Instance && doc.main_component(n.id).is_some());
            let i = r.pick(&insts)?;
            let main = doc.main_component(i)?;
            let set = doc
                .get(main)?
                .parent
                .filter(|p| doc.get(*p).is_some_and(|n| n.kind == NodeKind::ComponentSet))
                .unwrap_or(main);
            let defs = doc.get(set)?.component.as_ref()?.component_property_definitions.clone();
            let (key, def) = r.pick(&defs.into_iter().collect::<Vec<_>>())?;
            let value = match def.kind {
                vangogh_schema::ComponentPropertyType::Variant => json!(r.pick(&def.variant_options)?),
                vangogh_schema::ComponentPropertyType::Boolean => json!(r.chance(50)),
                vangogh_schema::ComponentPropertyType::Text => json!(format!("Value {}", r.below(99))),
                vangogh_schema::ComponentPropertyType::InstanceSwap => {
                    json!(r.pick(&of(doc, &[NodeKind::Component]))?.to_string())
                }
                vangogh_schema::ComponentPropertyType::Slot => return None,
            };
            json!({"id": i.to_string(), "properties": {key: value}})
        }
        "instance.swap" => {
            let inst = r.pick(&of(doc, &[NodeKind::Instance]))?;
            // Not the main around it (a main can't hold an instance of itself).
            let home = doc.enclosing_component(inst);
            let around = |m: NodeId| {
                home.is_some_and(|h| h == m || doc.is_ancestor(m, h) || doc.get(h).and_then(|n| n.parent) == Some(m))
            };
            let mains: Vec<NodeId> =
                of(doc, &[NodeKind::Component, NodeKind::ComponentSet]).into_iter().filter(|m| !around(*m)).collect();
            json!({"id": inst.to_string(), "component": r.pick(&mains)?.to_string(),
                   "carry": if r.chance(30) { "textOnly" } else { "names" }})
        }
        "component.convertToSlot" => {
            let layers = all(doc, |n| {
                n.instance_source.is_none()
                    && doc.enclosing_component(n.id).is_some_and(|m| m != n.id)
                    && n.kind != NodeKind::Component
            });
            json!({"ids": [r.pick(&layers)?.to_string()]})
        }
        "instance.resetOverrides" => {
            // Instances with overrides (or property values), or layers inside them.
            let changed = |n: &vangogh_schema::Node| {
                n.instance.as_ref().is_some_and(|i| !i.overrides.is_empty() || !i.component_properties.is_empty())
            };
            let targets = all(doc, |n| doc.outer_instance(n.id).and_then(|o| doc.get(o)).is_some_and(changed));
            json!({"ids": [r.pick(&targets)?.to_string()]})
        }
        "instance.detach" => json!({"ids": [r.pick(&of(doc, &[NodeKind::Instance]))?.to_string()]}),
        "instance.pushToMain" => {
            let placed = all(doc, |n| {
                n.kind == NodeKind::Instance
                    && n.instance_source.is_none()
                    && doc.enclosing_component(n.id).is_none()
                    && doc.main_component(n.id).is_some()
                    && n.instance.as_ref().is_some_and(|i| !i.overrides.is_empty())
            });
            json!({"id": r.pick(&placed)?.to_string()})
        }
        "component.restore" => {
            let missing = all(doc, |n| {
                n.kind == NodeKind::Instance && n.instance_source.is_none() && doc.main_component(n.id).is_none()
            });
            json!({"id": r.pick(&missing)?.to_string()})
        }
        "node.setMode" => {
            let col = r.pick(&collections(doc))?;
            let targets: Vec<NodeId> = pages.iter().copied().chain(frames.iter().copied()).collect();
            let mode = r.chance(75).then(|| r.pick(&mode_ids(doc, col))).flatten();
            json!({"ids": [r.pick(&targets)?.to_string()], "collection": col.to_string(), "mode": mode.map(|m| m.to_string())})
        }
        _ => return None,
    })
}

/// The generators make only arguments a command should take; a command that finds nothing to do
/// (`no_op`) or nothing to change (`no_match`) is skipped. Any other refusal fails the test: a
/// wrongful refusal (an edit inside a main with instances refused as an edit of an instance, say)
/// is a bug like a wrong result.
fn acceptable(code: &str) -> bool {
    matches!(code, "no_op" | "no_match")
}

fn names() -> Vec<String> {
    registry().list().into_iter().map(|c| c.name).collect()
}

/// Run one generated command on `doc`; on success check that undo restores exactly what was
/// there and redo exactly what it made, and leave it applied. Returns whether it ran.
fn step(doc: &mut Doc, ids: &mut IdGen, history: &mut History, name: &str, r: &mut Rng) -> Result<bool, TestCaseError> {
    let Some(args) = args_for(name, doc, r) else { return Ok(false) };
    // Generators pick layers of a kind (`r.some(&frames, 2)`); a document with none of that kind
    // (after a delete, say) has nothing to run the command on — not a refusal to test.
    if args.get("ids").and_then(Value::as_array).is_some_and(|a| a.is_empty()) {
        return Ok(false);
    }
    let before: Document = doc.document().clone();
    // System commands (vanGogh Lens adding a screen) run as vanGogh itself; the rest as a person.
    let system = registry().list().iter().any(|c| c.name == name && c.system);
    let actor = if system { Actor::System } else { Actor::User { id: "test".into() } };
    let applied = match registry().exec(doc, ids, actor.clone(), name, args.clone()) {
        Ok((applied, _)) => applied,
        Err(e) if acceptable(&e.code) => {
            prop_assert_eq!(doc.document(), &before, "a refused {} changed the document", name);
            return Ok(false);
        }
        Err(e) => return Err(TestCaseError::fail(format!("{name} {args}: {e}"))),
    };
    history.record(&applied);
    let after: Document = doc.document().clone();
    doc.check_invariants().map_err(TestCaseError::fail)?;
    doc.check_resolved().map_err(|e| TestCaseError::fail(format!("{name} {args}: {e}")))?;
    doc.check_instances().map_err(|e| TestCaseError::fail(format!("{name} {args}: {e}")))?;
    history.undo(doc, actor.clone()).expect("a step").map_err(|e| TestCaseError::fail(format!("undo {name}: {e}")))?;
    prop_assert!(
        doc.document() == &before,
        "undo of {} {} isn't exact:\n{}",
        name,
        args,
        diff(&before, doc.document())
    );
    doc.check_invariants().map_err(TestCaseError::fail)?;
    history.redo(doc, actor).expect("a step").map_err(|e| TestCaseError::fail(format!("redo {name}: {e}")))?;
    prop_assert!(doc.document() == &after, "redo of {} {} isn't exact:\n{}", name, args, diff(&after, doc.document()));
    Ok(true)
}

/// The nodes that differ, as JSON (for failure messages).
fn diff(want: &Document, got: &Document) -> String {
    let ids: BTreeSet<&NodeId> = want.nodes.keys().chain(got.nodes.keys()).collect();
    let mut out = String::new();
    for id in ids {
        let (a, b) = (want.nodes.get(id), got.nodes.get(id));
        if a != b {
            let j = |n: Option<&std::sync::Arc<vangogh_schema::Node>>| serde_json::to_string(&n).unwrap();
            out += &format!("{id}\n  want {}\n  got  {}\n", j(a), j(b));
        }
    }
    if want.derived != got.derived {
        out += &format!("derived {:?} vs {:?}\n", want.derived, got.derived);
    }
    out
}

/// Inference must leave every existing box in place, including unselected
/// siblings and linked instances. A preservation diagnostic is atomic.
fn inferred_layout(seed: u64, choices: u64) -> Result<bool, TestCaseError> {
    let mut doc = random_doc(seed);
    let before = doc.clone();
    let selected = layout_selection(&doc, &mut Rng::new(choices)).expect("the fixture has frames and siblings");
    let args = json!({"ids": s(&selected)});
    let mut ids = IdGen::for_session(2, &doc);
    let actor = Actor::User { id: "test".into() };
    let applied = match registry().exec(&mut doc, &mut ids, actor.clone(), "autoLayout.add", args.clone()) {
        Ok((applied, _)) => applied,
        Err(e) => {
            prop_assert!(doc.document() == before.document(), "refused conversion changed {args}");
            prop_assert_eq!(e.code.as_str(), "invalid_args");
            prop_assert!(
                e.message.contains("Pass gap to make the spacing uniform")
                    || e.message.contains("Pass crossAlign to realign")
                    || e.message.starts_with("Auto layout would move or resize")
                    || e.message.contains("would change paint order"),
                "unexpected refusal for {args}: {e}"
            );
            return Ok(false);
        }
    };
    doc.check_invariants().map_err(TestCaseError::fail)?;
    doc.check_resolved().map_err(TestCaseError::fail)?;
    doc.check_instances().map_err(TestCaseError::fail)?;
    for id in scene(&before) {
        let old = before.world_bounds(id).unwrap();
        let new = doc.world_bounds(id).ok_or_else(|| TestCaseError::fail(format!("lost {id}")))?;
        let delta = [new.x - old.x, new.y - old.y, new.w - old.w, new.h - old.h];
        prop_assert!(delta.iter().all(|d| d.abs() <= 1e-7), "{args} changed {id} by {delta:?}");
    }
    let after = doc.document().clone();
    let mut history = History::new(1);
    history.record(&applied);
    history.undo(&mut doc, actor.clone()).expect("one edit").map_err(|e| TestCaseError::fail(e.to_string()))?;
    prop_assert!(doc.document() == before.document(), "inferred conversion undo for {args}");
    history.redo(&mut doc, actor).expect("one edit").map_err(|e| TestCaseError::fail(e.to_string()))?;
    prop_assert!(doc.document() == &after, "inferred conversion redo for {args}");
    Ok(true)
}

#[test]
fn generated_layout_regressions() {
    // The first seed selects shapes on either side of a live instance (292 px
    // of drift). The second is the reduced random failure (315 px of drift).
    assert!(!inferred_layout(0, 0).unwrap());
    let seed = 2888316349199758357;
    assert!(!inferred_layout(seed, seed ^ 0xC0FFEE).unwrap());
    assert!(!inferred_layout(12, 12).unwrap()); // mixed gaps
    assert!(inferred_layout(1, 1).unwrap()); // frame
    assert!(inferred_layout(4, 4).unwrap()); // siblings
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 24,
        failure_persistence: Some(Box::new(proptest::test_runner::FileFailurePersistence::Direct(
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/undo_props.proptest-regressions")
        ))),
        ..ProptestConfig::default()
    })]

    #[test]
    fn inferred_layout_preserves_geometry_or_declines_without_an_edit(seed in any::<u64>()) {
        inferred_layout(seed, seed ^ 0xC0FFEE)?;
    }

    /// Each command, alone on a fresh random document.
    #[test]
    fn every_command_undoes_and_redoes_exactly(seed in any::<u64>()) {
        let base = doc_with_free_column(seed);
        let mut r = Rng::new(seed ^ 0xC0FFEE);
        for name in names() {
            let mut doc = base.clone();
            let mut ids = IdGen::for_session(2, &doc);
            step(&mut doc, &mut ids, &mut History::new(100), &name, &mut r)?;
        }
    }

    /// Runs of random commands: each step exact, then undoing the whole run gives back the
    /// starting document and redoing it the finished one.
    #[test]
    fn runs_of_commands_undo_and_redo_exactly(seed in any::<u64>(), picks in prop::collection::vec(any::<usize>(), 1..8)) {
        run_of_commands(seed, &picks)?;
    }
}

fn run_of_commands(seed: u64, picks: &[usize]) -> Result<(), TestCaseError> {
    let mut doc = random_doc(seed);
    let start = doc.document().clone();
    let (names, mut r) = (names(), Rng::new(seed));
    let mut ids = IdGen::for_session(2, &doc);
    let mut history = History::new(100);
    let mut steps = 0;
    for p in picks {
        if step(&mut doc, &mut ids, &mut history, &names[p % names.len()], &mut r)? {
            steps += 1;
        }
    }
    let end = doc.document().clone();
    let actor = Actor::User { id: "test".into() };
    for _ in 0..steps {
        history.undo(&mut doc, actor.clone()).expect("a step").map_err(|e| TestCaseError::fail(e.to_string()))?;
    }
    prop_assert!(doc.document() == &start, "undoing the run:\n{}", diff(&start, doc.document()));
    for _ in 0..steps {
        history.redo(&mut doc, actor.clone()).expect("a step").map_err(|e| TestCaseError::fail(e.to_string()))?;
    }
    prop_assert!(doc.document() == &end, "redoing the run:\n{}", diff(&end, doc.document()));
    Ok(())
}

/// Runs that failed once (seed, picks), replayed by name (proptest's regressions file isn't
/// found for an integration test). pushToMain wrote a null for empty property values (5.X core);
/// the generator deleted the last page (5.X follow-ups). library.update refused a library whose
/// collection got a mode while the file kept a variable that the library no longer lists.
const FAILED_ONCE: &[(u64, &[usize])] = &[
    (11349769775848630599, &[15071200940112044968, 13356183181983988454]),
    (2517745566382942445, &[326112336907209749, 16976851882820286380]),
    (0, &[14480552414107479369, 3581516144667808751]),
    (7631151240551843466, &[8023653640530805258, 10554227905383640735]),
];

#[test]
fn runs_that_failed_once() {
    for (seed, picks) in FAILED_ONCE {
        run_of_commands(*seed, picks).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
    }
}

/// Every registered command has a generator, and runs (not just refuses) on some document.
#[test]
fn every_command_is_generated() {
    let mut ran: BTreeSet<String> = BTreeSet::new();
    for seed in 0..12u64 {
        let base = doc_with_free_column(seed);
        let mut r = Rng::new(seed);
        for name in names() {
            let mut doc = base.clone();
            let mut ids = IdGen::for_session(2, &doc);
            if step(&mut doc, &mut ids, &mut History::new(100), &name, &mut r).unwrap() {
                ran.insert(name);
            }
        }
    }
    let missing: Vec<String> = names().into_iter().filter(|n| !ran.contains(n)).collect();
    assert!(missing.is_empty(), "never ran: {missing:?}");
}

#[test]
fn push_to_main_generator_excludes_instances_whose_main_is_missing() {
    let mut doc = random_doc(0);
    let orphan = all(&doc, |n| n.kind == NodeKind::Instance && doc.main_component(n.id).is_none())[0];
    let child = doc.children(orphan)[0];
    let mut ids = IdGen::for_session(2, &doc);
    registry()
        .exec(&mut doc, &mut ids, Actor::System, "node.setFill", json!({"ids": [child], "color": "#FF0000"}))
        .unwrap();
    assert!(!doc.get(orphan).unwrap().instance.as_ref().unwrap().overrides.is_empty());
    let before = doc.document().clone();
    let err =
        registry().exec(&mut doc, &mut ids, Actor::System, "instance.pushToMain", json!({"id": orphan})).unwrap_err();
    assert!(err.message.contains("missing"));
    assert_eq!(doc.document(), &before, "an invalid push must not change the document");
    for seed in 0..32 {
        if let Some(args) = args_for("instance.pushToMain", &doc, &mut Rng::new(seed)) {
            let id: NodeId = serde_json::from_value(args["id"].clone()).unwrap();
            assert!(doc.main_component(id).is_some(), "generator chose orphan {id} at seed {seed}");
        }
    }
}

#[test]
fn sections_cannot_be_wrapped_and_generated_edits_keep_them_in_legal_parents() {
    let doc = Doc::new_with_page("Page");
    let ids = IdGen::for_session(1, &doc);
    let mut w = World { doc, ids };
    let page = w.doc.pages()[0];
    let section = w.run("section.create", json!({"parent":page,"w":300,"h":300}))[0];
    let frame = w.run("frame.create", json!({"parent":page,"w":100,"h":50}))[0];
    let before = w.doc.document().clone();
    for command in ["node.group", "node.frame"] {
        let err = registry()
            .exec(&mut w.doc, &mut w.ids, Actor::System, command, json!({"ids":[frame,section]}))
            .unwrap_err();
        assert_eq!(err.code, "invalid_parent");
        assert_eq!(w.doc.document(), &before);
        assert_eq!(args_for(command, &w.doc, &mut Rng::new(0)).unwrap(), json!({"ids":[frame]}));
    }
    assert_eq!(move_targets(&w.doc, &[section]), vec![page]);
}
