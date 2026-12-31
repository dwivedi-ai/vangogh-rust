//! Seeded, deterministic benchmark documents, generated in code (no checked-in giant files).
//! Each fixture is created in one `Doc::apply` transaction, so auto layout and text
//! measurement have already run when a scenario starts.

use std::collections::HashMap;
use vangogh_doc::{Actor, Doc, Op, Transaction};
use vangogh_geometry::{Affine, Size};
use vangogh_schema::layout::{AutoLayout, LayoutItem, LayoutMode, Padding, Sizing};
use vangogh_schema::{Color, FractionalIndex, Node, NodeId, NodeKind, Paint, TextData, TextResize};

/// The session fixtures mint their ids in; scenarios edit as another session.
pub const FIXTURE_SESSION: u32 = 1;

/// SplitMix64: a tiny, well-mixed, seedable generator.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `lo..hi`.
    pub fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.next_u64() % (hi - lo)
    }

    pub fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.range(0, items.len() as u64) as usize]
    }
}

const PALETTE: [&str; 8] = ["#1473E6", "#E5484D", "#30A46C", "#F5A524", "#8E4EC6", "#12A594", "#F76B15", "#3E63DD"];

fn color(rng: &mut Rng) -> Color {
    Color::from_hex(rng.pick(&PALETTE)).expect("palette colors are valid")
}

const WORDS: [&str; 24] = [
    "design",
    "layer",
    "frame",
    "the",
    "auto",
    "layout",
    "a",
    "text",
    "of",
    "vangogh",
    "screen",
    "and",
    "color",
    "to",
    "component",
    "is",
    "grid",
    "with",
    "shadow",
    "in",
    "button",
    "fill",
    "for",
    "stroke",
];

/// `chars` characters of seeded prose: words, spaces and a paragraph break every ~400 characters.
pub fn prose(rng: &mut Rng, chars: usize) -> String {
    let mut s = String::with_capacity(chars + 16);
    let mut since_break = 0;
    while s.len() < chars {
        if !s.is_empty() {
            if since_break > 400 {
                s.push('\n');
                since_break = 0;
            } else {
                s.push(' ');
            }
        }
        let w = rng.pick(&WORDS);
        s.push_str(w);
        since_break += w.len() + 1;
    }
    s.truncate(chars);
    s
}

/// Collects nodes parent-first, then gives each parent's children evenly spread fractional
/// indexes in the order they were added.
struct Tree {
    doc: Doc,
    page: NodeId,
    nodes: Vec<Node>,
    next: u32,
}

impl Tree {
    fn new() -> Tree {
        // Auto layout measures text with the engine that draws it (as `Registry::standard` sets up).
        vangogh_doc::layout::set_text_measurer(vangogh_render::text_metrics);
        let doc = Doc::new_with_page("Page 1");
        let page = doc.pages()[0];
        Tree { doc, page, nodes: vec![], next: 1 }
    }

    fn add(&mut self, kind: NodeKind, parent: NodeId, name: String, edit: impl FnOnce(&mut Node)) -> NodeId {
        let id = NodeId::new(FIXTURE_SESSION, self.next);
        self.next += 1;
        let mut n = Node::new(id, kind, Some(parent), FractionalIndex::first(), name);
        edit(&mut n);
        self.nodes.push(n);
        id
    }

    fn into_doc(self) -> Doc {
        let mut doc = self.doc;
        let mut counts: HashMap<NodeId, usize> = HashMap::new();
        for n in &self.nodes {
            *counts.entry(n.parent.unwrap()).or_default() += 1;
        }
        let mut indexes: HashMap<NodeId, std::vec::IntoIter<FractionalIndex>> = counts
            .into_iter()
            .map(|(parent, k)| (parent, FractionalIndex::n_between(None, None, k).into_iter()))
            .collect();
        let ops = self
            .nodes
            .into_iter()
            .map(|mut n| {
                n.index = indexes.get_mut(&n.parent.unwrap()).unwrap().next().unwrap();
                Op::create(n)
            })
            .collect();
        doc.apply(Transaction::new(ops, Actor::System, "fixture")).expect("fixtures are valid");
        doc
    }
}

fn rect(n: &mut Node, rng: &mut Rng, x: f64, y: f64, w: f64, h: f64) {
    n.transform = Affine::translate(x, y);
    n.size = Size::new(w, h);
    n.fills = vec![Paint::solid(color(rng))];
}

fn auto_layout(mode: LayoutMode, gap: f64, padding: f64) -> Option<AutoLayout> {
    Some(AutoLayout { mode, gap, padding: Padding::all(padding), ..Default::default() })
}

fn hug() -> Option<LayoutItem> {
    Some(LayoutItem { sizing_h: Sizing::Hug, sizing_v: Sizing::Hug, ..Default::default() })
}

/// A document plus the nodes a scenario acts on.
pub struct Fixture {
    pub doc: Doc,
    pub page: NodeId,
    /// The scenario's target(s), fixture-specific (see each constructor).
    pub targets: Vec<NodeId>,
}

impl Fixture {
    pub fn node_count(&self) -> usize {
        self.doc.len()
    }
}

/// Nested auto layout: a vertical root → `sections` vertical sections → `rows` horizontal rows
/// each → `leaves` rectangles each (all frames hug). Target: the middle leaf.
pub fn nested_auto_layout(sections: usize, rows: usize, leaves: usize) -> Fixture {
    let mut rng = Rng::new(16);
    let mut t = Tree::new();
    let page = t.page;
    let root = t.add(NodeKind::Frame, page, "Root".into(), |n| {
        n.auto_layout = auto_layout(LayoutMode::Vertical, 16.0, 24.0);
        n.layout = hug();
    });
    let mut target = root;
    for s in 0..sections {
        let section = t.add(NodeKind::Frame, root, format!("Section {s}"), |n| {
            n.auto_layout = auto_layout(LayoutMode::Vertical, 8.0, 12.0);
            n.layout = hug();
        });
        for r in 0..rows {
            let row = t.add(NodeKind::Frame, section, format!("Row {r}"), |n| {
                n.auto_layout = auto_layout(LayoutMode::Horizontal, 4.0, 8.0);
                n.layout = hug();
            });
            for l in 0..leaves {
                let (w, h) = (rng.range(8, 40) as f64, rng.range(8, 40) as f64);
                let id = t.add(NodeKind::Rectangle, row, format!("Leaf {l}"), |n| rect(n, &mut rng, 0.0, 0.0, w, h));
                if (s, r, l) == (sections / 2, rows / 2, leaves / 2) {
                    target = id;
                }
            }
        }
    }
    Fixture { doc: t.into_doc(), page, targets: vec![target] }
}

/// One frame (free placement) holding `n` rectangles. Targets: every child, in order.
pub fn big_frame(n: usize) -> Fixture {
    let mut rng = Rng::new(8);
    let mut t = Tree::new();
    let page = t.page;
    let frame = t.add(NodeKind::Frame, page, "Board".into(), |f| {
        f.size = Size::new(6000.0, 6000.0);
        f.clips_content = true;
    });
    let targets = (0..n)
        .map(|i| {
            let (x, y) = ((i % 100) as f64 * 60.0, (i / 100) as f64 * 60.0);
            t.add(NodeKind::Rectangle, frame, format!("Rect {i}"), |r| rect(r, &mut rng, x, y, 48.0, 48.0))
        })
        .collect();
    Fixture { doc: t.into_doc(), page, targets }
}

/// Grid pitch and columns of [`flat_rects`].
pub const FLAT_PITCH: f64 = 50.0;
pub const FLAT_COLUMNS: usize = 316;

/// `n` rectangles directly on the page, in a grid of [`FLAT_COLUMNS`] columns: 40 px squares at
/// a [`FLAT_PITCH`] pitch. Targets: every rectangle, in order.
pub fn flat_rects(n: usize) -> Fixture {
    let mut rng = Rng::new(100);
    let mut t = Tree::new();
    let page = t.page;
    let targets = (0..n)
        .map(|i| {
            let (x, y) = ((i % FLAT_COLUMNS) as f64 * FLAT_PITCH, (i / FLAT_COLUMNS) as f64 * FLAT_PITCH);
            t.add(NodeKind::Rectangle, page, format!("Rect {i}"), |r| rect(r, &mut rng, x, y, 40.0, 40.0))
        })
        .collect();
    Fixture { doc: t.into_doc(), page, targets }
}

/// One auto-height text layer, 600 px wide, holding `chars` characters of prose. Target: it.
pub fn long_text(chars: usize) -> Fixture {
    let mut rng = Rng::new(5);
    let mut t = Tree::new();
    let page = t.page;
    let text = TextData { characters: prose(&mut rng, chars), resize: TextResize::AutoHeight, ..Default::default() };
    let id = t.add(NodeKind::Text, page, "Article".into(), |n| {
        n.size = Size::new(600.0, 100.0);
        n.text = Some(text);
    });
    let mut f = Fixture { doc: t.into_doc(), page, targets: vec![id] };
    // The fixture transaction stores the box as given; measure it like an edit would.
    let measured = vangogh_render::measure_text(f.doc.get(id).unwrap().text.as_ref().unwrap(), 600.0);
    f.doc
        .apply(Transaction::new(vec![Op::set(id, "size", Size::new(600.0, measured.1))], Actor::System, "measure"))
        .expect("measured size is valid");
    f
}

/// Nodes per screen of [`design`].
pub const SCREEN_NODES: usize = 39;

/// A realistic file: phone screens (clipped frames) side by side, each with an auto-layout
/// header (title + three icons) and a list of eight cards (avatar, name, a line of prose); fills,
/// strokes and corner radii throughout. About `nodes` nodes ([`SCREEN_NODES`] per screen).
pub fn design(nodes: usize) -> Fixture {
    let mut rng = Rng::new(14);
    let mut t = Tree::new();
    let page = t.page;
    let text = |chars: String, size: f64| TextData { characters: chars, font_size: size, ..Default::default() };
    for s in 0..nodes.div_ceil(SCREEN_NODES) {
        let screen = t.add(NodeKind::Frame, page, format!("Screen {s}"), |n| {
            n.transform = Affine::translate((s % 50) as f64 * 440.0, (s / 50) as f64 * 900.0);
            n.size = Size::new(390.0, 844.0);
            n.clips_content = true;
            n.fills = vec![Paint::solid(Color::WHITE)];
        });
        let header = t.add(NodeKind::Frame, screen, "Header".into(), |n| {
            n.size = Size::new(390.0, 56.0);
            n.auto_layout = auto_layout(LayoutMode::Horizontal, 8.0, 16.0);
        });
        let title = text(format!("Screen {s}"), 20.0);
        t.add(NodeKind::Text, header, "Title".into(), |n| n.text = Some(title));
        for i in 0..3 {
            t.add(NodeKind::Rectangle, header, format!("Icon {i}"), |n| {
                rect(n, &mut rng, 0.0, 0.0, 24.0, 24.0);
                n.corner_radius = 4.0;
            });
        }
        let list = t.add(NodeKind::Frame, screen, "List".into(), |n| {
            n.transform = Affine::translate(0.0, 64.0);
            n.size = Size::new(390.0, 760.0);
            n.auto_layout = auto_layout(LayoutMode::Vertical, 8.0, 16.0);
        });
        for c in 0..8 {
            let card = t.add(NodeKind::Frame, list, format!("Card {c}"), |n| {
                n.size = Size::new(358.0, 80.0);
                n.auto_layout = auto_layout(LayoutMode::Horizontal, 12.0, 12.0);
                n.fills = vec![Paint::solid(Color::from_hex("#F4F4F5").unwrap())];
                n.strokes = vec![Paint::solid(Color::from_hex("#E4E4E7").unwrap())];
                n.stroke_weight = 1.0;
                n.corner_radius = 12.0;
            });
            t.add(NodeKind::Ellipse, card, "Avatar".into(), |n| rect(n, &mut rng, 0.0, 0.0, 40.0, 40.0));
            let name = text(format!("Person {}", rng.range(0, 10_000)), 16.0);
            t.add(NodeKind::Text, card, "Name".into(), |n| n.text = Some(name));
            let len = rng.range(40, 120) as usize;
            let body = text(prose(&mut rng, len), 14.0);
            t.add(NodeKind::Text, card, "Body".into(), |n| n.text = Some(body));
        }
    }
    Fixture { doc: t.into_doc(), page, targets: vec![] }
}

/// A themed file: Primitives (one mode, [`VAR_PRIMITIVES`] colours) ← Theme (Light / Dark,
/// [`VAR_SEMANTIC`] colours aliasing a primitive in each mode), and `bindings` rectangles in
/// screens of 100, each with its fill bound to one semantic colour (round robin), screens
/// alternating Light and Dark. Targets: the semantic variables, then the Light and Dark modes.
pub fn themed(bindings: usize) -> Fixture {
    use vangogh_schema::{
        CollectionData, VariableAlias, VariableData, VariableMode, VariableScope, VariableType, VariableValue,
    };
    let mut rng = Rng::new(29);
    let mut t = Tree::new();
    let page = t.page;
    let id = |t: &mut Tree| {
        let id = NodeId::new(FIXTURE_SESSION, t.next);
        t.next += 1;
        id
    };
    let defs = Node::new(
        id(&mut t),
        NodeKind::Definitions,
        Some(vangogh_schema::ROOT_ID),
        t.doc.index_for_append(vangogh_schema::ROOT_ID),
        "Definitions",
    );
    let collection = |id: NodeId, name: &str, modes: Vec<VariableMode>| {
        let mut c = Node::new(id, NodeKind::VariableCollection, Some(defs.id), FractionalIndex::first(), name);
        c.variable_collection =
            Some(Box::new(CollectionData { default_mode_id: modes[0].mode_id, modes, hidden_from_publishing: false }));
        c
    };
    let variable = |id: NodeId, col: NodeId, name: String, values: Vec<(NodeId, VariableValue)>| {
        let mut v = Node::new(id, NodeKind::Variable, Some(col), FractionalIndex::first(), name);
        v.variable = Some(Box::new(VariableData {
            resolved_type: VariableType::Color,
            values_by_mode: values.into_iter().collect(),
            description: String::new(),
            scopes: vec![VariableScope::AllScopes],
            code_syntax: Default::default(),
            hidden_from_publishing: false,
        }));
        v
    };
    let (value, light, dark) = (id(&mut t), id(&mut t), id(&mut t));
    let prim = collection(id(&mut t), "Primitives", vec![VariableMode { mode_id: value, name: "Value".into() }]);
    let theme = collection(
        id(&mut t),
        "Theme",
        vec![
            VariableMode { mode_id: light, name: "Light".into() },
            VariableMode { mode_id: dark, name: "Dark".into() },
        ],
    );
    let mut ops = vec![Op::create(defs.clone()), Op::create(prim.clone()), Op::create(theme.clone())];
    let primitives: Vec<NodeId> = (0..VAR_PRIMITIVES)
        .map(|i| {
            let v = variable(
                id(&mut t),
                prim.id,
                format!("palette/{i}"),
                vec![(value, VariableValue::Color(color(&mut rng)))],
            );
            let vid = v.id;
            ops.push(Op::create(v));
            vid
        })
        .collect();
    let semantic: Vec<NodeId> = (0..VAR_SEMANTIC)
        .map(|i| {
            let alias = |k: usize| VariableValue::Alias(VariableAlias::to(primitives[k % VAR_PRIMITIVES]));
            let v = variable(id(&mut t), theme.id, format!("color/{i}"), vec![(light, alias(i)), (dark, alias(i + 7))]);
            let vid = v.id;
            ops.push(Op::create(v));
            vid
        })
        .collect();
    // Sibling order among definitions doesn't matter to the bench; give them distinct indexes.
    let mut k = 0;
    for op in &mut ops[1..] {
        if let Op::Create { node } = op {
            k += 1;
            std::sync::Arc::make_mut(node).index = FractionalIndex::n_between(None, None, k).pop().unwrap();
        }
    }
    t.doc.apply(Transaction::new(ops, Actor::System, "fixture variables")).expect("fixture variables are valid");
    for s in 0..bindings.div_ceil(100) {
        let mode = if s % 2 == 0 { light } else { dark };
        let screen = t.add(NodeKind::Frame, page, format!("Screen {s}"), |n| {
            n.transform = Affine::translate((s % 20) as f64 * 1100.0, (s / 20) as f64 * 1100.0);
            n.size = Size::new(1000.0, 1000.0);
            n.explicit_variable_modes = Some([(theme.id, mode)].into());
        });
        for i in 0..100.min(bindings - s * 100) {
            let var = semantic[(s * 100 + i) % VAR_SEMANTIC];
            let (x, y) = ((i % 10) as f64 * 100.0, (i / 10) as f64 * 100.0);
            t.add(NodeKind::Rectangle, screen, format!("Swatch {i}"), |n| {
                rect(n, &mut rng, x, y, 80.0, 80.0);
                n.bound_variables = Some([("fills.0.color".to_string(), var)].into());
            });
        }
    }
    let mut targets = semantic;
    targets.extend([light, dark]);
    let mut f = Fixture { doc: t.into_doc(), page, targets };
    // The fixture stores the rectangles' own colours; resolving them is a normalization.
    f.doc.normalize().expect("the bound values resolve");
    f
}

/// A component library in use: a main `Button` (a background, an auto-width label, an icon)
/// and `instances` instances of it in rows of 50, each with its label overridden ("Item N").
/// Targets: the main's background, then its label.
pub fn components(instances: usize) -> Fixture {
    use vangogh_schema::{InstanceData, TextData, override_key};
    let mut rng = Rng::new(41);
    let mut t = Tree::new();
    let page = t.page;
    let main = t.add(NodeKind::Component, page, "Button".into(), |n| {
        n.transform = Affine::translate(0.0, -100.0);
        n.size = Size::new(120.0, 40.0);
        n.fills = vec![Paint::solid(color(&mut rng))];
        n.corner_radius = 8.0;
        n.component = Some(Default::default());
    });
    let bg = t.add(NodeKind::Rectangle, main, "Bg".into(), |n| rect(n, &mut rng, 0.0, 0.0, 120.0, 40.0));
    let label = t.add(NodeKind::Text, main, "Label".into(), |n| {
        n.transform = Affine::translate(36.0, 12.0);
        n.text = Some(TextData { characters: "Button".into(), font_size: 14.0, ..Default::default() });
        n.size = Size::new(50.0, 17.0);
    });
    t.add(NodeKind::Ellipse, main, "Icon".into(), |n| rect(n, &mut rng, 12.0, 12.0, 16.0, 16.0));
    let mut doc = t.into_doc();
    let mut ops = vec![];
    let mut insts = vec![];
    for k in 0..instances {
        let id = NodeId::new(FIXTURE_SESSION, 100 + k as u32);
        let mut i = Node::new(id, NodeKind::Instance, Some(page), FractionalIndex::first(), "Button");
        i.transform = Affine::translate((k % 50) as f64 * 140.0, (k / 50) as f64 * 60.0);
        i.instance = Some(Box::new(InstanceData {
            component_id: main,
            component_properties: Default::default(),
            overrides: [(override_key(&[label]), vec!["text.characters".to_string()])].into(),
            is_exposed_instance: false,
        }));
        insts.push(id);
        ops.push(Op::create(i));
    }
    let indexes = FractionalIndex::n_between(Some(&doc.get(main).unwrap().index), None, instances);
    for (op, index) in ops.iter_mut().zip(indexes) {
        if let Op::Create { node } = op {
            std::sync::Arc::make_mut(node).index = index;
        }
    }
    doc.apply(Transaction::new(ops, Actor::System, "fixture instances")).expect("instances are valid");
    // Each instance's own label.
    let mut ops = vec![];
    for (k, i) in insts.iter().enumerate() {
        let copy = doc.children(*i).iter().copied().find(|c| doc.get(*c).unwrap().text.is_some()).unwrap();
        ops.push(Op::set(copy, "text.characters", format!("Item {k}")));
    }
    doc.apply(Transaction::new(ops, Actor::System, "fixture overrides")).expect("overrides are valid");
    Fixture { doc, page, targets: vec![bg, label] }
}

/// A main component (Button) placed in another (Card) and `instances` instances of Card: an edit
/// of Button reaches every Card through the Button inside it. `targets`: Button's background.
pub fn nested_components(instances: usize) -> Fixture {
    use vangogh_schema::InstanceData;
    let mut rng = Rng::new(43);
    let mut t = Tree::new();
    let page = t.page;
    let button = t.add(NodeKind::Component, page, "Button".into(), |n| {
        n.transform = Affine::translate(0.0, -200.0);
        n.size = Size::new(120.0, 40.0);
        n.component = Some(Default::default());
    });
    let bg = t.add(NodeKind::Rectangle, button, "Bg".into(), |n| rect(n, &mut rng, 0.0, 0.0, 120.0, 40.0));
    t.add(NodeKind::Ellipse, button, "Icon".into(), |n| rect(n, &mut rng, 12.0, 12.0, 16.0, 16.0));
    let card = t.add(NodeKind::Component, page, "Card".into(), |n| {
        n.transform = Affine::translate(200.0, -200.0);
        n.size = Size::new(160.0, 80.0);
        n.component = Some(Default::default());
    });
    t.add(NodeKind::Rectangle, card, "Surface".into(), |n| rect(n, &mut rng, 0.0, 0.0, 160.0, 80.0));
    let mut doc = t.into_doc();
    let instance = |id: NodeId, parent: NodeId, main: NodeId, name: &str| {
        let mut i = Node::new(id, NodeKind::Instance, Some(parent), FractionalIndex::first(), name);
        i.instance = Some(Box::new(InstanceData {
            component_id: main,
            component_properties: Default::default(),
            overrides: Default::default(),
            is_exposed_instance: false,
        }));
        i
    };
    let mut inner = instance(NodeId::new(FIXTURE_SESSION, 99), card, button, "Button");
    inner.transform = Affine::translate(20.0, 20.0);
    inner.index = doc.index_for_append(card);
    doc.apply(Transaction::new(vec![Op::create(inner)], Actor::System, "fixture nesting"))
        .expect("the nesting is valid");
    let indexes = FractionalIndex::n_between(Some(&doc.get(card).unwrap().index), None, instances);
    let ops = indexes
        .into_iter()
        .enumerate()
        .map(|(k, index)| {
            let mut i = instance(NodeId::new(FIXTURE_SESSION, 100 + k as u32), page, card, "Card");
            i.transform = Affine::translate((k % 50) as f64 * 180.0, (k / 50) as f64 * 100.0);
            i.index = index;
            Op::create(i)
        })
        .collect();
    doc.apply(Transaction::new(ops, Actor::System, "fixture instances")).expect("instances are valid");
    Fixture { doc, page, targets: vec![bg] }
}

/// Primitive and semantic colours of [`themed`].
pub const VAR_PRIMITIVES: usize = 64;
pub const VAR_SEMANTIC: usize = 48;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixtures_are_deterministic() {
        let a = design(2 * SCREEN_NODES);
        let b = design(2 * SCREEN_NODES);
        assert_eq!(a.doc.document(), b.doc.document());
        assert_eq!(a.node_count(), 2 * SCREEN_NODES + 2, "screens plus the document and its page");
    }

    #[test]
    fn prose_has_the_requested_length() {
        assert_eq!(prose(&mut Rng::new(1), 5000).len(), 5000);
    }

    #[test]
    fn nested_auto_layout_targets_a_leaf_inside_the_chain() {
        let f = nested_auto_layout(2, 3, 4);
        assert_eq!(f.node_count(), 2 + 1 + 2 + 6 + 24);
        let leaf = f.doc.get(f.targets[0]).unwrap();
        assert_eq!(leaf.kind, NodeKind::Rectangle);
        assert_eq!(f.doc.ancestors(f.targets[0]).count(), 5, "row, section, root, page, document");
    }
}
