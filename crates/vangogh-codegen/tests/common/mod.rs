//! Representative fixtures shared by the golden, fidelity and property tests.
#![allow(dead_code, clippy::too_many_arguments)]

use std::collections::BTreeMap;

use vangogh_codegen::{IrRole, Prop, Provider, Side, stored_style};
use vangogh_layout::{
    Align, AutoLayout, Axes, Constraint, Gap, GridLine, GridPlacement, GridTracks, LayoutMode, LayoutStyle, MainAlign,
    Sides, Sizing, Track,
};
use vangogh_schema::*;

/// A provider backed by maps keyed by node id.
#[derive(Default)]
pub struct MapProvider {
    pub layouts: BTreeMap<NodeId, LayoutStyle>,
    pub measures: BTreeMap<NodeId, vangogh_layout::Measure>,
}

impl MapProvider {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Provider for MapProvider {
    fn layout(&self, node: &Node) -> Option<LayoutStyle> {
        self.layouts.get(&node.id).cloned()
    }
    fn measure(&self, node: &Node) -> Option<vangogh_layout::Measure> {
        self.measures.get(&node.id).cloned()
    }
}

pub struct Fixture {
    pub name: &'static str,
    pub doc: Document,
    pub root: NodeId,
    pub provider: MapProvider,
}

/// Builds a valid document directly from schema nodes.
pub struct B {
    pub doc: Document,
    pub provider: MapProvider,
    next: u32,
    last: std::collections::BTreeMap<NodeId, FractionalIndex>,
}

pub const PAGE: NodeId = NodeId::new(0, 1);

pub fn hex(s: &str) -> Color {
    Color::from_hex(s).unwrap()
}

impl B {
    pub fn new() -> B {
        B { doc: Document::new_with_page("Page 1"), provider: MapProvider::new(), next: 1, last: Default::default() }
    }

    pub fn add(&mut self, parent: NodeId, kind: NodeKind, name: &str, x: f64, y: f64, w: f64, h: f64) -> NodeId {
        let id = NodeId::new(1, self.next);
        self.next += 1;
        let index = match self.last.get(&parent) {
            Some(prev) => FractionalIndex::after(prev),
            None => FractionalIndex::first(),
        };
        self.last.insert(parent, index.clone());
        let mut n = Node::new(id, kind, Some(parent), index, name);
        n.transform = Affine::translate(x, y);
        n.size = Size::new(w, h);
        self.doc.nodes.insert(id, n.into());
        id
    }

    pub fn set(&mut self, id: NodeId, f: impl FnOnce(&mut Node)) -> NodeId {
        f(std::sync::Arc::make_mut(self.doc.nodes.get_mut(&id).unwrap()));
        id
    }

    pub fn frame(&mut self, parent: NodeId, name: &str, x: f64, y: f64, w: f64, h: f64, fill: Option<&str>) -> NodeId {
        let id = self.add(parent, NodeKind::Frame, name, x, y, w, h);
        if let Some(f) = fill {
            self.set(id, |n| n.fills = vec![Paint::solid(hex(f))]);
        }
        id
    }

    pub fn rect(&mut self, parent: NodeId, name: &str, x: f64, y: f64, w: f64, h: f64, fill: &str) -> NodeId {
        let id = self.add(parent, NodeKind::Rectangle, name, x, y, w, h);
        self.set(id, |n| n.fills = vec![Paint::solid(hex(fill))])
    }

    pub fn text(
        &mut self,
        parent: NodeId,
        chars: &str,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        size: f64,
        weight: u16,
        color: &str,
    ) -> NodeId {
        let id = self.add(parent, NodeKind::Text, chars, x, y, w, h);
        self.set(id, |n| {
            n.fills = vec![Paint::solid(hex(color))];
            let t = n.text.as_mut().unwrap();
            t.characters = chars.into();
            t.font_size = size;
            t.font_weight = weight;
        })
    }

    /// Edit `id`'s layout style (starting from what was set before, else its stored style).
    pub fn layout(&mut self, id: NodeId, f: impl FnOnce(&mut LayoutStyle)) {
        let mut s = self.provider.layouts.remove(&id).unwrap_or_else(|| stored_style(&self.doc.nodes[&id]));
        f(&mut s);
        self.provider.layouts.insert(id, s);
    }

    /// Make `id` an auto-layout container.
    pub fn stack(&mut self, id: NodeId, al: AutoLayout, sizing: Axes<Sizing>) {
        self.layout(id, |s| {
            s.layout = Some(al);
            s.sizing = sizing;
        });
    }

    pub fn sizing(&mut self, id: NodeId, sizing: Axes<Sizing>) {
        let prev = self.provider.layouts.remove(&id);
        let mut s = prev.unwrap_or_else(|| stored_style(&self.doc.nodes[&id]));
        s.sizing = sizing;
        self.provider.layouts.insert(id, s);
    }

    /// Bind `prop` of `id` to the variable `name` (made on first use, holding the current value),
    /// in the document's "Tokens" collection.
    pub fn token(&mut self, id: NodeId, prop: Prop, name: &str) {
        let n = &self.doc.nodes[&id];
        let al = self.provider.layouts.get(&id).and_then(|s| s.layout.clone());
        let value = match prop {
            Prop::Fill(i) => VariableValue::Color(n.fills[i].representative_color()),
            Prop::Stroke(i) => VariableValue::Color(n.strokes[i].representative_color()),
            Prop::EffectColor(i) => match &n.effects.as_ref().unwrap()[i] {
                Effect::DropShadow { color, .. } | Effect::InnerShadow { color, .. } => VariableValue::Color(*color),
                _ => panic!("{name}: not a shadow"),
            },
            Prop::CornerRadius => VariableValue::Float(n.corner_radius),
            Prop::FontSize => VariableValue::Float(n.text.as_ref().unwrap().font_size),
            Prop::Gap => match al.unwrap().gap {
                Gap::Fixed(g) => VariableValue::Float(g),
                Gap::Auto => panic!("{name}: auto gap"),
            },
            Prop::Padding(s) => {
                let p = al.unwrap().padding;
                VariableValue::Float(match s {
                    Side::Top => p.top,
                    Side::Right => p.right,
                    Side::Bottom => p.bottom,
                    Side::Left => p.left,
                })
            }
            other => panic!("{name}: no fixture value for {other:?}"),
        };
        let var = self.variable(name, value);
        let path = prop.path();
        self.set(id, |n| {
            n.bound_variables.get_or_insert_default().insert(path, var);
        });
    }

    /// The variable `name` (a new one holds `value` in the Tokens collection's one mode).
    pub fn variable(&mut self, name: &str, value: VariableValue) -> NodeId {
        if let Some(v) = self.doc.nodes.values().find(|n| n.kind == NodeKind::Variable && n.name == name) {
            return v.id;
        }
        let defs = NodeId::new(9, 1);
        let col = NodeId::new(9, 2);
        let mode = NodeId::new(9, 3);
        if !self.doc.nodes.contains_key(&defs) {
            let after_page = FractionalIndex::after(&self.doc.nodes[&PAGE].index);
            let mut d = Node::new(defs, NodeKind::Definitions, Some(ROOT_ID), after_page, "Definitions");
            d.size = Size::new(0.0, 0.0);
            self.doc.nodes.insert(defs, d.into());
            let mut c = Node::new(col, NodeKind::VariableCollection, Some(defs), FractionalIndex::first(), "Tokens");
            c.variable_collection = Some(Box::new(CollectionData {
                modes: vec![VariableMode { mode_id: mode, name: "Value".into() }],
                default_mode_id: mode,
                hidden_from_publishing: false,
            }));
            self.doc.nodes.insert(col, c.into());
            self.last.insert(col, FractionalIndex::first());
        }
        let id = NodeId::new(9, 10 + self.doc.nodes.values().filter(|n| n.kind == NodeKind::Variable).count() as u32);
        let index = FractionalIndex::after(&self.last[&col]);
        self.last.insert(col, index.clone());
        let mut v = Node::new(id, NodeKind::Variable, Some(col), index, name);
        let resolved_type = match value {
            VariableValue::Color(_) => VariableType::Color,
            _ => VariableType::Float,
        };
        v.variable = Some(Box::new(VariableData {
            resolved_type,
            values_by_mode: [(mode, value)].into(),
            description: String::new(),
            scopes: vec![VariableScope::AllScopes],
            code_syntax: CodeSyntax::default(),
            hidden_from_publishing: false,
        }));
        self.doc.nodes.insert(id, v.into());
        id
    }

    /// The layer's semantics (an image's label is its alt text).
    pub fn semantics(&mut self, id: NodeId, role: Option<IrRole>, label: Option<&str>, level: Option<u8>) {
        let role = role.map(|r| match r {
            IrRole::Button => Role::Button,
            IrRole::Link => Role::Link,
            IrRole::Heading => Role::Heading,
            IrRole::Image => Role::Image,
            IrRole::TextField => Role::TextField,
            IrRole::List => Role::List,
            IrRole::ListItem => Role::ListItem,
            IrRole::Navigation => Role::Navigation,
            IrRole::Header => Role::Header,
            IrRole::Footer => Role::Footer,
            IrRole::Main => Role::Main,
            IrRole::Section => Role::Section,
            IrRole::Checkbox => Role::Checkbox,
            IrRole::Radio => Role::Radio,
            IrRole::Switch => Role::Switch,
            IrRole::Tab => Role::Tab,
            IrRole::MenuItem => Role::MenuItem,
            IrRole::Slider => Role::Slider,
            IrRole::Dialog => Role::Dialog,
            IrRole::Presentation => Role::Presentation,
        });
        let image = role == Some(Role::Image);
        let text = label.map(String::from);
        let s = Semantics {
            role,
            level,
            label: if image { None } else { text.clone() },
            alt: if image { text } else { None },
            ..Semantics::default()
        };
        self.set(id, |n| n.semantics = Some(Box::new(s)));
    }

    pub fn finish(self, name: &'static str, root: NodeId) -> Fixture {
        vangogh_doc::Doc::from_document(self.doc.clone()).unwrap_or_else(|e| panic!("{name}: invalid fixture: {e:?}"));
        Fixture { name, doc: self.doc, root, provider: self.provider }
    }
}

fn screen(b: &mut B, name: &str, w: f64, h: f64, fill: &str) -> NodeId {
    let s = b.frame(PAGE, name, 100.0, 200.0, w, h, Some(fill));
    b.set(s, |n| {
        n.screen = Some(ScreenMeta {
            device: Device::Phone,
            preset_id: Some("iphone-16".into()),
            variant_of: None,
            route: None,
        });
        n.clips_content = true;
    })
}

/// The login screen of the AI/CLI demo: phone screen, heading, subtitle, two rounded fields with
/// placeholders, a blue button. Stored geometry only (no auto layout), as documents are today.
pub fn login() -> Fixture {
    let mut b = B::new();
    let s = screen(&mut b, "Login", 393.0, 852.0, "#FFFFFF");
    b.text(s, "Welcome back", 24.0, 96.0, 185.0, 34.0, 28.0, 600, "#111111");
    b.text(s, "Sign in to continue to vanGogh", 24.0, 138.0, 213.0, 20.0, 16.0, 400, "#6B6B6B");
    for (i, (name, placeholder)) in
        [("Email field", "you@example.com"), ("Password field", "Password")].iter().enumerate()
    {
        let y = 190.0 + i as f64 * 64.0;
        let f = b.frame(s, name, 24.0, y, 345.0, 48.0, Some("#F5F5F7"));
        b.set(f, |n| {
            n.corner_radius = 10.0;
            n.strokes = vec![Paint::solid(hex("#E0E0E5"))];
            n.stroke_weight = 1.0;
        });
        b.text(f, placeholder, 16.0, 14.0, 140.0, 20.0, 16.0, 400, "#9A9AA0");
    }
    let btn = b.frame(s, "Sign in button", 24.0, 334.0, 345.0, 48.0, Some("#1473E6"));
    b.set(btn, |n| n.corner_radius = 12.0);
    let label = b.text(btn, "Sign in", 145.0, 14.0, 55.0, 20.0, 16.0, 600, "#FFFFFF");
    b.set(label, |n| n.text.as_mut().unwrap().align = TextAlign::Center);
    b.finish("login", s)
}

fn al(mode: LayoutMode) -> AutoLayout {
    AutoLayout { mode, gap: Gap::Fixed(0.0), ..AutoLayout::default() }
}

pub fn card() -> Fixture {
    let mut b = B::new();
    let card = b.frame(PAGE, "Product card", 40.0, 40.0, 320.0, 400.0, Some("#FFFFFF"));
    b.set(card, |n| {
        n.corner_radius = 16.0;
        n.effects = Some(vec![Effect::DropShadow {
            color: Color::rgba(0.0, 0.0, 0.0, 0.12),
            x: 0.0,
            y: 8.0,
            blur: 24.0,
            spread: -4.0,
            visible: true,
            show_shadow_behind_node: None,
        }]);
        n.clips_content = true;
    });
    b.stack(
        card,
        AutoLayout { gap: Gap::Fixed(16.0), padding: Sides::all(24.0), ..al(LayoutMode::Vertical) },
        Axes::new(Sizing::Fixed, Sizing::Hug),
    );
    let hero = b.rect(card, "Hero", 0.0, 0.0, 272.0, 160.0, "#000000");
    b.set(hero, |n| {
        n.corner_radius = 12.0;
        n.fills = vec![Paint::parse_gradient_css("linear-gradient(135deg, #7B61FF 0%, #1473E6 100%)").unwrap()];
    });
    b.sizing(hero, Axes::new(Sizing::Fill, Sizing::Fixed));
    let title = b.text(card, "vanGogh Pro", 0.0, 0.0, 272.0, 30.0, 24.0, 700, "#111111");
    b.set(title, |n| n.text.as_mut().unwrap().resize = TextResize::AutoHeight);
    b.sizing(title, Axes::new(Sizing::Fill, Sizing::Hug));
    b.semantics(title, Some(IrRole::Heading), None, Some(2));
    let body = b.text(
        card,
        "Design with an AI that edits through the same commands you do.",
        0.0,
        0.0,
        272.0,
        40.0,
        14.0,
        400,
        "#555555",
    );
    b.set(body, |n| {
        let t = n.text.as_mut().unwrap();
        t.resize = TextResize::AutoHeight;
        t.line_height = Some(TextLength::Px(20.0));
    });
    b.sizing(body, Axes::new(Sizing::Fill, Sizing::Hug));
    let row = b.frame(card, "Actions", 0.0, 0.0, 272.0, 44.0, None);
    b.stack(
        row,
        AutoLayout { gap: Gap::Fixed(12.0), cross_align: Align::Center, ..al(LayoutMode::Horizontal) },
        Axes::new(Sizing::Fill, Sizing::Hug),
    );
    let price = b.text(row, "$12/mo", 0.0, 0.0, 70.0, 24.0, 20.0, 600, "#111111");
    b.sizing(price, Axes::splat(Sizing::Hug));
    let btn = b.frame(row, "Get started", 0.0, 0.0, 120.0, 44.0, Some("#1473E6"));
    b.set(btn, |n| n.corner_radius = 8.0);
    b.stack(
        btn,
        AutoLayout {
            padding: Sides::symmetric(12.0, 20.0),
            main_align: MainAlign::Center,
            cross_align: Align::Center,
            ..al(LayoutMode::Horizontal)
        },
        Axes::new(Sizing::Fill, Sizing::Hug),
    );
    b.semantics(btn, Some(IrRole::Button), None, None);
    let l = b.text(btn, "Get started", 0.0, 0.0, 86.0, 20.0, 15.0, 600, "#FFFFFF");
    b.sizing(l, Axes::splat(Sizing::Hug));
    b.finish("card", card)
}

pub fn nested() -> Fixture {
    let mut b = B::new();
    let root = b.frame(PAGE, "Dashboard", 0.0, 0.0, 393.0, 600.0, Some("#F7F7F8"));
    b.stack(
        root,
        AutoLayout { gap: Gap::Fixed(12.0), padding: Sides::all(16.0), ..al(LayoutMode::Vertical) },
        Axes::splat(Sizing::Fixed),
    );
    // Header: space-between.
    let header = b.frame(root, "Header", 0.0, 0.0, 361.0, 40.0, None);
    b.stack(
        header,
        AutoLayout { gap: Gap::Auto, cross_align: Align::Center, ..al(LayoutMode::Horizontal) },
        Axes::new(Sizing::Fill, Sizing::Fixed),
    );
    b.rect(header, "Logo", 0.0, 0.0, 32.0, 32.0, "#1473E6");
    let t = b.text(header, "Overview", 0.0, 0.0, 80.0, 24.0, 18.0, 600, "#111111");
    b.sizing(t, Axes::splat(Sizing::Hug));
    let av = b.add(header, NodeKind::Ellipse, "Avatar", 0.0, 0.0, 32.0, 32.0);
    b.set(av, |n| n.fills = vec![Paint::solid(hex("#F5A623"))]);
    // Stats: two Fill items and a fixed one.
    let stats = b.frame(root, "Stats", 0.0, 0.0, 361.0, 80.0, None);
    b.stack(
        stats,
        AutoLayout { gap: Gap::Fixed(8.0), ..al(LayoutMode::Horizontal) },
        Axes::new(Sizing::Fill, Sizing::Hug),
    );
    for (i, name) in ["Revenue", "Users"].iter().enumerate() {
        let c = b.frame(stats, name, 0.0, 0.0, 100.0, 80.0, Some(if i == 0 { "#FFFFFF" } else { "#EEF4FF" }));
        b.set(c, |n| n.corner_radius = 12.0);
        b.sizing(c, Axes::new(Sizing::Fill, Sizing::Fixed));
    }
    let fixed = b.frame(stats, "More", 0.0, 0.0, 100.0, 80.0, Some("#FFFFFF"));
    b.set(fixed, |n| n.corner_radius = 12.0);
    b.layout(fixed, |s| s.sizing = Axes::new(Sizing::Fixed, Sizing::Fill));
    // A badge pinned to the top-right corner of the stats row (absolute in an auto layout).
    let badge = b.add(stats, NodeKind::Ellipse, "Badge", 345.0, -6.0, 12.0, 12.0);
    b.set(badge, |n| n.fills = vec![Paint::solid(hex("#D7373F"))]);
    b.layout(badge, |s| {
        s.absolute = true;
        s.constraints = Axes::new(Constraint::Max, Constraint::Min);
    });
    // Tags: wrapping row.
    let tags = b.frame(root, "Tags", 0.0, 0.0, 361.0, 60.0, None);
    b.stack(
        tags,
        AutoLayout { wrap: true, gap: Gap::Fixed(8.0), cross_gap: 8.0, ..al(LayoutMode::Horizontal) },
        Axes::new(Sizing::Fill, Sizing::Hug),
    );
    for (i, w) in [90.0, 120.0, 70.0, 110.0, 100.0].iter().enumerate() {
        let tag = b.frame(tags, &format!("Tag {}", i + 1), 0.0, 0.0, *w, 28.0, Some("#E8E8ED"));
        b.set(tag, |n| n.corner_radius = 14.0);
    }
    // Footer: centered column with a min width, fills the remaining height.
    let footer = b.frame(root, "Footer", 0.0, 0.0, 200.0, 100.0, Some("#FFFFFF"));
    b.stack(
        footer,
        AutoLayout {
            gap: Gap::Fixed(4.0),
            padding: Sides::symmetric(12.0, 16.0),
            main_align: MainAlign::End,
            cross_align: Align::Center,
            ..al(LayoutMode::Vertical)
        },
        Axes::new(Sizing::Fill, Sizing::Fill),
    );
    b.layout(footer, |s| s.max.x = Some(400.0));
    let a = b.text(footer, "Last sync", 0.0, 0.0, 70.0, 18.0, 13.0, 400, "#6B6B6B");
    b.sizing(a, Axes::splat(Sizing::Hug));
    let c = b.text(footer, "2 minutes ago", 0.0, 0.0, 95.0, 20.0, 15.0, 500, "#111111");
    b.sizing(c, Axes::splat(Sizing::Hug));
    b.finish("nested", root)
}

pub fn grid() -> Fixture {
    let mut b = B::new();
    let g = b.frame(PAGE, "Gallery", 0.0, 0.0, 360.0, 300.0, Some("#FFFFFF"));
    b.stack(
        g,
        AutoLayout {
            padding: Sides::all(16.0),
            grid: GridTracks {
                columns: vec![Track::Fr(1.0), Track::Fr(1.0), Track::Fixed(80.0)],
                rows: vec![Track::Hug, Track::Hug],
                column_gap: 12.0,
                row_gap: 8.0,
            },
            ..al(LayoutMode::Grid)
        },
        Axes::new(Sizing::Fixed, Sizing::Hug),
    );
    for i in 0..6 {
        let c = b.rect(g, &format!("Cell {}", i + 1), 0.0, 0.0, 60.0, 50.0 + (i % 3) as f64 * 10.0, "#DDE6F7");
        b.set(c, |n| n.corner_radius = 6.0);
        match i {
            0 => b.layout(c, |s| {
                s.grid = GridPlacement { column: GridLine { start: None, span: 2 }, row: GridLine::default() };
                s.sizing = Axes::new(Sizing::Fill, Sizing::Fixed);
            }),
            3 => b.layout(c, |s| {
                s.grid = GridPlacement {
                    column: GridLine { start: Some(2), span: 1 },
                    row: GridLine { start: Some(2), span: 1 },
                };
                s.align_self = Some(Align::End);
                s.justify_self = Some(Align::Center);
            }),
            4 => b.sizing(c, Axes::new(Sizing::Fill, Sizing::Fill)),
            _ => {}
        }
    }
    b.finish("grid", g)
}

pub fn text_escapes() -> Fixture {
    let mut b = B::new();
    let f = b.frame(PAGE, "Edge cases", 0.0, 0.0, 360.0, 260.0, Some("#FFFFFF"));
    let lines = [
        "Quotes \"double\" & 'single'",
        "<script>alert('x')</script> & </style>",
        "Emoji 🚀✨ — ünïcödé ✓",
        "Line one\nLine two\n  indented",
        "Backslash \\ $dollar ${x} {braces} */ -- end",
    ];
    let mut first = None;
    for (i, l) in lines.iter().enumerate() {
        let t =
            b.text(f, l, 16.0, 16.0 + i as f64 * 44.0, 320.0, if i == 3 { 60.0 } else { 20.0 }, 14.0, 400, "#111111");
        first.get_or_insert(t);
        if i == 3 {
            b.set(t, |n| {
                let t = n.text.as_mut().unwrap();
                t.resize = TextResize::Fixed;
                t.line_height = Some(TextLength::Px(20.0));
            });
        }
        if i == 2 {
            b.set(t, |n| {
                n.text.as_mut().unwrap().letter_spacing = TextLength::Px(0.5);
                n.text.as_mut().unwrap().align = TextAlign::Right;
            });
        }
    }
    b.semantics(first.unwrap(), None, Some("A \"quoted\" label & more"), None);
    b.finish("text-escapes", f)
}

pub fn tokens() -> Fixture {
    let mut b = B::new();
    let root = b.frame(PAGE, "Settings panel", 0.0, 0.0, 320.0, 200.0, Some("#FAFAFA"));
    b.set(root, |n| n.corner_radius = 12.0);
    b.token(root, Prop::Fill(0), "color/bg/surface");
    b.token(root, Prop::CornerRadius, "radius/lg");
    b.stack(
        root,
        AutoLayout { gap: Gap::Fixed(12.0), padding: Sides::all(16.0), ..al(LayoutMode::Vertical) },
        Axes::new(Sizing::Fixed, Sizing::Hug),
    );
    b.token(root, Prop::Gap, "space/md");
    for side in [Side::Top, Side::Right, Side::Bottom, Side::Left] {
        b.token(root, Prop::Padding(side), "space/lg");
    }
    let t = b.text(root, "Notifications", 0.0, 0.0, 120.0, 22.0, 17.0, 600, "#111111");
    b.sizing(t, Axes::splat(Sizing::Hug));
    b.token(t, Prop::Fill(0), "color/text/primary");
    b.token(t, Prop::FontSize, "font/size/title");
    let btn = b.frame(root, "Save", 0.0, 0.0, 288.0, 44.0, Some("#1473E6"));
    b.set(btn, |n| {
        n.corner_radius = 8.0;
        n.strokes = vec![Paint::solid(hex("#0D5BBF"))];
        n.stroke_weight = 1.0;
        n.effects = Some(vec![Effect::DropShadow {
            color: Color::rgba(0.08, 0.45, 0.9, 0.3),
            x: 0.0,
            y: 2.0,
            blur: 6.0,
            spread: 0.0,
            visible: true,
            show_shadow_behind_node: None,
        }]);
    });
    b.sizing(btn, Axes::new(Sizing::Fill, Sizing::Fixed));
    b.token(btn, Prop::Fill(0), "color/action/primary");
    b.token(btn, Prop::Stroke(0), "color/action/primary-pressed");
    b.token(btn, Prop::EffectColor(0), "shadow/focus");
    b.token(btn, Prop::CornerRadius, "radius/md");
    b.semantics(btn, Some(IrRole::Button), Some("Save settings"), None);
    // An instance of a code-linked component: the Switch set's md variant (checked, labelled).
    let set = b.add(PAGE, NodeKind::ComponentSet, "Switch", 400.0, 0.0, 52.0, 32.0);
    let md = b.add(set, NodeKind::Component, "Size=md", 0.0, 0.0, 52.0, 32.0);
    b.set(md, |n| {
        n.fills = vec![Paint::solid(hex("#34C759"))];
        n.corner_radius = 16.0;
        n.component = Some(Box::default());
    });
    let main_knob = b.add(md, NodeKind::Ellipse, "Knob", 22.0, 2.0, 28.0, 28.0);
    b.set(main_knob, |n| n.fills = vec![Paint::solid(Color::WHITE)]);
    b.set(set, |n| {
        let defs = [
            (
                "Size",
                ComponentPropertyType::Variant,
                Some(ComponentPropertyValue::String("md".into())),
                vec!["md".to_string()],
            ),
            ("Checked#9:20", ComponentPropertyType::Boolean, Some(ComponentPropertyValue::Boolean(false)), vec![]),
            ("Label#9:21", ComponentPropertyType::Text, Some(ComponentPropertyValue::String(String::new())), vec![]),
        ];
        let mut data = ComponentData::default();
        for (key, kind, default_value, variant_options) in defs {
            data.component_property_definitions.insert(
                key.into(),
                ComponentPropertyDefinition {
                    kind,
                    default_value,
                    variant_options,
                    preferred_values: vec![],
                    slot_settings: None,
                },
            );
        }
        n.component = Some(Box::new(data));
        n.semantics = Some(Box::new(Semantics { code_link: Some("@/components/Switch".into()), ..Default::default() }));
    });
    let toggle = b.add(root, NodeKind::Instance, "Toggle", 0.0, 0.0, 52.0, 32.0);
    b.set(toggle, |n| {
        n.fills = vec![Paint::solid(hex("#34C759"))];
        n.corner_radius = 16.0;
        n.instance = Some(Box::new(InstanceData {
            component_id: md,
            component_properties: [
                ("Checked#9:20".to_string(), ComponentPropertyValue::Boolean(true)),
                ("Label#9:21".to_string(), ComponentPropertyValue::String("Email alerts".into())),
            ]
            .into(),
            overrides: Default::default(),
            is_exposed_instance: false,
        }));
    });
    let knob = b.add(toggle, NodeKind::Ellipse, "Knob", 22.0, 2.0, 28.0, 28.0);
    b.set(knob, |n| {
        n.fills = vec![Paint::solid(Color::WHITE)];
        n.instance_source = Some(vec![main_knob]);
    });
    b.finish("tokens", root)
}

pub fn shapes() -> Fixture {
    let mut b = B::new();
    let root = b.frame(PAGE, "Shapes", 0.0, 0.0, 400.0, 300.0, Some("#FFFFFF"));
    let star = b.add(root, NodeKind::Star, "Star", 16.0, 16.0, 48.0, 48.0);
    b.set(star, |n| {
        n.fills = vec![Paint::solid(hex("#F5A623"))];
        n.polygon = Some(PolygonData { point_count: 5, inner_radius: Some(0.5) });
    });
    let tri = b.add(root, NodeKind::Polygon, "Triangle", 80.0, 16.0, 48.0, 40.0);
    b.set(tri, |n| {
        n.fills = vec![Paint::parse_gradient_css("radial-gradient(#FFFFFF, #2D9D78 100%)").unwrap()];
        n.strokes = vec![Paint::solid(hex("#1E6B52"))];
        n.stroke_weight = 2.0;
        n.stroke_style =
            Some(StrokeStyle { align: Some(StrokeAlign::Center), join: StrokeJoin::Round, ..StrokeStyle::default() });
    });
    let line = b.add(root, NodeKind::Line, "Divider", 16.0, 90.0, 368.0, 0.0);
    b.set(line, |n| {
        n.strokes = vec![Paint::solid(hex("#C7C7CC"))];
        n.stroke_weight = 1.0;
        n.stroke_style = Some(StrokeStyle { dashes: vec![4.0, 2.0], ..StrokeStyle::default() });
    });
    let net = VectorNetwork::from_path(
        &vangogh_geometry::path::parse_svg_path("M0 0 L24 0 C30 0 32 10 24 20 L0 20 Z M6 6 L12 6 L12 12 L6 12 Z")
            .unwrap(),
        WindingRule::Evenodd,
    );
    let vec = b.add(root, NodeKind::Vector, "Icon", 150.0, 16.0, 32.0, 20.0);
    b.set(vec, |n| {
        n.vector = Some(net);
        n.fills = vec![Paint::solid(hex("#7B61FF"))];
    });
    let rot = b.rect(root, "Rotated", 220.0, 20.0, 60.0, 30.0, "#D7373F");
    b.set(rot, |n| {
        n.transform = Affine::translate(220.0, 20.0).mul(&Affine::rotate(15f64.to_radians()));
        n.opacity = 0.8;
        n.blend_mode = Some(BlendMode::Multiply);
    });
    let flip = b.rect(root, "Flipped", 360.0, 16.0, 30.0, 40.0, "#2680EB");
    b.set(flip, |n| {
        n.transform = Affine { a: -1.0, b: 0.0, c: 0.0, d: 1.0, e: 390.0, f: 16.0 };
        n.fills = vec![Paint::parse_gradient_css("conic-gradient(from 90deg, #2680EB, #F5A623, #2680EB)").unwrap()];
    });
    let blurred = b.add(root, NodeKind::Ellipse, "Glow", 16.0, 120.0, 80.0, 50.0);
    b.set(blurred, |n| {
        n.fills =
            vec![Paint::solid(hex("#5298ED")), Paint::Solid { color: hex("#FFFFFF"), opacity: 0.4, visible: true }];
        n.effects = Some(vec![Effect::LayerBlur { blur: 8.0, visible: true }]);
    });
    let glass = b.frame(root, "Glass", 110.0, 110.0, 120.0, 70.0, Some("#FFFFFF80"));
    b.set(glass, |n| {
        n.corner_radius = 20.0;
        n.effects = Some(vec![
            Effect::BackgroundBlur { blur: 20.0, visible: true },
            Effect::InnerShadow {
                color: Color::rgba(1.0, 1.0, 1.0, 0.5),
                x: 0.0,
                y: 1.0,
                blur: 0.0,
                spread: 0.0,
                visible: true,
            },
        ]);
        n.strokes = vec![Paint::solid(hex("#FFFFFF"))];
        n.stroke_weight = 2.0;
        n.stroke_style = Some(StrokeStyle { align: Some(StrokeAlign::Outside), ..StrokeStyle::default() });
    });
    let union = b.add(root, NodeKind::BooleanOp, "Union", 250.0, 110.0, 70.0, 50.0);
    b.set(union, |n| n.fills = vec![Paint::solid(hex("#2D9D78"))]);
    b.rect(union, "A", 0.0, 0.0, 50.0, 50.0, "#000000");
    let e = b.add(union, NodeKind::Ellipse, "B", 30.0, 10.0, 40.0, 40.0);
    b.set(e, |n| n.fills = vec![Paint::solid(hex("#000000"))]);
    let hole = b.add(root, NodeKind::BooleanOp, "Ring", 330.0, 110.0, 50.0, 50.0);
    b.set(hole, |n| {
        n.fills = vec![Paint::solid(hex("#1473E6"))];
        n.boolean = Some(BooleanData { op: BooleanOperation::Subtract });
    });
    let o = b.add(hole, NodeKind::Ellipse, "Outer", 0.0, 0.0, 50.0, 50.0);
    b.set(o, |n| n.fills = vec![Paint::solid(hex("#000000"))]);
    let i = b.add(hole, NodeKind::Ellipse, "Inner", 15.0, 15.0, 20.0, 20.0);
    b.set(i, |n| n.fills = vec![Paint::solid(hex("#000000"))]);
    let photo = b.add(root, NodeKind::Rectangle, "Photo", 16.0, 230.0, 96.0, 54.0);
    b.set(photo, |n| {
        n.corner_radius = 8.0;
        n.fills = vec![Paint::image("ab".repeat(32), 1600, 900)];
    });
    b.semantics(photo, Some(IrRole::Image), Some("Team photo"), None);
    // A plain group with a hidden child (skipped).
    let g = b.add(root, NodeKind::Group, "Dots", 16.0, 200.0, 50.0, 10.0);
    b.rect(g, "Dot 1", 0.0, 0.0, 10.0, 10.0, "#111111");
    b.rect(g, "Dot 2", 20.0, 0.0, 10.0, 10.0, "#111111");
    let hidden = b.rect(g, "Dot 3", 40.0, 0.0, 10.0, 10.0, "#111111");
    b.set(hidden, |n| n.visible = false);
    b.finish("shapes", root)
}

/// Children pinned every way (docs/07 constraints), and an absolute child of a stack whose
/// stroke is part of its layout.
pub fn constraints() -> Fixture {
    let mut b = B::new();
    let root = b.frame(PAGE, "Constraints", 0.0, 0.0, 300.0, 200.0, Some("#FFFFFF"));
    let cases = [
        ("Top left", Constraint::Min, Constraint::Min, (10.0, 10.0, 40.0, 20.0)),
        ("Bottom right", Constraint::Max, Constraint::Max, (240.0, 170.0, 50.0, 20.0)),
        ("Centered", Constraint::Center, Constraint::Center, (130.0, 90.0, 40.0, 20.0)),
        ("Stretched", Constraint::MinMax, Constraint::Min, (20.0, 140.0, 260.0, 10.0)),
        ("Scaled", Constraint::Scale, Constraint::Scale, (60.0, 40.0, 60.0, 30.0)),
        ("Bottom band", Constraint::MinMax, Constraint::Max, (0.0, 190.0, 300.0, 10.0)),
    ];
    for (name, cx, cy, (x, y, w, h)) in cases {
        let id = b.rect(root, name, x, y, w, h, "#1473E6");
        b.layout(id, |s| s.constraints = Axes::new(cx, cy));
    }
    let stack = b.frame(root, "Bordered stack", 160.0, 10.0, 120.0, 60.0, Some("#F5F5F7"));
    b.set(stack, |n| {
        n.strokes = vec![Paint::solid(hex("#D7373F"))];
        n.stroke_weight = 4.0;
    });
    b.stack(
        stack,
        AutoLayout {
            gap: Gap::Fixed(4.0),
            padding: Sides::all(6.0),
            strokes_in_layout: true,
            ..al(LayoutMode::Vertical)
        },
        Axes::new(Sizing::Fixed, Sizing::Hug),
    );
    let a = b.rect(stack, "Row 1", 0.0, 0.0, 50.0, 12.0, "#2D9D78");
    b.sizing(a, Axes::new(Sizing::Fill, Sizing::Fixed));
    b.rect(stack, "Row 2", 0.0, 0.0, 30.0, 12.0, "#2D9D78");
    let pin = b.add(stack, NodeKind::Ellipse, "Pin", 100.0, 8.0, 10.0, 10.0);
    b.set(pin, |n| n.fills = vec![Paint::solid(hex("#F5A623"))]);
    b.layout(pin, |s| {
        s.absolute = true;
        s.constraints = Axes::new(Constraint::Max, Constraint::Center);
    });
    b.finish("constraints", root)
}

/// One-line wrapping texts whose stored heights are vanGogh's line boxes (docs/02 D14: the line height,
/// or Auto = 1.2 × the font size, rounded to whole pixels; Geist 16 Auto → 19). Not in [`all`]:
/// the fidelity suite renders it with text sizes unpinned, so line-height drift shows.
pub fn line_boxes() -> Fixture {
    let mut b = B::new();
    let root = b.frame(PAGE, "Line boxes", 0.0, 0.0, 400.0, 260.0, Some("#FFFFFF"));
    // (size, explicit line height, vanGogh's line box: Auto rounds, a set height stays exact)
    let cases = [
        (12.0, None, 14.0),
        (13.0, None, 16.0),
        (16.0, None, 19.0),
        (24.0, None, 29.0),
        (28.0, None, 34.0),
        (15.0, Some(17.5), 17.5),
        (14.0, Some(20.0), 20.0),
    ];
    let mut y = 8.0;
    for (size, lh, line_box) in cases {
        let t = b.text(root, "Hi", 8.0, y, 360.0, line_box, size, 400, "#111111");
        b.set(t, |n| {
            let t = n.text.as_mut().unwrap();
            t.resize = TextResize::AutoHeight;
            t.line_height = lh.map(TextLength::Px);
        });
        y += line_box + 4.0;
    }
    b.finish("line-boxes", root)
}

/// What the canvas draws that plain CSS borders and text can't: dashed and per-side strokes, a
/// dashed photo, styled runs, a list, truncation, a mask and an arrow.
pub fn canvas_features() -> Fixture {
    let mut b = B::new();
    let root = b.frame(PAGE, "Features", 0.0, 0.0, 400.0, 400.0, Some("#FFFFFF"));
    let dashed = b.rect(root, "Dashed", 10.0, 10.0, 100.0, 60.0, "#F3F4F6");
    b.set(dashed, |n| {
        n.corner_radius = 12.0;
        n.strokes = vec![Paint::solid(hex("#2563EB"))];
        n.stroke_weight = 2.0;
        n.stroke_style = Some(StrokeStyle { dashes: vec![6.0, 3.0], ..StrokeStyle::default() });
    });
    let sides = b.frame(root, "Sides", 130.0, 10.0, 100.0, 60.0, Some("#FFFFFF"));
    b.set(sides, |n| {
        n.corner_radius = 8.0;
        n.strokes = vec![Paint::solid(hex("#111827"))];
        n.stroke_weight = 4.0;
        n.stroke_style = Some(StrokeStyle {
            weights: Some(StrokeWeights { top: 0.0, right: 0.0, bottom: 0.0, left: 4.0 }),
            ..StrokeStyle::default()
        });
    });
    b.rect(sides, "Inside", 10.0, 10.0, 20.0, 20.0, "#DBEAFE");
    let photo = b.add(root, NodeKind::Rectangle, "Photo", 250.0, 10.0, 96.0, 54.0);
    b.set(photo, |n| {
        n.fills = vec![Paint::image("cd".repeat(32), 1600, 900)];
        n.strokes = vec![Paint::solid(hex("#111111"))];
        n.stroke_weight = 1.0;
        n.stroke_style = Some(StrokeStyle { dashes: vec![2.0, 2.0], ..StrokeStyle::default() });
    });
    b.semantics(photo, Some(IrRole::Image), Some("Team photo"), None);
    let rich = b.text(root, "Bold italic under", 10.0, 90.0, 200.0, 20.0, 14.0, 400, "#111111");
    b.set(rich, |n| {
        let t = n.text.as_mut().unwrap();
        t.resize = TextResize::AutoHeight;
        t.runs = vec![
            TextRun { start: 0, end: 4, style: TextStyle { font_weight: Some(700), ..TextStyle::default() } },
            TextRun { start: 5, end: 11, style: TextStyle { italic: Some(true), ..TextStyle::default() } },
            TextRun {
                start: 12,
                end: 17,
                style: TextStyle { decoration: Some(TextDecoration::Underline), ..TextStyle::default() },
            },
        ];
    });
    let list = b.text(root, "One\nTwo", 10.0, 120.0, 200.0, 40.0, 14.0, 400, "#111111");
    b.set(list, |n| {
        let t = n.text.as_mut().unwrap();
        t.resize = TextResize::AutoHeight;
        let item = ParagraphStyle { list: Some(ListKind::Ordered), ..ParagraphStyle::default() };
        t.paragraphs = vec![item, item];
    });
    let clamp = b.text(
        root,
        "A sentence long enough to need more than one line here",
        10.0,
        170.0,
        120.0,
        19.0,
        14.0,
        400,
        "#111111",
    );
    b.set(clamp, |n| {
        let t = n.text.as_mut().unwrap();
        t.resize = TextResize::AutoHeight;
        t.truncate = true;
        t.max_lines = Some(1);
    });
    let group = b.add(root, NodeKind::Group, "Masked", 250.0, 90.0, 80.0, 80.0);
    let m = b.add(group, NodeKind::Ellipse, "Shape", 0.0, 0.0, 80.0, 80.0);
    b.set(m, |n| {
        n.fills = vec![Paint::solid(hex("#000000"))];
        n.mask = Some(MaskType::Alpha);
    });
    b.rect(group, "Shown", 0.0, 0.0, 80.0, 80.0, "#F97316");
    let arrow = b.add(root, NodeKind::Line, "Arrow", 10.0, 220.0, 200.0, 0.0);
    b.set(arrow, |n| {
        n.strokes = vec![Paint::solid(hex("#111111"))];
        n.stroke_weight = 2.0;
        n.line = Some(LineData { start_cap: LineCap::None, end_cap: LineCap::Arrow });
    });
    let ring = b.add(root, NodeKind::Ellipse, "Ring", 10.0, 250.0, 60.0, 40.0);
    b.set(ring, |n| {
        n.strokes = vec![Paint::solid(hex("#DC2626"))];
        n.stroke_weight = 2.0;
        n.stroke_style =
            Some(StrokeStyle { align: Some(StrokeAlign::Outside), dashes: vec![4.0, 4.0], ..StrokeStyle::default() });
    });
    let dashed_sides = b.rect(root, "Dashed sides", 100.0, 250.0, 100.0, 60.0, "#FFFFFF");
    b.set(dashed_sides, |n| {
        n.corner_radius = 10.0;
        n.strokes = vec![Paint::solid(hex("#16A34A"))];
        n.stroke_weight = 3.0;
        n.stroke_style = Some(StrokeStyle {
            dashes: vec![5.0, 5.0],
            weights: Some(StrokeWeights { top: 3.0, right: 0.0, bottom: 1.0, left: 0.0 }),
            ..StrokeStyle::default()
        });
    });
    // A mask in an auto layout: pinned over the row's items, which show through it.
    let row = b.frame(root, "Mask row", 220.0, 250.0, 140.0, 80.0, None);
    b.stack(row, al(LayoutMode::Horizontal), Axes::new(Sizing::Hug, Sizing::Hug));
    let disc = b.add(row, NodeKind::Ellipse, "Disc", 30.0, 0.0, 80.0, 80.0);
    b.set(disc, |n| {
        n.fills = vec![Paint::solid(hex("#000000"))];
        n.mask = Some(MaskType::Alpha);
    });
    b.layout(disc, |s| s.absolute = true);
    b.rect(row, "Left half", 0.0, 0.0, 70.0, 80.0, "#6366F1");
    b.rect(row, "Right half", 70.0, 0.0, 70.0, 80.0, "#F59E0B");
    // Shadows: on glyphs, on a vector's outline, inside a box and spread out from it. The text's
    // stroke isn't drawn by the canvas.
    let shade = |x: f64, y: f64, blur: f64, spread: f64| Effect::DropShadow {
        color: Color::rgba(0.0, 0.0, 0.0, 0.3),
        x,
        y,
        blur,
        spread,
        visible: true,
        show_shadow_behind_node: None,
    };
    let inner = |y: f64, blur: f64, spread: f64| Effect::InnerShadow {
        color: Color::rgba(0.0, 0.0, 0.0, 0.25),
        x: 0.0,
        y,
        blur,
        spread,
        visible: true,
    };
    let shadowed = b.text(root, "Shadowed", 10.0, 345.0, 120.0, 20.0, 16.0, 600, "#111111");
    b.set(shadowed, |n| {
        n.effects = Some(vec![shade(0.0, 2.0, 4.0, 0.0)]);
        n.strokes = vec![Paint::solid(hex("#DC2626"))];
        n.stroke_weight = 2.0;
    });
    let star = b.add(root, NodeKind::Star, "Badge", 150.0, 340.0, 50.0, 50.0);
    b.set(star, |n| {
        n.fills = vec![Paint::solid(hex("#FACC15"))];
        n.effects = Some(vec![shade(0.0, 3.0, 6.0, 0.0), inner(2.0, 4.0, 0.0)]);
    });
    let glass = b.rect(root, "Glass", 220.0, 340.0, 80.0, 50.0, "#FFFFFF");
    b.set(glass, |n| {
        n.corner_radius = 10.0;
        n.effects = Some(vec![inner(1.0, 3.0, 2.0), shade(0.0, 4.0, 8.0, 3.0)]);
    });
    b.finish("canvas-features", root)
}

pub fn all() -> Vec<Fixture> {
    vec![login(), card(), nested(), grid(), text_escapes(), tokens(), shapes(), constraints(), components(), names()]
}

/// Run a registered command (as session 7); its selection.
pub fn exec(doc: &mut vangogh_doc::Doc, name: &str, args: serde_json::Value) -> Vec<NodeId> {
    let reg = vangogh_commands::Registry::standard();
    let mut ids = vangogh_doc::IdGen::for_session(7, doc);
    reg.exec(doc, &mut ids, vangogh_doc::Actor::System, name, args.clone())
        .unwrap_or_else(|e| panic!("{name} {args}: {e}"))
        .1
        .unwrap_or_default()
}

/// A Button component set (primary / secondary variants; a Label text property and a Show icon
/// boolean wired to its layers) and a screen of instances, all made through commands: one with
/// the default variant and its properties set, one switched to secondary, one with an override
/// its properties can't say (expanded in code). Laid out by the document's own auto layout.
pub fn components() -> Fixture {
    use serde_json::json;
    let mut doc = vangogh_doc::Doc::new_with_page("Page 1");
    let page = doc.pages()[0];
    let variant = |doc: &mut vangogh_doc::Doc, name: &str, x: f64, fill: &str, ink: &str| {
        let f =
            exec(doc, "frame.create", json!({ "parent": page, "name": name, "x": x, "y": 600, "w": 120, "h": 40 }))[0];
        exec(doc, "node.setFill", json!({ "ids": [f], "color": fill }));
        exec(doc, "node.setCornerRadius", json!({ "ids": [f], "radius": 8 }));
        let icon = exec(
            doc,
            "shape.createRectangle",
            json!({ "parent": f, "name": "Icon", "x": 0, "y": 0, "w": 16, "h": 16, "fill": ink }),
        )[0];
        let label = exec(
            doc,
            "text.create",
            json!({ "parent": f, "characters": "Button", "name": "Label", "x": 0, "y": 0, "fill": ink }),
        )[0];
        exec(
            doc,
            "autoLayout.add",
            json!({ "ids": [f], "mode": "horizontal", "gap": 8, "padding": [12, 16], "crossAlign": "center" }),
        );
        exec(doc, "node.setProperties", json!({ "ids": [icon], "properties": { "visible": false } }));
        let main = exec(doc, "component.create", json!({ "ids": [f] }))[0];
        (main, icon, label)
    };
    let (primary, p_icon, p_label) = variant(&mut doc, "Variant=primary", 0.0, "#2563EB", "#FFFFFF");
    let (secondary, s_icon, s_label) = variant(&mut doc, "Variant=secondary", 200.0, "#E5E7EB", "#111827");
    let set =
        exec(&mut doc, "componentSet.combineAsVariants", json!({ "ids": [primary, secondary], "name": "Button" }))[0];
    exec(
        &mut doc,
        "component.setDescription",
        json!({ "id": set, "description": "The one button: primary for the main action." }),
    );
    exec(
        &mut doc,
        "component.addProperty",
        json!({ "id": set, "name": "Label", "type": "text", "defaultValue": "Button" }),
    );
    exec(
        &mut doc,
        "component.addProperty",
        json!({ "id": set, "name": "Show icon", "type": "boolean", "defaultValue": false }),
    );
    for (icon, label) in [(p_icon, p_label), (s_icon, s_label)] {
        exec(&mut doc, "component.bindProperty", json!({ "layer": label, "field": "characters", "key": "Label" }));
        exec(&mut doc, "component.bindProperty", json!({ "layer": icon, "field": "visible", "key": "Show icon" }));
    }
    let screen = exec(
        &mut doc,
        "frame.create",
        json!({ "parent": page, "name": "Checkout", "x": 0, "y": 0, "w": 390, "h": 300, "screen": true }),
    )[0];
    exec(&mut doc, "autoLayout.add", json!({ "ids": [screen], "mode": "vertical", "gap": 16, "padding": 16 }));
    let pay = exec(&mut doc, "instance.create", json!({ "component": set, "parent": screen }))[0];
    exec(
        &mut doc,
        "instance.setProperties",
        json!({ "id": pay, "properties": { "Label": "Pay now", "Show icon": true } }),
    );
    let cancel = exec(&mut doc, "instance.create", json!({ "component": set, "parent": screen }))[0];
    exec(
        &mut doc,
        "instance.setProperties",
        json!({ "id": cancel, "properties": { "Variant": "secondary", "Label": "Cancel" } }),
    );
    let custom = exec(&mut doc, "instance.create", json!({ "component": set, "parent": screen }))[0];
    exec(&mut doc, "node.setFill", json!({ "ids": [custom], "color": "#DC2626" }));
    doc.check_instances().unwrap();
    let mut provider = MapProvider::new();
    for n in doc.document().nodes.values() {
        if let Some(l) = vangogh_codegen::Provider::layout(&vangogh_codegen::DocProvider, n) {
            provider.layouts.insert(n.id, l);
        }
        if let Some(m) = vangogh_codegen::Provider::measure(&vangogh_codegen::DocProvider, n) {
            provider.measures.insert(n.id, m);
        }
    }
    Fixture { name: "components", doc: doc.document().clone(), root: screen, provider }
}

/// Components whose names fight the target language, made through commands: a List row whose
/// properties are JS reserved words (Switch, Default), collide once made identifiers (Show icon /
/// show-icon) or with what a definition already binds (Class name, Styles); code-linked Card and
/// Icon components, the Card in a root frame called Card and the Icon beside a generated Icon;
/// and a row of widgets (switch, checkbox, … presentation) with roles and labels.
pub fn names() -> Fixture {
    use serde_json::json;
    let mut doc = vangogh_doc::Doc::new_with_page("Page 1");
    let page = doc.pages()[0];
    let frame = |doc: &mut vangogh_doc::Doc, name: &str, x: f64| {
        exec(doc, "frame.create", json!({ "parent": page, "name": name, "x": x, "y": 600, "w": 160, "h": 40 }))[0]
    };
    let row = frame(&mut doc, "List row", 0.0);
    exec(&mut doc, "node.setFill", json!({ "ids": [row], "color": "#FFFFFF" }));
    let label = exec(
        &mut doc,
        "text.create",
        json!({ "parent": row, "characters": "Row", "name": "Label", "x": 0, "y": 0, "fill": "#111111" }),
    )[0];
    let toggle = exec(
        &mut doc,
        "shape.createRectangle",
        json!({ "parent": row, "name": "Toggle", "x": 0, "y": 0, "w": 32, "h": 20, "fill": "#34C759" }),
    )[0];
    let badge = exec(
        &mut doc,
        "shape.createRectangle",
        json!({ "parent": row, "name": "Badge", "x": 0, "y": 0, "w": 8, "h": 8, "fill": "#DC2626" }),
    )[0];
    exec(&mut doc, "autoLayout.add", json!({ "ids": [row], "mode": "horizontal", "gap": 8, "padding": 8 }));
    let row = exec(&mut doc, "component.create", json!({ "ids": [row] }))[0];
    for (name, ty, default) in [
        ("Switch", "boolean", json!(false)),
        ("Default", "text", json!("Row")),
        ("Class name", "text", json!("")),
        ("Styles", "boolean", json!(true)),
        ("Show icon", "boolean", json!(false)),
        ("show-icon", "boolean", json!(false)),
    ] {
        exec(
            &mut doc,
            "component.addProperty",
            json!({ "id": row, "name": name, "type": ty, "defaultValue": default }),
        );
    }
    exec(&mut doc, "component.bindProperty", json!({ "layer": toggle, "field": "visible", "key": "Switch" }));
    exec(&mut doc, "component.bindProperty", json!({ "layer": label, "field": "characters", "key": "Default" }));
    exec(&mut doc, "component.bindProperty", json!({ "layer": badge, "field": "visible", "key": "Styles" }));
    let linked = |doc: &mut vangogh_doc::Doc, name: &str, x: f64, link: &str| {
        let f = frame(doc, name, x);
        let c = exec(doc, "component.create", json!({ "ids": [f] }))[0];
        exec(doc, "node.setProperties", json!({ "ids": [c], "properties": { "semantics": { "codeLink": link } } }));
        c
    };
    let card = linked(&mut doc, "Card", 200.0, "@/ui/card");
    let icon = linked(&mut doc, "Icon", 400.0, "@/ui/icon");
    let own_icon = frame(&mut doc, "Icon", 600.0);
    exec(&mut doc, "node.setFill", json!({ "ids": [own_icon], "color": "#2563EB" }));
    let own_icon = exec(&mut doc, "component.create", json!({ "ids": [own_icon] }))[0];

    let screen = exec(
        &mut doc,
        "frame.create",
        json!({ "parent": page, "name": "Card", "x": 0, "y": 0, "w": 390, "h": 400, "screen": true }),
    )[0];
    exec(&mut doc, "autoLayout.add", json!({ "ids": [screen], "mode": "vertical", "gap": 16, "padding": 16 }));
    let inst = exec(&mut doc, "instance.create", json!({ "component": row, "parent": screen }))[0];
    exec(
        &mut doc,
        "instance.setProperties",
        json!({ "id": inst, "properties": {
            "Switch": true, "Default": "Wi-Fi", "Class name": "wide", "Styles": false, "Show icon": true, "show-icon": false
        } }),
    );
    for c in [card, icon, own_icon] {
        exec(&mut doc, "instance.create", json!({ "component": c, "parent": screen }));
    }
    // Widgets drawn from layers, each with the role and label lint's missing-semantics fix sets.
    let controls = exec(
        &mut doc,
        "frame.create",
        json!({ "parent": screen, "name": "Controls", "x": 0, "y": 0, "w": 358, "h": 40 }),
    )[0];
    exec(&mut doc, "autoLayout.add", json!({ "ids": [controls], "mode": "horizontal", "gap": 4 }));
    for role in ["switch", "checkbox", "radio", "tab", "menuItem", "slider", "dialog", "presentation"] {
        let w = exec(
            &mut doc,
            "shape.createRectangle",
            json!({ "parent": controls, "name": role, "x": 0, "y": 0, "w": 40, "h": 20, "fill": "#E5E7EB" }),
        )[0];
        let sem = json!({ "semantics": { "role": role, "label": format!("A {role}") } });
        exec(&mut doc, "node.setProperties", json!({ "ids": [w], "properties": sem }));
    }
    doc.check_instances().unwrap();
    let mut provider = MapProvider::new();
    for n in doc.document().nodes.values() {
        if let Some(l) = vangogh_codegen::Provider::layout(&vangogh_codegen::DocProvider, n) {
            provider.layouts.insert(n.id, l);
        }
        if let Some(m) = vangogh_codegen::Provider::measure(&vangogh_codegen::DocProvider, n) {
            provider.measures.insert(n.id, m);
        }
    }
    Fixture { name: "names", doc: doc.document().clone(), root: screen, provider }
}

/// A dimension and an unscoped number consumed as lengths, with two density modes.
pub fn density_control() -> (vangogh_doc::Doc, NodeId, NodeId, NodeId) {
    use serde_json::json;
    use vangogh_doc::Doc;
    let mut doc = Doc::new_with_page("Page");
    let page = doc.pages()[0];
    let col = exec(&mut doc, "variable.createCollection", json!({"name":"Density","modes":["Regular","Compact"]}))[0];
    let compact = doc.get(col).unwrap().variable_collection.as_ref().unwrap().modes[1].mode_id;
    let height = exec(
        &mut doc,
        "variable.create",
        json!({"collection":col,"name":"size/control","type":"float","value":32,"scopes":["widthHeight"]}),
    )[0];
    exec(&mut doc, "variable.setValue", json!({"id":height,"mode":compact,"value":24}));
    let width =
        exec(&mut doc, "variable.create", json!({"collection":col,"name":"measure","type":"float","value":84}))[0];
    let control = exec(&mut doc, "frame.create", json!({"parent":page,"name":"Control","x":0,"y":0,"w":80,"h":20}))[0];
    for (path, variable) in [("size.h", height), ("size.w", width)] {
        exec(&mut doc, "variable.bind", json!({"ids":[control],"path":path,"variable":variable}));
    }
    (doc, control, col, compact)
}
