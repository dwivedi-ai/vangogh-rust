//! The scene index one lint run shares between rules: every page and layer in paint order with
//! its page-space geometry, effective visibility and opacity, clipping, screen and scope, built
//! in one O(n) pass so rules never walk ancestors themselves.

use crate::backdrop::Underlay;
use crate::config::Config;
use crate::ds::{DEFAULT_ANCHOR, Ds};
use crate::heuristics::{Interactive, heuristic_interactive};
use crate::provider::Provider;
use std::cell::OnceCell;
use std::collections::HashMap;
use vangogh_doc::Doc;
use vangogh_doc::layout::{first_on_top, paint_children};
use vangogh_geometry::{Affine, Rect, Size, Vec2};
use vangogh_schema::{Device, LayoutDirection, ModeId, Node, NodeId, NodeKind, ROOT_ID};

/// One page or layer as the rules see it. Entries are in pre-order (a parent before its
/// children, siblings bottom to top), which is also paint order: an entry with a smaller index
/// is drawn first. A node's descendants are exactly the entries `index + 1 .. end`.
#[derive(Debug, Clone)]
pub struct LintNode<'a> {
    pub node: &'a Node,
    /// Entry index of the parent (`None` for pages).
    pub parent: Option<usize>,
    /// Entry index of the page this node is on (pages: their own).
    pub page: usize,
    /// Entry index of the screen (top-level frame) this node is in or is.
    pub screen: Option<usize>,
    /// Local → page space.
    pub world: Affine,
    /// Axis-aligned bounds in page space (zero for pages).
    pub bounds: Rect,
    /// Visible itself and every ancestor visible.
    pub visible: bool,
    /// Its opacity times every ancestor's.
    pub opacity: f64,
    /// Nearest strict ancestor frame that clips its content.
    pub clip: Option<usize>,
    /// Intersection of the bounds of every clipping ancestor (page space).
    pub clip_rect: Option<Rect>,
    /// End (exclusive) of this node's subtree in the entry list.
    pub end: usize,
    /// Findings may be reported on it (inside the requested scope).
    pub in_scope: bool,
    /// A copy of a main component's layer inside an instance (`instanceSource`): its properties
    /// come from the main, so findings belong there. (Slot content is the instance's own.)
    pub in_instance: bool,
    /// A component instance itself.
    pub is_instance: bool,
    /// Entry index of the main component this layer is in, or is (a variant counts; a set
    /// doesn't). Nothing outside a main is drawn behind it where it is used.
    pub main: Option<usize>,
    /// Content direction: its own `layoutDirection`, else inherited (pages: left to right).
    pub direction: LayoutDirection,
    /// Mode context (which explicit variable modes apply), for resolved variable values.
    pub(crate) modes: u32,
}

impl LintNode<'_> {
    pub fn id(&self) -> NodeId {
        self.node.id
    }

    /// Entirely outside what its clipping ancestors show (a marquee's items past the band's
    /// edge): drawn nowhere, so nothing about how it looks can be seen.
    pub fn clipped_out(&self) -> bool {
        self.clip_rect.is_some_and(|c| {
            let b = &self.bounds;
            b.right() <= c.x || b.x >= c.right() || b.bottom() <= c.y || b.y >= c.bottom()
        })
    }

    /// The world transform has no rotation, skew or flip (bounds are the real edges).
    pub fn axis_aligned(&self) -> bool {
        self.world.b.abs() < 1e-9 && self.world.c.abs() < 1e-9 && self.world.a > 0.0 && self.world.d > 0.0
    }

    /// The four corners of the node's box in page space.
    pub fn quad(&self) -> [Vec2; 4] {
        let Size { w, h } = self.node.size;
        [Vec2::new(0.0, 0.0), Vec2::new(w, 0.0), Vec2::new(w, h), Vec2::new(0.0, h)].map(|p| self.world.apply(p))
    }
}

/// Everything a rule can read during a run.
pub struct Ctx<'a> {
    pub doc: &'a Doc,
    pub config: &'a Config,
    pub provider: &'a dyn Provider,
    nodes: Vec<LintNode<'a>>,
    pos: HashMap<NodeId, usize>,
    /// Paint index → document index. Empty when the two orders coincide.
    document_order: Vec<usize>,
    interactive: Vec<OnceCell<Option<Interactive>>>,
    underlay: OnceCell<Underlay>,
    /// Each mode context's anchor layer (see `ds.rs`).
    anchors: Vec<NodeId>,
    ds: OnceCell<Ds<'a>>,
    has_semantics: OnceCell<bool>,
}

impl<'a> Ctx<'a> {
    pub(crate) fn new(
        doc: &'a Doc,
        scope: Option<&[NodeId]>,
        config: &'a Config,
        provider: &'a dyn Provider,
    ) -> Ctx<'a> {
        let mut nodes: Vec<LintNode<'a>> = Vec::with_capacity(doc.len());
        let mut pos = HashMap::with_capacity(doc.len());
        let mut reversed = false;
        // Explicit stack: (id, parent entry). Children pushed in reverse so they pop bottom first.
        let mut stack: Vec<(NodeId, Option<usize>)> = doc.pages().iter().rev().map(|p| (*p, None)).collect();
        // Mode contexts: a layer that chooses modes is in the context its own choices and its
        // ancestors' make (each collection's nearest choice); the others share their parent's.
        // Layers that end up with the same choices share one context, however many there are
        // (a thousand cards each set to Dark are one context, not a thousand).
        let mut anchors = vec![DEFAULT_ANCHOR];
        let mut keys: Vec<Vec<(NodeId, ModeId)>> = vec![vec![]];
        let mut by_key: HashMap<Vec<(NodeId, ModeId)>, u32> = HashMap::from([(vec![], 0)]);
        while let Some((id, parent)) = stack.pop() {
            let Some(node) = doc.get(id) else { continue };
            let i = nodes.len();
            let is_instance = node.kind == NodeKind::Instance;
            let in_instance = node.instance_source.is_some();
            let main = if node.kind == NodeKind::Component { Some(i) } else { parent.and_then(|p| nodes[p].main) };
            let modes = match (&node.explicit_variable_modes, parent) {
                (Some(m), _) if !m.is_empty() => {
                    let mut key = parent.map(|p| keys[nodes[p].modes as usize].clone()).unwrap_or_default();
                    for (c, mode) in m {
                        match key.binary_search_by_key(c, |(k, _)| *k) {
                            Ok(at) => key[at].1 = *mode,
                            Err(at) => key.insert(at, (*c, *mode)),
                        }
                    }
                    *by_key.entry(key.clone()).or_insert_with(|| {
                        anchors.push(id);
                        keys.push(key);
                        (anchors.len() - 1) as u32
                    })
                }
                (_, Some(p)) => nodes[p].modes,
                (_, None) => 0,
            };
            let entry = match parent.map(|p| &nodes[p]) {
                None => LintNode {
                    node,
                    parent: None,
                    page: i,
                    screen: None,
                    world: Affine::IDENTITY,
                    bounds: Rect::default(),
                    visible: node.visible,
                    opacity: node.opacity as f64,
                    clip: None,
                    clip_rect: None,
                    end: i + 1,
                    in_scope: false,
                    in_instance,
                    is_instance,
                    main,
                    direction: node.layout_direction.unwrap_or_default(),
                    modes,
                },
                Some(p) => {
                    let world = p.world.mul(&node.transform);
                    // Top-level: on a page or directly in a section (Figma; P1.7.4b).
                    let is_page_child = matches!(p.node.kind, NodeKind::Page | NodeKind::Section);
                    let screen = if is_page_child && node.kind == NodeKind::Frame { Some(i) } else { p.screen };
                    let (clip, clip_rect) = if p.node.kind.is_frame_like() && p.node.clips_content {
                        let r = p.clip_rect.map_or(p.bounds, |c| c.intersection(&p.bounds));
                        (parent, Some(r))
                    } else {
                        (p.clip, p.clip_rect)
                    };
                    LintNode {
                        node,
                        parent,
                        page: p.page,
                        screen,
                        world,
                        bounds: world.bounds_of(node.size),
                        visible: p.visible && node.visible,
                        opacity: p.opacity * node.opacity as f64,
                        clip,
                        clip_rect,
                        end: i + 1,
                        in_scope: false,
                        in_instance,
                        is_instance,
                        main,
                        direction: node.layout_direction.unwrap_or(p.direction),
                        modes,
                    }
                }
            };
            nodes.push(entry);
            pos.insert(id, i);
            let children = doc.children(id);
            reversed |= children.len() > 1 && first_on_top(node);
            stack.extend(paint_children(node, children).rev().map(|c| (c, Some(i))));
        }
        // Subtree ends: children follow their parent, so a reverse pass sees them first.
        for i in (0..nodes.len()).rev() {
            if let Some(p) = nodes[i].parent {
                nodes[p].end = nodes[p].end.max(nodes[i].end);
            }
        }
        // Report in authored order without walking the document again. A reversed
        // child's preceding siblings occupy the span *after* its painted subtree.
        let mut document_order = Vec::new();
        if reversed {
            document_order.reserve(nodes.len());
            for (i, n) in nodes.iter().enumerate() {
                let rank = n.parent.map_or(i, |p| {
                    let before = if first_on_top(nodes[p].node) { nodes[p].end - n.end } else { i - p - 1 };
                    document_order[p] + 1 + before
                });
                document_order.push(rank);
            }
        }
        // Scope: mark the subtrees of the requested nodes (difference array over entry ranges).
        match scope {
            None => nodes.iter_mut().for_each(|n| n.in_scope = true),
            Some(ids) if ids.contains(&ROOT_ID) => nodes.iter_mut().for_each(|n| n.in_scope = true),
            Some(ids) => {
                let mut delta = vec![0i32; nodes.len() + 1];
                for id in ids {
                    if let Some(&i) = pos.get(id) {
                        delta[i] += 1;
                        delta[nodes[i].end] -= 1;
                    }
                }
                let mut depth = 0;
                for (i, n) in nodes.iter_mut().enumerate() {
                    depth += delta[i];
                    n.in_scope = depth > 0;
                }
            }
        }
        let interactive = (0..nodes.len()).map(|_| OnceCell::new()).collect();
        Ctx {
            doc,
            config,
            provider,
            nodes,
            pos,
            document_order,
            interactive,
            underlay: OnceCell::new(),
            anchors,
            ds: OnceCell::new(),
            has_semantics: OnceCell::new(),
        }
    }

    /// The design-system state (variables and their values per mode context), built on first use.
    pub(crate) fn ds(&self) -> &Ds<'a> {
        self.ds.get_or_init(|| Ds::new(self.doc, self.anchors.clone()))
    }

    /// Whether the file has semantics data at all (any layer with a role, label or alt).
    /// `accessibility/missing-semantics` and `accessibility/missing-alt` run only then, so a file
    /// nobody has annotated isn't flagged everywhere.
    pub fn has_semantics(&self) -> bool {
        *self.has_semantics.get_or_init(|| self.nodes.iter().any(|n| n.node.semantics.is_some()))
    }

    /// Every page and layer, in paint order.
    pub fn nodes(&self) -> &[LintNode<'a>] {
        &self.nodes
    }

    pub fn node(&self, i: usize) -> &LintNode<'a> {
        &self.nodes[i]
    }

    pub(crate) fn rendered_text(&self, id: NodeId) -> Option<crate::provider::RenderedText> {
        self.provider.rendered_text(self.doc.document().nodes.get(&id)?)
    }

    pub fn index_of(&self, id: NodeId) -> Option<usize> {
        self.pos.get(&id).copied()
    }

    pub(crate) fn document_order(&self, i: usize) -> usize {
        self.document_order.get(i).copied().unwrap_or(i)
    }

    /// Entry indexes of the children of entry `i`, bottom to top.
    pub fn children(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        let end = self.nodes[i].end;
        std::iter::successors(Some(i + 1).filter(|c| *c < end), move |c| Some(self.nodes[*c].end).filter(|n| *n < end))
    }

    /// `i` is a screen: a frame directly on a page or in a section.
    pub fn is_screen(&self, i: usize) -> bool {
        self.nodes[i].screen == Some(i)
    }

    /// Entry indexes of every screen.
    pub fn screens(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.nodes.len()).filter(|i| self.is_screen(*i))
    }

    /// The device a screen is designed for: the one its header shows
    /// ([`vangogh_schema::display_device`]: custom once resized off its preset), or phone for a
    /// custom screen narrower than `tapTarget.phoneMaxWidth`.
    pub fn device(&self, screen: usize) -> Device {
        let n = self.nodes[screen].node;
        let narrow = |w: f64| w > 0.0 && w <= self.config.tap_target.phone_max_width;
        match vangogh_schema::display_device(n.screen.as_ref(), n.size.w) {
            Device::Custom if narrow(n.size.w) => Device::Phone,
            d => d,
        }
    }

    /// Whether entry `i` looks interactive by name, component name or shape (semantics aside),
    /// computed once per layer on first use and shared by the rules.
    pub fn looks_interactive(&self, i: usize) -> Option<Interactive> {
        *self.interactive[i].get_or_init(|| heuristic_interactive(self, i))
    }

    /// The spatial index of possible backdrops, built on first use and shared by the rules.
    pub(crate) fn underlay(&self) -> &Underlay {
        self.underlay.get_or_init(|| Underlay::build(self))
    }

    /// Number of scene layers in scope (what the summary calls "checked").
    pub fn checked(&self) -> usize {
        self.nodes.iter().filter(|n| n.in_scope && n.node.kind.is_scene()).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use vangogh_commands::Registry;
    use vangogh_doc::{Actor, IdGen};

    fn exec(doc: &mut Doc, name: &str, args: Value) -> Vec<NodeId> {
        let mut ids = IdGen::for_session(9, doc);
        Registry::standard().exec(doc, &mut ids, Actor::System, name, args).unwrap().1.unwrap_or_default()
    }

    #[test]
    fn equal_mode_choices_share_one_context() {
        // 200 cards, each choosing Light or Dark, one of them nested in a Dark one choosing Dark
        // again: three contexts (default, Light, Dark), not 201.
        let mut doc = Doc::new_with_page("Page 1");
        let col =
            exec(&mut doc, "variable.createCollection", json!({ "name": "Theme", "modes": ["Light", "Dark"] }))[0];
        let modes: Vec<ModeId> =
            doc.get(col).unwrap().variable_collection.as_ref().unwrap().modes.iter().map(|m| m.mode_id).collect();
        let markup = "<Frame w=10 h=10/>".repeat(200);
        let cards = exec(&mut doc, "markup.apply", json!({ "markup": markup }));
        let inner = exec(&mut doc, "markup.apply", json!({ "parent": cards[1], "markup": "<Frame w=5 h=5/>" }))[0];
        for (k, card) in cards.iter().enumerate() {
            exec(&mut doc, "node.setMode", json!({ "ids": [card], "collection": col, "mode": modes[k % 2] }));
        }
        exec(&mut doc, "node.setMode", json!({ "ids": [inner], "collection": col, "mode": modes[1] }));
        let config = Config::default();
        let cx = Ctx::new(&doc, None, &config, &());
        assert_eq!(cx.anchors.len(), 3);
        let at = |id: NodeId| cx.node(cx.index_of(id).unwrap()).modes;
        assert_eq!((at(cards[1]), at(inner)), (at(cards[3]), at(cards[3])));
        assert_ne!(at(cards[0]), at(cards[1]));
    }
}
