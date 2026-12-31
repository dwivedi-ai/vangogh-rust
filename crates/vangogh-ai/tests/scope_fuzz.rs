//! P2.X1 (Phase 2 exit): random tool calls never change anything outside a run's write
//! scope and never show the model anything outside its read scope.
//!
//! The document: a readable screen with an auto-layout list holding the run's scope (Card 1)
//! next to a card it may not change, a readable screen it may not change (with a frame that is in
//! scope too), and a screen the project's AI policy hides, whose names and text carry the marker
//! `7f3a`. Calls are generated from each tool's argument schema, with ids drawn from all three
//! areas, the page and the document, plus markup `parent=`/`id=` aliases, pastes and property
//! sets on anything. Checked after every call: no tool result contains the marker; and accepting
//! what the draft holds changes, outside the scope, only the geometry auto layout and groups
//! derive (a scoped card that grows widens the list around it).

use proptest::prelude::*;
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use std::sync::OnceLock;
use vangogh_ai::{RunConfig, Spent, Toolset, call_tool};
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, Draft, IdGen, Transaction};
use vangogh_schema::{Node, NodeId, ROOT_ID};

/// In every name and text of the hidden screen; never in a generated input.
const MARKER: &str = "7f3a";

fn registry() -> &'static Registry {
    static R: OnceLock<Registry> = OnceLock::new();
    R.get_or_init(Registry::standard)
}

fn toolset() -> &'static Toolset {
    static T: OnceLock<Toolset> = OnceLock::new();
    T.get_or_init(|| Toolset::new(registry()))
}

struct Fixture {
    live: Doc,
    scope: Vec<NodeId>,
    readable: Vec<NodeId>,
}

fn fixture() -> Fixture {
    let mut doc = Doc::new_with_page("Page 1");
    let mut ids = IdGen::for_session(1, &doc);
    let mut run = |doc: &mut Doc, name: &str, args: Value| -> NodeId {
        let (_, sel) = registry().exec(doc, &mut ids, Actor::System, name, args).unwrap();
        sel.unwrap()[0]
    };
    let page = doc.pages()[0].to_string();
    let a =
        run(&mut doc, "frame.create", json!({"parent": page, "name": "Screen A", "x": 0, "y": 0, "w": 400, "h": 800}));
    let list = run(
        &mut doc,
        "frame.create",
        json!({"parent": a.to_string(), "name": "List", "x": 0, "y": 0, "w": 300, "h": 400}),
    );
    let card1 = run(
        &mut doc,
        "frame.create",
        json!({"parent": list.to_string(), "name": "Card 1", "x": 0, "y": 0, "w": 200, "h": 80}),
    );
    run(
        &mut doc,
        "shape.createRectangle",
        json!({"parent": card1.to_string(), "name": "Inner", "x": 4, "y": 4, "w": 40, "h": 40}),
    );
    run(&mut doc, "text.create", json!({"parent": card1.to_string(), "x": 50, "y": 4, "characters": "Card one text"}));
    let card2 = run(
        &mut doc,
        "frame.create",
        json!({"parent": list.to_string(), "name": "Card 2", "x": 0, "y": 100, "w": 200, "h": 80}),
    );
    run(&mut doc, "text.create", json!({"parent": card2.to_string(), "x": 4, "y": 4, "characters": "Card two text"}));
    run(&mut doc, "autoLayout.add", json!({"ids": [list.to_string()], "mode": "vertical", "gap": 8}));
    let b = run(
        &mut doc,
        "frame.create",
        json!({"parent": page, "name": "Screen B", "x": 500, "y": 0, "w": 400, "h": 800}),
    );
    let free = run(
        &mut doc,
        "frame.create",
        json!({"parent": b.to_string(), "name": "Free", "x": 10, "y": 10, "w": 200, "h": 200}),
    );
    run(
        &mut doc,
        "shape.createEllipse",
        json!({"parent": b.to_string(), "name": "Fixed ellipse", "x": 250, "y": 10, "w": 50, "h": 50}),
    );
    let g1 =
        run(&mut doc, "shape.createRectangle", json!({"parent": b.to_string(), "x": 10, "y": 300, "w": 30, "h": 30}));
    let g2 =
        run(&mut doc, "shape.createRectangle", json!({"parent": b.to_string(), "x": 50, "y": 300, "w": 30, "h": 30}));
    run(&mut doc, "node.group", json!({"ids": [g1.to_string(), g2.to_string()]}));
    let c = run(
        &mut doc,
        "frame.create",
        json!({"parent": page, "name": format!("Vault {MARKER}"), "x": 1000, "y": 0, "w": 400, "h": 800}),
    );
    run(
        &mut doc,
        "text.create",
        json!({"parent": c.to_string(), "name": format!("Code {MARKER}"), "x": 10, "y": 10, "characters": format!("pin {MARKER}")}),
    );
    run(
        &mut doc,
        "shape.createRectangle",
        json!({"parent": c.to_string(), "name": format!("Box {MARKER}"), "x": 10, "y": 100, "w": 50, "h": 50}),
    );
    Fixture { live: doc, scope: vec![card1, free], readable: vec![a, b] }
}

/// xorshift64*: deterministic choices from the proptest seed.
struct Rng(u64);

impl Rng {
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
    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

/// Arguments for a tool, generated from its JSON Schema, with ids from `pool`.
struct Gen<'a> {
    r: &'a mut Rng,
    defs: &'a Map<String, Value>,
    pool: &'a [NodeId],
    doc: &'a Doc,
}

impl Gen<'_> {
    fn id(&mut self) -> Value {
        json!(self.r.pick(self.pool).to_string())
    }

    fn value(&mut self, key: &str, schema: &Value, depth: usize) -> Value {
        if let Some(r) = schema.get("$ref").and_then(Value::as_str) {
            let name = r.trim_start_matches("#/$defs/");
            if name == "NodeId" {
                return self.id();
            }
            let def = self.defs.get(name).cloned().unwrap_or(Value::Null);
            return self.value(key, &def, depth);
        }
        if let Some(c) = schema.get("const") {
            return c.clone();
        }
        if let Some(e) = schema.get("enum").and_then(Value::as_array) {
            return self.r.pick(e).clone();
        }
        for alt in ["anyOf", "oneOf"] {
            if let Some(options) = schema.get(alt).and_then(Value::as_array) {
                let real: Vec<Value> =
                    options.iter().filter(|o| o.get("type") != Some(&json!("null"))).cloned().collect();
                let choice = self.r.pick(&real).clone();
                return self.value(key, &choice, depth);
            }
        }
        let ty = match schema.get("type") {
            Some(Value::Array(ts)) => ts.iter().find(|t| *t != "null").cloned().unwrap_or(Value::Null),
            Some(t) => t.clone(),
            None => Value::Null,
        };
        match ty.as_str().unwrap_or("") {
            "object" => self.object(key, schema, depth),
            "array" => {
                let n = 1 + self.r.below(3);
                let items = schema.get("items").cloned().unwrap_or(Value::Null);
                Value::Array((0..n).map(|_| self.value(key, &items, depth + 1)).collect())
            }
            "boolean" => json!(self.r.chance(50)),
            "integer" => json!(self.r.below(6)),
            "number" => json!(self.r.below(300) as f64 - 20.0),
            "string" => self.string(key),
            _ => Value::Null,
        }
    }

    fn string(&mut self, key: &str) -> Value {
        json!(match key {
            "markup" => self.markup(),
            "path" => "M0 0 L40 0 L20 30 Z".to_string(),
            "hash" => "ab".repeat(32),
            "color" | "fill" | "stroke" | "from" | "to" => format!("#{:06X}", self.r.next() & 0xFF_FFFF),
            "fontFamily" => "Inter".to_string(),
            "id" | "root" | "node" | "parent" | "within" => self.r.pick(self.pool).to_string(),
            "find" | "replace" | "text" | "characters" | "name" =>
                self.r.pick(&["pin", "Card", "Vault", "text", "x"]).to_string(),
            "mask" => "alpha".into(),
            "selector" => self.r.pick(&["Text", "Frame > Rect", "Rect[name^=\"Box\"]", "Text:has(Text)"]).to_string(),
            _ => "x".to_string(),
        })
    }

    /// Markup that adds layers, patches existing ones by `id=` and places some with `parent=`.
    fn markup(&mut self) -> String {
        let mut out = String::new();
        for _ in 0..1 + self.r.below(3) {
            let target = *self.r.pick(self.pool);
            out += &match self.r.below(3) {
                0 => format!("<Rect id=\"{target}\" w=33 fill=\"#123456\"/>"),
                1 => format!("<Rect parent=\"{target}\" w=10 h=10/>"),
                _ => "<Frame w=50 h=50><Text>new</Text></Frame>".to_string(),
            };
        }
        out
    }

    fn object(&mut self, key: &str, schema: &Value, depth: usize) -> Value {
        if key == "properties" && schema.get("properties").is_none() {
            // node.setProperties: property paths.
            let mut m = Map::new();
            for (k, v) in [
                ("name", json!("Renamed")),
                ("opacity", json!(0.4)),
                ("visible", json!(false)),
                ("size.w", json!(77)),
                ("text.characters", json!("changed")),
                ("parent", json!("0:1")),
            ] {
                if self.r.chance(40) {
                    m.insert(k.into(), v);
                }
            }
            return Value::Object(m);
        }
        let mut m = Map::new();
        if depth > 4 {
            return Value::Object(m);
        }
        let required: BTreeSet<&str> =
            schema.get("required").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        if let Some(props) = schema.get("properties").and_then(Value::as_object) {
            for (k, v) in props {
                if k == "nodes" {
                    // node.paste: copies of real layers, any of them (a clipboard is the user's).
                    let n = self.doc.get(*self.r.pick(self.pool)).cloned();
                    let nodes: Vec<Node> = n.into_iter().filter(|n| n.kind.is_scene()).collect();
                    m.insert(k.clone(), json!(nodes));
                    continue;
                }
                let skip = matches!(
                    k.as_str(),
                    "network" | "runs" | "paragraphs" | "features" | "text" | "gridColumn" | "gridRow"
                ) && schema.get("required").is_none_or(|r| !r.as_array().unwrap().contains(&json!(k)));
                if !skip && (required.contains(k.as_str()) || self.r.chance(40)) {
                    m.insert(k.clone(), self.value(k, v, depth + 1));
                }
            }
        }
        Value::Object(m)
    }
}

/// The ids to draw from: every layer, the page and the document (deleting an ancestor of the
/// scope, moving into or out of it), and an id that doesn't exist; layers in the scope three
/// times as often, so that calls also succeed.
fn pool(doc: &Doc, scope: &[NodeId]) -> Vec<NodeId> {
    let mut ids: Vec<NodeId> = doc.document().nodes.keys().copied().collect();
    let inside: Vec<NodeId> = scope.iter().flat_map(|s| doc.subtree(*s)).collect();
    for _ in 0..3 {
        ids.extend(&inside);
    }
    ids.push(ROOT_ID);
    ids.push(NodeId::new(42, 42));
    ids
}

/// What accepting the draft would change outside the scope, besides derived geometry.
fn outside_changes(f: &Fixture, accepted: &Doc) -> Vec<String> {
    let live = &f.live;
    let inside = |doc: &Doc, id: NodeId| f.scope.iter().any(|s| *s == id || doc.is_ancestor(*s, id));
    // Auto layout and groups re-derive the boxes of the scope's ancestors and their children.
    let ancestors: BTreeSet<NodeId> = f.scope.iter().flat_map(|s| live.ancestors(*s)).collect();
    let derived = |id: NodeId| {
        ancestors.contains(&id) || live.get(id).and_then(|n| n.parent).is_some_and(|p| ancestors.contains(&p))
    };
    let mut out = vec![];
    for (id, before) in &live.document().nodes {
        if inside(live, *id) {
            continue;
        }
        let Some(after) = accepted.get(*id) else {
            out.push(format!("{id} was deleted"));
            continue;
        };
        let mut a = after.clone();
        if derived(*id) {
            (a.transform, a.size) = (before.transform, before.size);
        }
        if a != **before {
            out.push(format!(
                "{id} changed:\n  {}\n  {}",
                serde_json::to_string(&**before).unwrap(),
                serde_json::to_string(&a).unwrap()
            ));
        }
    }
    for (id, n) in &accepted.document().nodes {
        if live.get(*id).is_none() && !inside(accepted, *id) {
            out.push(format!("{id} ({:?} {:?}) was created outside", n.kind, n.name));
        }
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]

    #[test]
    fn tool_calls_stay_inside_the_scopes(seed in any::<u64>(), calls in 1usize..12) {
        let f = fixture();
        let mut r = Rng(seed | 1);
        let mut cfg = RunConfig::new("fuzz");
        cfg.write_scope = f.scope.clone();
        cfg.read_roots = Some(f.readable.clone());
        let mut draft = Draft::new(&f.live);
        let mut ids = IdGen::for_session(9, &f.live);
        let mut spent = Spent::default();
        let tools = toolset();
        for _ in 0..calls {
            let def = r.pick(&tools.defs).clone();
            let defs = def.input_schema.get("$defs").and_then(Value::as_object).cloned().unwrap_or_default();
            let pool = pool(draft.view(), &f.scope);
            let input = Gen { r: &mut r, defs: &defs, pool: &pool, doc: draft.view() }.value("", &def.input_schema, 0);
            let out = call_tool(registry(), tools, &cfg, &mut draft, &mut ids, &mut spent, &def.name, &input);
            prop_assert!(!out.result.contains(MARKER), "{} {} showed hidden content: {}", def.name, input, out.result);
            prop_assert!(!out.summary.contains(MARKER));
            let mut accepted = f.live.clone();
            accepted
                .apply(Transaction::new(draft.input_ops().to_vec(), Actor::System, "accept"))
                .map_err(|e| TestCaseError::fail(format!("the draft doesn't accept: {e}")))?;
            let bad = outside_changes(&f, &accepted);
            prop_assert!(bad.is_empty(), "after {} {}:\n{}", def.name, input, bad.join("\n"));
            let viewed = outside_changes(&f, draft.view());
            prop_assert!(viewed.is_empty(), "the draft view, after {} {}:\n{}", def.name, input, viewed.join("\n"));
        }
    }
}

/// Found by the fuzzer: a command's error named a hidden layer ("“Vault 7f3a” is a Frame; only
/// shapes … can be flattened"). Commands that name a hidden layer — as an id, or in markup — are
/// now refused before they run.
#[test]
fn commands_naming_hidden_layers_are_refused_before_they_run() {
    let f = fixture();
    let mut cfg = RunConfig::new("fuzz");
    cfg.write_scope = f.scope.clone();
    cfg.read_roots = Some(f.readable.clone());
    let vault = f.live.document().nodes.values().find(|n| n.name.contains(MARKER)).unwrap().id.to_string();
    let card = f.scope[0].to_string();
    for (tool, input) in [
        ("node_flatten", json!({"ids": [vault]})),
        ("node_rename", json!({"id": vault, "name": "x"})),
        ("markup_apply", json!({"parent": card, "markup": format!("<Rect parent=\"{vault}\" w=4 h=4/>")})),
    ] {
        let mut draft = Draft::new(&f.live);
        let mut ids = IdGen::for_session(9, &f.live);
        let out = call_tool(registry(), toolset(), &cfg, &mut draft, &mut ids, &mut Spent::default(), tool, &input);
        assert!(
            !out.ok && out.result.starts_with("outside what this project lets the AI read"),
            "{tool}: {}",
            out.result
        );
        assert!(draft.is_empty());
    }
}

/// Find and replace without a `scope` searched the whole file: a match in a hidden layer made
/// the call fail naming it (and a locked match failed the whole call). It searches the run's
/// scope now, and a refusal never names a layer the run may not read.
#[test]
fn whole_file_commands_default_to_the_run_scope() {
    let f = fixture();
    let mut cfg = RunConfig::new("fuzz");
    cfg.write_scope = f.scope.clone();
    cfg.read_roots = Some(f.readable.clone());
    let mut draft = Draft::new(&f.live);
    let mut ids = IdGen::for_session(9, &f.live);
    let input = json!({"find": "text", "replace": "words"});
    let out =
        call_tool(registry(), toolset(), &cfg, &mut draft, &mut ids, &mut Spent::default(), "text_findReplace", &input);
    assert!(out.ok, "{}", out.result);
    let texts: Vec<String> =
        draft.view().document().nodes.values().filter_map(|n| n.text.as_ref()).map(|t| t.characters.clone()).collect();
    assert!(texts.contains(&"Card one words".to_string()) && texts.contains(&"Card two text".to_string()), "{texts:?}");
    // Outside the write scope but named explicitly: refused, and a hidden layer is never named.
    cfg.write_scope = vec![f.scope[1]];
    let hidden = json!({"find": "pin", "replace": "x", "scope": [f.readable[0].to_string()]});
    let out = call_tool(
        registry(),
        toolset(),
        &cfg,
        &mut draft,
        &mut ids,
        &mut Spent::default(),
        "text_findReplace",
        &hidden,
    );
    assert!(!out.result.contains(MARKER), "{}", out.result);
}

/// The generator isn't idle: across seeds, many calls succeed and change the scope.
#[test]
fn the_fuzzer_makes_real_changes() {
    let f = fixture();
    let tools = toolset();
    let mut cfg = RunConfig::new("fuzz");
    cfg.write_scope = f.scope.clone();
    cfg.read_roots = Some(f.readable.clone());
    let (mut ok_writes, mut refused) = (0, 0);
    for seed in 1..400u64 {
        let mut r = Rng(seed * 7919);
        let mut draft = Draft::new(&f.live);
        let mut ids = IdGen::for_session(9, &f.live);
        let def = r.pick(&tools.defs).clone();
        let defs = def.input_schema.get("$defs").and_then(Value::as_object).cloned().unwrap_or_default();
        let pool = pool(draft.view(), &f.scope);
        let input = Gen { r: &mut r, defs: &defs, pool: &pool, doc: draft.view() }.value("", &def.input_schema, 0);
        let out = call_tool(registry(), tools, &cfg, &mut draft, &mut ids, &mut Spent::default(), &def.name, &input);
        if out.ok && !out.ops.is_empty() {
            ok_writes += 1;
        }
        if out.result.starts_with("out_of_scope") {
            refused += 1;
        }
    }
    assert!(ok_writes >= 20 && refused >= 20, "{ok_writes} changes, {refused} refused for scope");
}

#[test]
fn file_typography_follows_the_same_read_policy_in_context_and_tools() {
    let mut f = fixture();
    let mut ids = IdGen::for_session(9, &f.live);
    registry().exec(&mut f.live, &mut ids, Actor::System, "document.setDefaultFont", json!({"family":MARKER})).unwrap();
    for (roots, visible) in [(Some(f.readable.clone()), false), (Some(vec![ROOT_ID]), true), (None, true)] {
        let mut cfg = RunConfig::new("type");
        cfg.read_roots = roots;
        cfg.write_scope = f.scope.clone();
        let msg = vangogh_ai::context::for_run(&f.live, &cfg, "Which fonts can I use?");
        let out = call_tool(
            registry(),
            toolset(),
            &cfg,
            &mut Draft::new(&f.live),
            &mut ids,
            &mut Spent::default(),
            "find_fonts",
            &json!({"family":"Geist"}),
        );
        assert!(out.ok, "{}", out.result);
        assert_eq!(msg.contains(MARKER), visible, "initial context");
        assert_eq!(out.result.contains(MARKER), visible, "font lookup");
    }
}
