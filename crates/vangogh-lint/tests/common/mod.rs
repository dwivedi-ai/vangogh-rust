//! Test helpers: a small document builder and fix checks against the real command registry.
#![allow(dead_code, clippy::too_many_arguments)]

use serde_json::{Value, json};
use std::collections::HashMap;
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, IdGen};
use vangogh_geometry::{Affine, Size};
use vangogh_lint::{Config, Finding, Provider, lint};
use vangogh_schema::{
    Color, Device, Document, FractionalIndex, ModeId, Node, NodeId, NodeKind, Paint, ScreenMeta, TextData, TextResize,
};

/// Builds a document node by node (ids `1:1`, `1:2`, … in creation order).
pub struct B {
    pub doc: Document,
    next: u32,
    last_index: HashMap<NodeId, FractionalIndex>,
}

pub fn hex(s: &str) -> Color {
    Color::from_hex(s).unwrap()
}

impl Default for B {
    fn default() -> Self {
        B::new()
    }
}

impl B {
    pub fn new() -> B {
        B { doc: Document::new_with_page("Page 1"), next: 1, last_index: HashMap::new() }
    }

    pub fn page(&self) -> NodeId {
        NodeId::new(0, 1)
    }

    pub fn add(&mut self, parent: NodeId, kind: NodeKind, name: &str, x: f64, y: f64, w: f64, h: f64) -> NodeId {
        let id = NodeId::new(1, self.next);
        self.next += 1;
        let index = match self.last_index.get(&parent) {
            Some(last) => FractionalIndex::after(last),
            None => FractionalIndex::first(),
        };
        self.last_index.insert(parent, index.clone());
        let mut n = Node::new(id, kind, Some(parent), index, name);
        n.transform = Affine::translate(x, y);
        n.size = Size::new(w, h);
        self.doc.nodes.insert(id, n.into());
        id
    }

    /// A white, clipping screen on the page.
    pub fn screen(&mut self, name: &str, w: f64, h: f64, device: Device) -> NodeId {
        let p = self.page();
        let id = self.add(p, NodeKind::Frame, name, 0.0, 0.0, w, h);
        let n = self.n(id);
        n.fills = vec![Paint::solid(Color::WHITE)];
        n.clips_content = true;
        n.screen = Some(ScreenMeta { device, preset_id: None, variant_of: None, route: None });
        id
    }

    pub fn frame(&mut self, parent: NodeId, name: &str, x: f64, y: f64, w: f64, h: f64) -> NodeId {
        self.add(parent, NodeKind::Frame, name, x, y, w, h)
    }

    pub fn group(&mut self, parent: NodeId, name: &str, x: f64, y: f64, w: f64, h: f64) -> NodeId {
        self.add(parent, NodeKind::Group, name, x, y, w, h)
    }

    pub fn rect(&mut self, parent: NodeId, name: &str, x: f64, y: f64, w: f64, h: f64, fill: &str) -> NodeId {
        let id = self.add(parent, NodeKind::Rectangle, name, x, y, w, h);
        self.n(id).fills = vec![Paint::solid(hex(fill))];
        id
    }

    /// A text layer named after its content, `size` px, colored `fill`.
    pub fn text(
        &mut self,
        parent: NodeId,
        chars: &str,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        size: f64,
        fill: &str,
    ) -> NodeId {
        let id = self.add(parent, NodeKind::Text, chars, x, y, w, h);
        let n = self.n(id);
        n.text = Some(TextData {
            characters: chars.into(),
            font_size: size,
            resize: TextResize::AutoWidth,
            ..TextData::default()
        });
        n.fills = vec![Paint::solid(hex(fill))];
        id
    }

    pub fn n(&mut self, id: NodeId) -> &mut Node {
        std::sync::Arc::make_mut(self.doc.nodes.get_mut(&id).unwrap())
    }

    pub fn fill(&mut self, id: NodeId, fill: &str) -> &mut Self {
        self.n(id).fills = vec![Paint::solid(hex(fill))];
        self
    }

    pub fn build(&self) -> Doc {
        Doc::from_document(self.doc.clone()).unwrap()
    }
}

/// The fixtures' declared design scales: a 4 px spacing grid with 0, 1 and 2 px steps, and a
/// type scale. vanGogh assumes no scale for a design that declares none.
pub fn scales() -> Config {
    let mut c = Config::default();
    c.spacing.base = 4.0;
    c.spacing.values = vec![0.0, 1.0, 2.0];
    c.type_scale.sizes = vec![
        10.0, 11.0, 12.0, 13.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 32.0, 36.0, 40.0, 48.0, 56.0, 64.0, 72.0, 96.0,
    ];
    c.type_scale.max_sizes_per_screen = Some(6);
    c
}

/// Findings of every standard rule with the fixtures' scales and no provider.
pub fn run(doc: &Doc) -> Vec<Finding> {
    lint(doc, None, &scales(), &())
}

/// Findings of one rule.
pub fn only(doc: &Doc, rule: &str, provider: &dyn Provider) -> Vec<Finding> {
    let f = lint(doc, None, &scales(), provider);
    f.into_iter().filter(|f| f.rule == rule).collect()
}

pub fn only_default(doc: &Doc, rule: &str) -> Vec<Finding> {
    only(doc, rule, &())
}

/// Run a registered command on `doc` (as session 500); its selection.
pub fn exec(doc: &mut Doc, name: &str, args: Value) -> Vec<NodeId> {
    try_exec(doc, name, args.clone()).unwrap_or_else(|e| panic!("{name} {args}: {e}"))
}

/// [`exec`] that may fail (random documents).
pub fn try_exec(doc: &mut Doc, name: &str, args: Value) -> Result<Vec<NodeId>, String> {
    let reg = Registry::standard();
    let mut ids = IdGen::for_session(500, doc);
    reg.exec(doc, &mut ids, Actor::System, name, args).map(|r| r.1.unwrap_or_default()).map_err(|e| e.to_string())
}

/// A variable collection with these modes (the first the default): its id and mode ids.
pub fn collection(doc: &mut Doc, name: &str, modes: &[&str]) -> (NodeId, Vec<ModeId>) {
    let col = exec(doc, "variable.createCollection", json!({ "name": name, "modes": modes }))[0];
    let data = doc.get(col).unwrap().variable_collection.as_deref().unwrap();
    (col, data.modes.iter().map(|m| m.mode_id).collect())
}

/// A variable in `col`: `value` in every mode (a hex string or a number), `scopes` (empty = all).
pub fn variable(doc: &mut Doc, col: NodeId, name: &str, value: Value, scopes: &[&str]) -> NodeId {
    let t = if value.is_string() { "color" } else { "float" };
    let mut args = json!({ "collection": col, "name": name, "type": t, "value": value });
    if !scopes.is_empty() {
        args["scopes"] = json!(scopes);
    }
    exec(doc, "variable.create", args)[0]
}

/// Bind `path` of `ids` to `variable`.
pub fn bind(doc: &mut Doc, ids: &[NodeId], path: &str, variable: NodeId) {
    exec(doc, "variable.bind", json!({ "ids": ids, "path": path, "variable": variable }));
}

/// Check every fix: available ones must name a registered command and dry-run cleanly against
/// `doc`; unavailable ones must explain why.
pub fn assert_fixes_valid(doc: &Doc, findings: &[Finding]) {
    let reg = Registry::standard();
    for f in findings {
        let Some(fix) = &f.fix else { continue };
        if fix.available {
            assert!(reg.contains(&fix.command), "{}: unknown command {}", f.rule, fix.command);
            let mut ids = IdGen::for_session(999, doc);
            reg.dry_run(doc, &mut ids, Actor::System, &fix.command, fix.args.clone())
                .unwrap_or_else(|e| panic!("{} fix {} {} failed: {e}", f.rule, fix.command, fix.args));
        } else {
            assert!(fix.reason.as_deref().is_some_and(|r| !r.is_empty()), "{}: unavailable fix without reason", f.rule);
        }
    }
}

/// Apply a finding's fix to `doc` (it must be available).
pub fn apply_fix(doc: &mut Doc, f: &Finding) {
    let fix = f.fix.as_ref().expect("finding has a fix");
    assert!(fix.available, "{} fix is unavailable", f.rule);
    let reg = Registry::standard();
    let mut ids = IdGen::for_session(999, doc);
    reg.exec(doc, &mut ids, Actor::System, &fix.command, fix.args.clone())
        .unwrap_or_else(|e| panic!("{} fix {} failed: {e}", f.rule, fix.command));
}
