//! Bindings keyed by list position (`fills.2.color`) follow their paint through every edit of
//! the list (5.1 follow-up, 5.2): random inserts, removals, reorders and edits of fills through
//! `node.setPaints`, checked against a model that tracks each paint by identity. A paint whose
//! colour is typed over loses its binding; every other bound paint keeps it at its new index, and
//! the variable still drives that paint afterwards.

use proptest::prelude::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, IdGen};
use vangogh_schema::{Color, NodeId, Paint};

#[derive(Clone, Debug)]
struct Item {
    color: Color,
    opacity: f32,
    visible: bool,
    /// The variable bound to its colour (index into `vars`).
    var: Option<usize>,
}

fn run(reg: &Registry, doc: &mut Doc, ids: &mut IdGen, name: &str, args: Value) -> Vec<NodeId> {
    let (_, sel) =
        reg.exec(doc, ids, Actor::System, name, args.clone()).unwrap_or_else(|e| panic!("{name} {args}: {e}"));
    doc.check_invariants().unwrap();
    doc.check_resolved().unwrap();
    sel.unwrap_or_default()
}

fn paints(items: &[Item]) -> Value {
    json!(
        items
            .iter()
            .map(|i| json!({"type": "solid", "color": i.color, "opacity": i.opacity, "visible": i.visible}))
            .collect::<Vec<_>>()
    )
}

/// Distinct colours from `n` (so paints are told apart by value, as the model does by identity).
fn color(n: u32) -> Color {
    Color::rgba((n % 251) as f32 / 255.0, ((n / 251) % 251) as f32 / 255.0, 0.25, 1.0)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 200, ..ProptestConfig::default() })]

    #[test]
    fn bindings_follow_their_paints(seed in any::<u64>(), edits in prop::collection::vec((0u8..5, any::<u16>(), any::<u16>()), 1..10)) {
        let reg = Registry::standard();
        let mut doc = Doc::new_with_page("Page 1");
        let mut ids = IdGen::for_session(1, &doc);
        let mut next = 1 + (seed % 1000) as u32;
        let mut fresh = || { next += 1; color(next) };
        // Three variables with distinct colours.
        let vars: Vec<NodeId> = (0..3)
            .map(|i| run(&reg, &mut doc, &mut ids, "variable.create", json!({"name": format!("c/{i}"), "type": "color", "value": fresh()}))[0])
            .collect();
        let var_color = |doc: &Doc, v: usize| match doc.get(vars[v]).unwrap().variable.as_ref().unwrap().values_by_mode.values().next() {
            Some(vangogh_schema::VariableValue::Color(c)) => *c,
            other => panic!("{other:?}"),
        };
        let page = doc.pages()[0].to_string();
        let r = run(&reg, &mut doc, &mut ids, "shape.createRectangle", json!({"parent": page, "x": 0, "y": 0, "w": 10, "h": 10}))[0];
        // Four paints; the second and fourth bound.
        let mut items: Vec<Item> = (0..4).map(|_| Item { color: fresh(), opacity: 1.0, visible: true, var: None }).collect();
        run(&reg, &mut doc, &mut ids, "node.setPaints", json!({"ids": [r.to_string()], "list": "fills", "paints": paints(&items)}));
        for (at, v) in [(1usize, 0usize), (3, 1)] {
            run(&reg, &mut doc, &mut ids, "variable.bind", json!({"ids": [r.to_string()], "path": format!("fills.{at}.color"), "variable": vars[v].to_string()}));
            items[at].var = Some(v);
            items[at].color = var_color(&doc, v);
        }
        for (kind, a, b) in edits {
            let n = items.len();
            let before = paints(&items);
            match kind {
                // Insert a new paint.
                0 if n < 8 => items.insert(a as usize % (n + 1), Item { color: fresh(), opacity: 1.0, visible: true, var: None }),
                // Remove one.
                1 if n > 1 => { items.remove(a as usize % n); }
                // Move one.
                2 if n > 1 => { let it = items.remove(a as usize % n); items.insert(b as usize % n, it); }
                // Edit its opacity / visibility in place (keeps the binding).
                3 if n > 0 => { let it = &mut items[a as usize % n]; it.opacity = 0.5; it.visible = !it.visible; }
                // Type over its colour (drops the binding).
                4 if n > 0 => { let it = &mut items[a as usize % n]; it.color = fresh(); it.var = None; }
                _ => continue,
            }
            if paints(&items) == before {
                continue;
            }
            run(&reg, &mut doc, &mut ids, "node.setPaints", json!({"ids": [r.to_string()], "list": "fills", "paints": paints(&items)}));
            let want: BTreeMap<String, NodeId> = items.iter().enumerate()
                .filter_map(|(i, it)| it.var.map(|v| (format!("fills.{i}.color"), vars[v])))
                .collect();
            let got = doc.get(r).unwrap().bound_variables.clone().unwrap_or_default();
            prop_assert_eq!(&got, &want);
        }
        // The variables still drive their paints where they are now.
        for (v, var) in vars.iter().enumerate() {
            let c = fresh();
            run(&reg, &mut doc, &mut ids, "variable.setValue", json!({"id": var.to_string(), "value": c}));
            for (i, it) in items.iter_mut().enumerate() {
                if it.var == Some(v) {
                    it.color = c;
                    let Paint::Solid { color, .. } = &doc.get(r).unwrap().fills[i] else { panic!("solid") };
                    prop_assert_eq!(*color, c);
                }
            }
        }
    }
}
