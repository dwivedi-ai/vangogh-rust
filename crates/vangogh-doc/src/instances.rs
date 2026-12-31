//! Instances (decision D28, docs/08 § Components): an instance's layers are real nodes, copies of
//! its main component's, kept in step by a derive pass of [`Doc::apply`] in the same transaction
//! as the edit that changed them — after variables and styles, before layout.
//!
//! **What an instance holds.** Every layer inside an instance carries `instanceSource`, the ids of
//! the layers it copies from the instance's main down through nested instances (Figma's
//! `I<instance>;<a>;<b>`). The value of a property of such a layer is its source's, except where
//! an instance on its path overrides it: the instance lists the overridden property under the
//! layer's path (`overrides`, keyed relative to the instance) and the value lives on the layer.
//! The outermost instance's overrides win. Component properties set on an instance (text,
//! visibility, instance swap) apply to its main's own layers first, then overrides on top.
//!
//! **What the pass does.** For each instance whose sources changed (or that changed itself) it
//! builds what the instance should hold — its main's layers (with the nested instances they
//! contain, rebuilt from their own mains where an override swaps them or sets their properties),
//! placed by their constraints when the instance is resized, overridden, with bound values
//! resolved in the instance's modes — and writes the difference: properties that differ, layers
//! that are missing (created with ids derived from the instance and the path, Figma-like and
//! the same wherever the pass runs: see [`DERIVED_SESSIONS`]), moved or no longer there.
//! Geometry that auto layout or text sizing owns is left to the layout pass that follows.
//! Instances inside a main are brought up to date before the instances of that main.
//!
//! Which edits may create overrides — and which are refused (moving or deleting a layer inside
//! an instance, Figma) — is the commands' business (`vangogh-commands`, like raw edits that unbind
//! variables): the pass only derives, so undo, redo, sync and restore replay exactly.

use crate::doc::Doc;
use crate::ids::{IdHasher, IdMap};
use crate::layout::{constrained_box, placed, sizing_of};
use crate::ops::Op;
use crate::refs::Ref;
use crate::resolve::ModeScope;
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::BuildHasherDefault;
use std::rc::Rc;
use std::sync::OnceLock;
use vangogh_geometry::Size;
use vangogh_schema::{
    ComponentPropertyValue, ModeId, Node, NodeId, NodeKind, Sizing, override_key, parse_override_key,
};

/// Session numbers from here up are never handed to editing sessions: the layers the instance
/// pass creates take ids in them, derived from the instance and the layer's path (a hash), so
/// every replica that runs the pass mints the same ids without coordination.
pub const DERIVED_SESSIONS: u32 = 1 << 31;

/// How an instance's layer gets a property (by the property's JSON name; see [`inherit`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Inherit {
    /// The layer's own: the instance's place (position, resizing in its parent, constraints,
    /// visibility, lock), its component and property values, its wiring in a main.
    Own,
    /// From the source layer; an instance may override it.
    Overridable,
    /// From the source layer, never overridden (constraints, vector paths, property wiring).
    Fixed,
    /// Placed by the pass from the source's position and constraints (a layer's position inside
    /// an instance can't be overridden, Figma).
    Placed,
}

/// How a property (`key`, a node property's JSON name) of the instance itself (`root`) or of a
/// layer inside it gets its value.
pub fn inherit(key: &str, root: bool) -> Inherit {
    use Inherit::*;
    match key {
        "transform" if root => Own,
        "transform" => Placed,
        // (An instance's wiring to its own parent main's properties is its own too.)
        "layout" | "constraints" | "visible" | "locked" | "instance" | "componentPropertyReferences" if root => Own,
        "constraints" | "vector" | "boolean" | "componentPropertyReferences" => Fixed,
        "instanceSource" | "screen" | "library" | "component" | "page" | "document" | "variableCollection"
        | "variable" | "style" => Own,
        _ => Overridable,
    }
}

/// Whether override unit `unit` (see `vangogh_schema::override_path`) may be overridden on the
/// instance itself (`root`) or a layer inside it.
pub fn overridable(unit: &str, root: bool) -> bool {
    let key = unit.split('.').next().unwrap_or(unit);
    match key {
        // A nested instance: which component and its property values (Figma's swap and
        // nested properties); the rest of its instance data is its source's.
        "instance" => !root && matches!(unit, "instance.componentId" | "instance.componentProperties"),
        // The instance's resizing is its main's until the person changes it (Figma); the rest
        // of its place in its parent is its own.
        "layout" if root => matches!(unit, "layout.sizingH" | "layout.sizingV"),
        _ => inherit(key, root) == Inherit::Overridable,
    }
}

/// The override units (`vangogh_schema::override_path`) in which `new` differs from `old` — two
/// versions of one layer.
pub fn changed_units(old: &Node, new: &Node) -> Vec<String> {
    let mut out = vec![];
    for &key in crate::fields::KEYS {
        if crate::fields::same(old, new, key) {
            continue;
        }
        if matches!(key, "text" | "autoLayout" | "instance")
            && let (Some(Value::Object(a)), Some(Value::Object(b))) =
                (crate::fields::get(old, key), crate::fields::get(new, key))
        {
            let fields: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
            for f in fields.into_iter().filter(|f| a.get(*f) != b.get(*f)) {
                let unit = vangogh_schema::override_path(&format!("{key}.{f}"));
                if !out.contains(&unit) {
                    out.push(unit);
                }
            }
            continue;
        }
        out.push(key.to_string());
    }
    out
}

/// The ops that give layer `dst` the values of override `units` from layer `src` (one `Set` per
/// property that changes, typed: a unit absent from `src`'s JSON — empty property values, say —
/// is still its value).
pub fn unit_ops(dst: &Node, src: &Node, units: &[String]) -> Vec<Op> {
    let mut want = dst.clone();
    for u in units {
        copy_unit(&mut want, src, u);
    }
    (0..crate::fields::KEYS.len())
        .filter(|&i| !crate::fields::SAME[i](dst, &want))
        .map(|i| Op::set_json(dst.id, crate::fields::KEYS[i], crate::fields::GET[i](&want)))
        .collect()
}

/// Give `dst` the value of override unit `unit` from `src` (a layer holding it).
pub fn copy_unit(dst: &mut Node, src: &Node, unit: &str) {
    let Some((key, field)) = unit.split_once('.') else {
        crate::fields::copy(dst, src, unit);
        return;
    };
    match key {
        "text" => {
            if let (Some(d), Some(s)) = (dst.text.as_mut(), src.text.as_ref()) {
                copy_text_field(d, s, field);
            }
        }
        "instance" => {
            if let (Some(d), Some(s)) = (dst.instance.as_mut(), src.instance.as_ref()) {
                copy_instance_field(d, s, field);
            }
        }
        // An instance's own resizing (`layout.sizingH`, `layout.sizingV`; absent = the default).
        "layout" => {
            let (mut d, s) = (dst.layout.unwrap_or_default(), src.layout.unwrap_or_default());
            match field {
                "sizingH" => d.sizing_h = s.sizing_h,
                "sizingV" => d.sizing_v = s.sizing_v,
                _ => copy_json_field(&mut d, &s, field),
            }
            if dst.layout.is_some() || d != Default::default() {
                dst.layout = Some(d);
            }
        }
        _ => {
            if let (Some(d), Some(s)) = (dst.auto_layout.as_mut(), src.auto_layout.as_ref()) {
                copy_json_field(d, s, field);
            }
        }
    }
}

fn copy_text_field(d: &mut vangogh_schema::TextData, s: &vangogh_schema::TextData, field: &str) {
    if field == "characters" {
        // Characters, style ranges and paragraphs are one unit.
        d.characters.clone_from(&s.characters);
        d.runs.clone_from(&s.runs);
        d.paragraphs.clone_from(&s.paragraphs);
    } else {
        copy_json_field(d, s, field);
    }
}

fn copy_instance_field(d: &mut vangogh_schema::InstanceData, s: &vangogh_schema::InstanceData, field: &str) {
    match field {
        "componentId" => d.component_id = s.component_id,
        "componentProperties" => d.component_properties.clone_from(&s.component_properties),
        _ => {}
    }
}

/// Copy field `field` (JSON name) of a struct through its JSON (fields overridden one by one
/// that have no typed path above).
fn copy_json_field<T: serde::Serialize + serde::de::DeserializeOwned>(d: &mut T, s: &T, field: &str) {
    let (Ok(Value::Object(mut dj)), Ok(Value::Object(sj))) = (serde_json::to_value(&*d), serde_json::to_value(s))
    else {
        return;
    };
    match sj.get(field) {
        Some(v) => dj.insert(field.to_string(), v.clone()),
        None => dj.remove(field),
    };
    if let Ok(v) = serde_json::from_value(Value::Object(dj)) {
        *d = v;
    }
}

/// The id the pass gives the layer at `path` of `instance` (FNV-1a over the ids, then a final
/// mix), with a salt for the rare id that is taken.
fn path_id(instance: NodeId, path: &[NodeId], salt: u32) -> NodeId {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for x in std::iter::once(&instance).chain(path) {
        for v in [x.session, x.counter] {
            for b in v.to_le_bytes() {
                h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
            }
        }
    }
    h = (h ^ u64::from(salt)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^= h >> 29;
    NodeId::new(DERIVED_SESSIONS | ((h >> 32) as u32 & !DERIVED_SESSIONS), h as u32)
}

/// What changed in a main when only look properties of its layers did (its own, or the copies
/// in an instance placed in it): per layer, what its instances copy.
pub(crate) type Delta = Vec<Change>;

/// One layer's part of a [`Delta`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Change {
    /// The layer in the main.
    source: NodeId,
    /// Where its copies are in the main's instances (empty: the instance itself).
    path: Vec<NodeId>,
    /// Their override key (`override_key(path)`).
    key: String,
    /// The properties that changed (indexes in `fields::KEYS`).
    keys: Vec<usize>,
    /// The instance placed in the main that holds `source` (a copy), if any: brought up to date
    /// before the main's instances copy from it.
    holder: Option<NodeId>,
}

impl Change {
    fn new(source: NodeId, path: Vec<NodeId>, keys: Vec<usize>, holder: Option<NodeId>) -> Change {
        Change { source, key: override_key(&path), path, keys, holder }
    }
}

/// Properties a [`Delta`] may carry: looks that nothing else derives from (no geometry,
/// bindings, styles, component properties or text).
const DELTA_KEYS: &[&str] = &[
    "name",
    "fills",
    "strokes",
    "opacity",
    "blendMode",
    "effects",
    "exports",
    "cornerRadius",
    "cornerSmoothing",
    "locked",
    "clipsContent",
    "semantics",
];

/// Layers by path: the instance's stored ones (paths borrowed from them) or a source tree's.
type ByPath<'d> = HashMap<Cow<'d, [NodeId]>, &'d Node, BuildHasherDefault<IdHasher>>;

/// One instance's overrides, applied to the layers of the path being built below it.
struct Level<'d> {
    /// Overridden units by full path (the instance's own path + its key).
    units: HashMap<Vec<NodeId>, &'d [String], BuildHasherDefault<IdHasher>>,
    /// The layers that hold the overridden values, by full path.
    values: Rc<ByPath<'d>>,
}

impl<'d> Level<'d> {
    fn new(at: &[NodeId], overrides: &'d BTreeMap<String, Vec<String>>, values: Rc<ByPath<'d>>) -> Self {
        let units = overrides
            .iter()
            .filter_map(|(k, v)| parse_override_key(k).map(|p| ([at, &p].concat(), v.as_slice())))
            .collect();
        Level { units, values }
    }

    fn units(&self, path: &[NodeId]) -> &'d [String] {
        if self.units.is_empty() {
            return &[];
        }
        self.units.get(path).copied().unwrap_or(&[])
    }
}

/// How the layers of one parent are placed: the parent's size in the source and in the instance,
/// and whether it lays them out itself.
#[derive(Clone, Copy)]
struct Geo {
    from: Size,
    to: Size,
    auto_layout: bool,
}

/// An instance passed on the way down a source tree, with its full path.
struct Passed<'d> {
    up: Option<Rc<Passed<'d>>>,
    path: Vec<NodeId>,
    node: &'d Node,
}

/// What the layers below one point of the walk are built with.
#[derive(Clone)]
struct Cx<'d> {
    /// The path of the instance being materialized (empty for the outermost one).
    prefix: Vec<NodeId>,
    /// Overrides of the instances above the source tree being copied, innermost first; the last
    /// is the outermost instance's, whose values are on its layers as they are.
    levels: Vec<Rc<Level<'d>>>,
    /// Component property values set on that instance (they apply to its main's own layers).
    props: Rc<BTreeMap<String, ComponentPropertyValue>>,
    /// In the source tree: the nearest instance placed in it by hand (its layers' sources are
    /// relative to it); `None` at the main's own layers.
    owner: Option<NodeId>,
    /// In the source tree: the instances passed on the way down (their overrides are part of
    /// the copy, and apply again where a nested instance is rebuilt).
    passed: Option<Rc<Passed<'d>>>,
}

/// One layer the instance should hold: the stored one as it is (borrowed), or as it should be.
struct Expected<'d> {
    /// Index in the list of its parent; `None` = the instance itself.
    parent: Option<usize>,
    /// The layer now (with the same path).
    stored: Option<&'d Node>,
    /// Its path, for a layer that isn't there yet.
    path: Option<Vec<NodeId>>,
    node: Cow<'d, Node>,
}

struct Builder<'d> {
    doc: &'d Doc,
    /// The instance's layers now, by path.
    stored: &'d ByPath<'d>,
    /// The instance's parent, and the instance's own mode choices: where its layers' modes come
    /// from after their own and their parents'.
    anchor: Option<NodeId>,
    root_modes: Option<BTreeMap<NodeId, ModeId>>,
    out: Vec<Expected<'d>>,
}

/// A change the instance pass makes: an op, or a layer that exists rewritten as a whole — the
/// properties `keys` (indexes in `fields::KEYS`) differ, one `Set` op each in the transaction.
/// Applying the node as built spares a JSON round trip per property (5k instances per edit).
pub(crate) enum Write {
    Op(Op),
    Node(Box<Node>, Vec<usize>),
    /// Layer `id` takes properties `keys` of layer `from` (a delta: its source's new values).
    Copy {
        id: NodeId,
        keys: Vec<usize>,
        from: NodeId,
    },
}

/// The indexes of the properties a layer takes from its source: the instance itself (`root`),
/// or a layer inside it (everything but its own and its position).
fn inherited(root: bool) -> &'static [usize] {
    static ROOT: OnceLock<Vec<usize>> = OnceLock::new();
    static LAYER: OnceLock<Vec<usize>> = OnceLock::new();
    let pick = |root: bool| -> Vec<usize> {
        crate::fields::KEYS
            .iter()
            .enumerate()
            .filter(|(_, k)| matches!(inherit(k, root), Inherit::Overridable | Inherit::Fixed))
            .map(|(i, _)| i)
            .collect()
    };
    if root { ROOT.get_or_init(|| pick(true)) } else { LAYER.get_or_init(|| pick(false)) }
}

/// `instance` (a new instance's root, not yet in the document) with every property it takes from
/// `main` as the instance pass will give it, before any override: what an edit made in the same
/// step (markup that creates an instance and binds its height) compares with, so only what the
/// edit changes becomes an override.
pub fn take_from_main(instance: &mut Node, main: &Node) {
    let mut e = Cow::Owned(instance.clone());
    rebase(&mut e, main, inherited(true), &[]);
    *instance = e.into_owned();
}

/// Make `e` take `s`'s value of every property in `keys`, except the units `kept` (overridden by
/// the outermost instance, whose values `e` already holds): a whole property is left as it is;
/// a property overridden field by field takes `s`'s value with those fields kept.
fn rebase(e: &mut Cow<'_, Node>, s: &Node, keys: &[usize], kept: &[String]) {
    use crate::fields::{COPY, KEYS, SAME};
    for &i in keys {
        let key = KEYS[i];
        if SAME[i](e, s) || kept.iter().any(|u| u == key) {
            continue;
        }
        let fields: Vec<&str> = kept.iter().filter_map(|u| u.strip_prefix(key)?.strip_prefix('.')).collect();
        if fields.is_empty() {
            COPY[i](e.to_mut(), s);
            continue;
        }
        // Overridden field by field: `s`'s value with the kept fields of `e`'s.
        match key {
            "text" => {
                // The common case — custom characters: equal unless the style differs.
                if fields == ["characters"]
                    && let (Some(want), Some(have)) = (&s.text, &e.text)
                    && want.same_style(have)
                {
                    continue;
                }
                let (Some(mut t), Some(have)) = (s.text.clone(), e.text.as_ref()) else { continue };
                for f in &fields {
                    copy_text_field(&mut t, have, f);
                }
                if e.text.as_ref() != Some(&t) {
                    e.to_mut().text = Some(t);
                }
            }
            "instance" => {
                let (Some(mut d), Some(have)) = (s.instance.clone(), e.instance.as_ref()) else { continue };
                for f in &fields {
                    copy_instance_field(&mut d, have, f);
                }
                if e.instance.as_ref() != Some(&d) {
                    e.to_mut().instance = Some(d);
                }
            }
            _ => {
                let (Some(mut a), Some(have)) = (s.auto_layout.clone(), e.auto_layout.as_ref()) else { continue };
                for f in &fields {
                    copy_json_field(&mut a, have, f);
                }
                if e.auto_layout.as_ref() != Some(&a) {
                    e.to_mut().auto_layout = Some(a);
                }
            }
        }
    }
}

impl Doc {
    /// The instance placed by hand (not a copy inside another instance) that `id` belongs to:
    /// `id` itself if it is one, else the outermost instance around a copied layer. `None` for
    /// layers that aren't in an instance (slot content is the instance's own, and isn't).
    pub fn outer_instance(&self, id: NodeId) -> Option<NodeId> {
        let mut n = self.get(id)?;
        if n.instance_source.is_none() {
            return (n.kind == NodeKind::Instance).then_some(n.id);
        }
        while n.kind != NodeKind::Instance || n.instance_source.is_some() {
            n = self.get(n.parent?)?;
        }
        Some(n.id)
    }

    /// Whether layer `id`'s `unit` comes from its main through the instance pass: it is an
    /// instance (or a layer inside one) whose main is there, and no instance overrides `unit` on
    /// it. An edit of what every user of a variable, style or collection holds (deleting it)
    /// changes the main's layer, and such a layer follows: setting it too would record an
    /// override of a value that is the main's, and checking it before the pass ran would find
    /// what the pass is about to replace.
    pub fn inherits(&self, id: NodeId, unit: &str) -> bool {
        let Some(outer) = self.outer_instance(id) else { return false };
        let Some(data) = self.get(outer).and_then(|n| n.instance.as_deref()) else { return false };
        if self.main_component(outer).is_none() {
            return false;
        }
        let path = self.get(id).and_then(|n| n.instance_source.as_deref()).unwrap_or_default();
        !data.overrides.get(&vangogh_schema::override_key(path)).is_some_and(|units| units.iter().any(|u| u == unit))
    }

    /// Where Figma's Go to main component leads from `id`: an instance's (or a nested copy's)
    /// main component; for a layer inside an instance, the layer it copies in the innermost
    /// main. `None` when that is gone or `id` isn't either.
    pub fn go_to_main(&self, id: NodeId) -> Option<NodeId> {
        let n = self.get(id)?;
        let target = match (&n.instance, &n.instance_source) {
            (Some(i), _) => i.component_id,
            (None, Some(path)) => *path.last()?,
            (None, None) => return None,
        };
        self.get(target).is_some().then_some(target)
    }

    /// The main component (or the set its variant is in) that holds `id` — `id` itself if it is
    /// a component — if any.
    pub fn enclosing_component(&self, id: NodeId) -> Option<NodeId> {
        std::iter::once(id)
            .chain(self.ancestors(id))
            .find(|a| self.get(*a).is_some_and(|n| n.kind == NodeKind::Component))
    }

    /// The name an instance of `main` takes: the main's, or for a variant its set's (Figma).
    pub fn instance_name(&self, main: NodeId) -> Option<String> {
        let m = self.get(main)?;
        let set = m.parent.and_then(|p| self.get(p)).filter(|p| p.kind == NodeKind::ComponentSet);
        Some(set.unwrap_or(m).name.clone())
    }

    /// The instances (placed by hand) that the changes to `touched` can make stale, in the order
    /// to bring them up to date: those inside a main before the instances of that main. With a
    /// [`Delta`] where only look properties of their main's layers changed: what
    /// [`Doc::instance_delta_writes`] needs. `sources_only` (after layout): only
    /// changes inside mains count, and sizes layout gave instances or frames in them (their
    /// layers' places follow); the rest of what auto layout did inside an instance is its own.
    /// `structural`: layers created or moved and parents that gained or lost layers; `updated`:
    /// the properties set per layer.
    pub(crate) fn stale_instances(
        &self,
        touched: &[NodeId],
        sources_only: bool,
        structural: &IdMap<()>,
        updated: &BTreeMap<NodeId, Vec<crate::PropPath>>,
    ) -> Vec<(NodeId, Option<Rc<Delta>>)> {
        // Per layer climbed: the main it is in and the instance placed by hand it is in.
        let mut scope: IdMap<(Option<NodeId>, Option<NodeId>)> = IdMap::default();
        // Changed mains, with the touched layers in each; instances changed themselves.
        let mut in_main: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
        let mut whole: Vec<NodeId> = vec![];
        let mut dirty: IdMap<bool> = IdMap::default(); // instance → copied anew (vs. a delta)
        for &t in touched {
            let Some(n) = self.get(t) else { continue };
            // Its name is its variants' instances' name (and the only thing they take from it).
            if n.kind == NodeKind::ComponentSet && updated.get(&t).is_some_and(|ps| ps.iter().any(|p| p == "name")) {
                whole.extend(self.children(t));
            }
            // Layout resized an instance, or a frame in one, whose layers its constraints place.
            if sources_only
                && n.auto_layout.is_none()
                && !self.children(t).is_empty()
                && let Some(outer) = self.outer_instance(t)
            {
                dirty.insert(outer, true);
            }
            let (main, inst) = self.scope_of(t, &mut scope);
            if let Some(m) = main {
                in_main.entry(m).or_default().push(t);
            }
            if let (Some(i), false) = (inst, sources_only) {
                dirty.insert(i, true);
            }
        }
        // The main each instance sits in (instances share parents: each parent climbed once).
        let mut homes: IdMap<Option<NodeId>> = IdMap::default();
        let mut home = |i: NodeId| -> Option<NodeId> {
            let p = self.get(i)?.parent?;
            *homes.entry(p).or_insert_with(|| self.enclosing_component(p))
        };
        // Everything downstream: the instances of changed mains, the mains those sit in, ….
        // A delta reaches a main's instances placed by hand, in mains or not, and what it changes
        // in a main reaches that main's instances as its own delta (`nested_delta`); a copy of
        // an instance of the main inside another instance follows that instance's main. The
        // rest (and every instance of a main reached whole) are copied anew.
        let mut queue: Vec<(NodeId, Option<Delta>)> = whole.into_iter().map(|m| (m, None)).collect();
        for (m, ts) in &in_main {
            queue.push((*m, self.delta(*m, ts, structural, updated)));
        }
        queue.extend(dirty.keys().filter_map(|i| home(*i)).map(|h| (h, None)));
        let mut deltas: IdMap<Rc<Delta>> = IdMap::default(); // instance → what reaches it
        let mut reached: IdMap<Option<Delta>> = IdMap::default(); // main → its delta (None: whole)
        while let Some((m, delta)) = queue.pop() {
            // Only what is new about the main goes on to its instances.
            let fresh = match (reached.get_mut(&m), delta) {
                (Some(None), _) => continue,
                (Some(Some(had)), Some(delta)) => {
                    let new: Delta = delta.into_iter().filter(|c| !had.contains(c)).collect();
                    if new.is_empty() {
                        continue;
                    }
                    had.extend(new.iter().cloned());
                    Some(new)
                }
                (_, delta) => {
                    reached.insert(m, delta.clone());
                    delta
                }
            };
            let fresh = fresh.map(Rc::new);
            for u in self.users_of(&Ref::Component(m)) {
                if fresh.is_some() && self.copies_instance_of(u, m) {
                    continue;
                }
                let Some(outer) = self.outer_instance(u) else { continue };
                if let Some(delta) = fresh.as_ref().filter(|_| outer == u) {
                    if dirty.get(&u) != Some(&true) {
                        dirty.insert(u, false);
                        // Reached twice (rarely): both, in one.
                        match deltas.get_mut(&u) {
                            Some(had) => *had = Rc::new(had.iter().chain(delta.iter()).cloned().collect()),
                            None => _ = deltas.insert(u, Rc::clone(delta)),
                        }
                    }
                    if let Some(h) = home(u) {
                        queue.push((h, self.nested_delta(u, delta)));
                    }
                } else if dirty.get(&outer) != Some(&true) {
                    dirty.insert(outer, true);
                    deltas.remove(&outer);
                    if let Some(h) = home(outer) {
                        queue.push((h, None));
                    }
                }
            }
        }
        let mut dirty: Vec<NodeId> = dirty.into_keys().collect();
        dirty.sort_unstable();
        // Order: an instance after the stale instances inside the mains it copies from. Nothing
        // copies from an instance outside mains: those go last, as they are.
        let mut inside: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
        for &i in &dirty {
            if let Some(h) = home(i) {
                inside.entry(h).or_default().push(i);
            }
        }
        let with_delta = |i: NodeId| (i, deltas.get(&i).cloned());
        if inside.is_empty() {
            return dirty.into_iter().map(with_delta).collect();
        }
        // An instance brought up to date by its delta reads only its changes' sources: it comes
        // after the stale instances holding them. Any other reads its whole main.
        let in_mains: IdMap<()> = inside.values().flatten().map(|i| (*i, ())).collect();
        let deps = |i: NodeId| match deltas.get(&i) {
            Some(d) => d.iter().filter_map(|c| c.holder).filter(|h| *h != i && in_mains.contains_key(h)).collect(),
            None => self.instance_deps(i, &inside),
        };
        let mut order = Vec::with_capacity(dirty.len());
        let mut state: IdMap<bool> = IdMap::default(); // false = visiting, true = done
        let mut stack: Vec<(NodeId, Vec<NodeId>)> = vec![];
        for &start in dirty.iter().filter(|i| in_mains.contains_key(i)) {
            if state.contains_key(&start) {
                continue;
            }
            state.insert(start, false);
            stack.push((start, deps(start)));
            while let Some((i, pending)) = stack.last_mut() {
                match pending.pop() {
                    Some(j) if !state.contains_key(&j) => {
                        state.insert(j, false);
                        stack.push((j, deps(j)));
                    }
                    Some(_) => {}
                    None => {
                        state.insert(*i, true);
                        order.push(with_delta(*i));
                        stack.pop();
                    }
                }
            }
        }
        order.extend(dirty.into_iter().filter(|i| !in_mains.contains_key(i)).map(with_delta));
        order
    }

    /// The main `id` is in and the instance placed by hand it is in (nearest), climbing once
    /// per layer for all the touched layers (`memo`).
    fn scope_of(
        &self,
        id: NodeId,
        memo: &mut IdMap<(Option<NodeId>, Option<NodeId>)>,
    ) -> (Option<NodeId>, Option<NodeId>) {
        let mut chain = vec![];
        let mut found = (None, None);
        let mut at = Some(id);
        while let Some(a) = at {
            if let Some(known) = memo.get(&a) {
                found = *known;
                break;
            }
            chain.push(a);
            at = self.get(a).and_then(|n| n.parent);
        }
        for a in chain.into_iter().rev() {
            let n = self.get(a).expect("climbed");
            if n.kind == NodeKind::Component {
                found.0 = Some(a);
            }
            if n.kind == NodeKind::Instance && n.instance_source.is_none() {
                found.1 = Some(a);
            }
            memo.insert(a, found);
        }
        found
    }

    /// When the changes to main `main` (its layers `touched`) only set plain look properties
    /// of its own layers — no layers added, moved or removed, nothing bound, styled or wired to
    /// a property, nothing that moves or sizes anything: what changed, per layer.
    fn delta(
        &self,
        main: NodeId,
        touched: &[NodeId],
        structural: &IdMap<()>,
        updated: &BTreeMap<NodeId, Vec<crate::PropPath>>,
    ) -> Option<Delta> {
        let mut out = Delta::default();
        for &t in touched {
            if structural.contains_key(&t) {
                return None;
            }
            let n = self.get(t)?;
            if n.instance_source.is_some()
                || n.bound_variables.is_some()
                || n.styles.is_some()
                || n.component_property_references.is_some()
            {
                return None;
            }
            // A layer of the main itself, not inside a nested instance's slot.
            if t != main
                && self
                    .ancestors(t)
                    .take_while(|a| *a != main)
                    .any(|a| self.get(a).is_some_and(|n| n.kind == NodeKind::Instance))
            {
                return None;
            }
            let mut keys: Vec<usize> = vec![];
            for path in updated.get(&t)? {
                let key = path.split('.').next().unwrap_or(path);
                // The main's resizing is its instances' unless they override it (`inherit_sizing`):
                // a change of it is theirs to follow, which a delta of look properties can't carry.
                if t == main && matches!(&**path, "layout" | "layout.sizingH" | "layout.sizingV") {
                    return None;
                }
                // The main's own place and lock aren't its instances' (their own, Figma).
                if t == main && key != "name" && inherit(key, true) == Inherit::Own {
                    continue;
                }
                let fast = DELTA_KEYS.contains(&key) && !(t == main && key == "name");
                let i = crate::fields::index(key).filter(|_| fast)?;
                if !keys.contains(&i) {
                    keys.push(i);
                }
            }
            if !out.iter().any(|c| c.source == t) {
                out.push(Change::new(t, if t == main { vec![] } else { vec![t] }, keys, None));
            }
        }
        Some(out)
    }

    /// The writes that carry a [`Delta`] of instance `id`'s main to its copies, or `None` when
    /// it can't (a copy isn't where its derived id says, is bound or styled): then the whole
    /// instance is brought up to date.
    pub(crate) fn instance_delta_writes(&self, id: NodeId, delta: &Delta) -> Option<Vec<Write>> {
        let inst = self.get(id)?;
        let data = inst.instance.as_deref()?;
        let mut writes = vec![];
        for ch in delta {
            let s = self.get(ch.source)?;
            let c = self.copy_at(id, &ch.path)?;
            if c.bound_variables.is_some() || c.styles.is_some() {
                return None;
            }
            let kept = if data.overrides.is_empty() {
                &[][..]
            } else {
                data.overrides.get(&ch.key).map(Vec::as_slice).unwrap_or_default()
            };
            let changed: Vec<usize> = ch
                .keys
                .iter()
                .copied()
                .filter(|&i| !kept.iter().any(|u| u == crate::fields::KEYS[i]) && !crate::fields::SAME[i](c, s))
                .collect();
            if !changed.is_empty() {
                writes.push(Write::Copy { id: c.id, keys: changed, from: ch.source });
            }
        }
        Some(writes)
    }

    /// The copy at `path` in `id`, an instance placed by hand (`id` itself for an empty path), if
    /// it is where its derived id says (copies the pass made have ids derived from their path).
    fn copy_at(&self, id: NodeId, path: &[NodeId]) -> Option<&Node> {
        if path.is_empty() {
            return self.get(id);
        }
        let c = self.get(path_id(id, path, 0)).filter(|c| c.instance_source.as_deref() == Some(path))?;
        // In `id`, and not in another instance placed by hand on the way up (in its slot).
        let mut p = c.parent?;
        while p != id {
            p = self.get(p).filter(|n| n.kind != NodeKind::Instance || n.instance_source.is_some())?.parent?;
        }
        Some(c)
    }

    /// What `delta` (of instance `id`'s main) changes in the main `id` is placed in, as that
    /// main's delta: the same properties of `id`'s copies, one level further down. `None` when a
    /// copy can't carry it (see [`Doc::delta`]): then that main's instances are copied anew.
    fn nested_delta(&self, id: NodeId, delta: &Delta) -> Option<Delta> {
        delta
            .iter()
            .map(|ch| {
                let c = self.copy_at(id, &ch.path)?;
                if c.bound_variables.is_some() || c.styles.is_some() || c.component_property_references.is_some() {
                    return None;
                }
                let path = std::iter::once(id).chain(ch.path.iter().copied()).collect();
                Some(Change::new(c.id, path, ch.keys.clone(), Some(id)))
            })
            .collect()
    }

    /// Whether copy `u` (an instance of `m` inside another instance) copies an instance of `m`
    /// in its outer instance's main: then what changes in `m` reaches it through that main.
    fn copies_instance_of(&self, u: NodeId, m: NodeId) -> bool {
        let Some(path) = self.get(u).and_then(|n| n.instance_source.as_deref()) else { return false };
        let Some((&first, rest)) = path.split_first() else { return false };
        // The source: the main's own layer, or the copy inside its instance `first` (as
        // `check_copies` finds it).
        let src = if rest.is_empty() { self.get(first) } else { self.copy_at(first, rest) };
        src.and_then(|s| s.instance.as_deref()).is_some_and(|d| d.component_id == m)
    }

    /// The stale instances (of `inside`: main → stale instances in it) that instance `i` copies
    /// from: those in its main and in the mains of the instances nested in it.
    fn instance_deps(&self, i: NodeId, inside: &BTreeMap<NodeId, Vec<NodeId>>) -> Vec<NodeId> {
        if inside.is_empty() {
            return vec![];
        }
        let mut mains: BTreeSet<NodeId> = BTreeSet::new();
        for d in self.subtree(i) {
            if let Some(data) = self.get(d).and_then(|n| n.instance.as_ref()) {
                mains.insert(data.component_id);
                // Instance-swap property values name components too.
                for v in data.component_properties.values() {
                    if let ComponentPropertyValue::String(s) = v
                        && let Ok(id) = s.parse()
                    {
                        mains.insert(id);
                    }
                }
            }
        }
        mains.iter().filter_map(|m| inside.get(m)).flatten().copied().filter(|j| *j != i).collect()
    }

    /// What brings instance `id` (placed by hand) up to date with its main, its property values
    /// and its overrides. Empty when it is, or when its main is missing.
    pub(crate) fn instance_writes(&self, id: NodeId) -> Vec<Write> {
        let Some(inst) = self.get(id) else { return vec![] };
        let Some(data) = inst.instance.as_deref() else { return vec![] };
        let Some(main) = self.get(data.component_id).filter(|m| m.kind == NodeKind::Component) else {
            return vec![];
        };
        // The instance's layers now, by path (the first, should two claim one path).
        let layers = self.materialized(id);
        let mut stored: ByPath = HashMap::with_capacity_and_hasher(layers.len() + 1, Default::default());
        for n in &layers {
            let path = n.instance_source.as_deref().expect("materialized");
            stored.entry(Cow::Borrowed(path)).or_insert(n);
        }
        stored.insert(Cow::Borrowed(&[]), inst);
        let stored = Rc::new(stored);
        let level = Rc::new(Level::new(&[], &data.overrides, Rc::clone(&stored)));

        // The instance itself: its own place, everything else from its main, but its overrides.
        let kept = level.units(&[]);
        let mut root: Cow<Node> = Cow::Borrowed(inst);
        rebase(&mut root, main, inherited(true), kept);
        inherit_sizing(&mut root, main, kept);
        if !kept.iter().any(|u| u == "name") {
            let name = self.instance_name(main.id).unwrap_or_default();
            if root.name != name {
                root.to_mut().name = name;
            }
        }
        let parent_al =
            inst.parent.and_then(|p| self.get(p)).is_some_and(|p| p.auto_layout.is_some() && p.kind.is_frame_like());
        // Its size: its own if overridden, else its main's (auto layout may own it).
        let mut size = if kept.iter().any(|u| u == "size") { inst.size } else { main.size };
        keep_owned(&root, &mut size, Some(inst), parent_al);
        if root.size != size {
            root.to_mut().size = size;
        }
        if root.bound_variables.is_some() || root.styles.is_some() {
            let own = root.explicit_variable_modes.clone();
            self.resolve_cow(&mut root, &ModeScope { chain: own.iter().collect(), anchor: inst.parent });
        }

        let mut b = Builder {
            doc: self,
            stored: &stored,
            anchor: inst.parent,
            root_modes: root.explicit_variable_modes.clone(),
            out: Vec::with_capacity(layers.len()),
        };
        let cx = Cx {
            prefix: vec![],
            levels: vec![level],
            props: Rc::new(data.component_properties.clone()),
            owner: None,
            passed: None,
        };
        let geo = Geo { from: main.size, to: root.size, auto_layout: root.auto_layout.is_some() };
        b.walk(main, &cx, None, geo);
        let out = std::mem::take(&mut b.out);
        self.write_instance(inst, root, out, &layers)
    }

    /// The ops of [`Doc::instance_writes`], as a transaction holds them.
    pub(crate) fn instance_ops(&self, id: NodeId) -> Vec<Op> {
        let mut ops = vec![];
        for w in self.instance_writes(id) {
            match w {
                Write::Op(op) => ops.push(op),
                Write::Node(n, keys) => ops.extend(
                    keys.into_iter().map(|i| Op::set_json(n.id, crate::fields::KEYS[i], crate::fields::GET[i](&n))),
                ),
                Write::Copy { id, keys, from } => {
                    let from = self.get(from).expect("a source layer");
                    ops.extend(
                        keys.into_iter().map(|i| Op::set_json(id, crate::fields::KEYS[i], crate::fields::GET[i](from))),
                    );
                }
            }
        }
        ops
    }

    /// Store `n`'s bound and styled values, copying it only if one changes.
    fn resolve_cow(&self, n: &mut Cow<'_, Node>, scope: &ModeScope) {
        if self.resolves_to_new_values(n, scope) {
            self.resolve_in_place(n.to_mut(), scope);
        }
    }

    /// What makes instance `inst` hold `root` and `out`.
    fn write_instance(&self, inst: &Node, root: Cow<Node>, out: Vec<Expected>, layers: &[&Node]) -> Vec<Write> {
        let mut writes = vec![];
        if let Cow::Owned(root) = root {
            write_node(inst, root, &mut writes);
        }
        let mut ids: Vec<NodeId> = Vec::with_capacity(out.len());
        let mut kept: IdMap<()> = IdMap::default();
        let mut minted: IdMap<()> = IdMap::default();
        for x in out {
            let parent = x.parent.map_or(inst.id, |i| ids[i]);
            match x.stored {
                Some(s) => {
                    let index = &x.node.index;
                    if s.parent != Some(parent) || s.index != *index {
                        writes.push(Write::Op(Op::Move { id: s.id, parent, index: index.clone() }));
                    }
                    if let Cow::Owned(mut n) = x.node {
                        n.parent = Some(parent);
                        write_node(s, n, &mut writes);
                    }
                    kept.insert(s.id, ());
                    ids.push(s.id);
                }
                None => {
                    let mut n = x.node.into_owned();
                    n.parent = Some(parent);
                    n.id = self.derived_id(inst.id, x.path.as_deref().unwrap_or_default(), &minted);
                    minted.insert(n.id, ());
                    kept.insert(n.id, ());
                    ids.push(n.id);
                    writes.push(Write::Op(Op::create(n)));
                }
            }
        }
        // Layers it no longer has (whose parent stays: the rest go with them).
        for l in layers {
            if !kept.contains_key(&l.id) && l.parent.is_some_and(|p| p == inst.id || kept.contains_key(&p)) {
                writes.push(Write::Op(Op::Delete { id: l.id }));
            }
        }
        writes
    }

    /// The copied layers inside instance `id` (or inside a copied layer), parents first — not
    /// slot content, which is the instance's own (with whatever instances it holds).
    pub(crate) fn materialized(&self, id: NodeId) -> Vec<&Node> {
        let mut out = vec![];
        let mut stack: Vec<NodeId> = self.children(id).iter().rev().copied().collect();
        while let Some(c) = stack.pop() {
            let Some(n) = self.get(c) else { continue };
            if n.instance_source.is_some() {
                out.push(n);
                stack.extend(self.children(c).iter().rev());
            }
        }
        out
    }

    /// A free id for the layer at `path` of `instance`, the same for the same layer wherever
    /// the pass runs (see [`DERIVED_SESSIONS`]).
    fn derived_id(&self, instance: NodeId, path: &[NodeId], minted: &IdMap<()>) -> NodeId {
        // A salt steps past the (rare) taken one.
        (0u32..)
            .map(|salt| path_id(instance, path, salt))
            .find(|id| self.get(*id).is_none() && !minted.contains_key(id))
            .expect("an id is free")
    }

    /// Every instance holds what its main, property values and overrides say. For tests and
    /// debugging (a stale instance is an instance-pass bug).
    pub fn check_instances(&self) -> Result<(), String> {
        for n in self.document().nodes.values() {
            if n.kind == NodeKind::Instance && n.instance_source.is_none() {
                let ops = self.instance_ops(n.id);
                if let Some(op) = ops.first() {
                    let what = match op {
                        Op::Set { id, path, value, .. } => format!("{id}.{path} should be {value}"),
                        Op::Create { node } => format!("{:?} is missing", node.instance_source),
                        Op::Delete { id } => format!("{id} shouldn't be there"),
                        Op::Move { id, parent, .. } => format!("{id} should be in {parent}"),
                    };
                    return Err(format!("instance {} is stale ({} ops): {what}", n.id, ops.len()));
                }
            }
        }
        Ok(())
    }
}

impl<'d> Builder<'d> {
    /// Build the copies of `base`'s children (a layer of the source tree) under the expected
    /// layer `parent`.
    fn walk(&mut self, base: &'d Node, cx: &Cx<'d>, parent: Option<usize>, geo: Geo) {
        let doc = self.doc;
        let (outer, inner) = cx.levels.split_last().expect("the outermost instance's level");
        for &c in doc.children(base.id) {
            let Some(s) = doc.get(c) else { continue };
            // Its path: the instance's, then its own (or its source's, inside a nested instance
            // of the source tree, after that instance's id).
            let mut path = Vec::with_capacity(cx.prefix.len() + 1 + s.instance_source.as_ref().map_or(0, Vec::len));
            path.extend_from_slice(&cx.prefix);
            match &s.instance_source {
                None => path.push(s.id),
                Some(src) => {
                    path.extend(cx.owner);
                    path.extend_from_slice(src);
                }
            }
            let stored = self.stored.get(path.as_slice()).copied().filter(|st| st.kind == s.kind);
            let kept = outer.units(&path);
            let mut e: Cow<'d, Node> = match stored {
                // The layer as it is, brought to its source's values but the overridden ones.
                Some(st) => {
                    let mut e = Cow::Borrowed(st);
                    rebase(&mut e, s, inherited(false), kept);
                    e
                }
                None => {
                    let mut n = s.clone();
                    n.instance_source = Some(path.clone());
                    n.library = None;
                    Cow::Owned(n)
                }
            };
            if s.index != e.index {
                e.to_mut().index.clone_from(&s.index);
            }
            if s.instance_source.is_none() {
                apply_props(&mut e, s, &cx.props, doc, kept);
            }
            // Overrides of instances in between (a nested instance rebuilt with its overrides).
            let mut sized = kept.iter().any(|u| u == "size");
            for l in inner {
                let units = l.units(&path);
                if let (false, Some(src)) = (units.is_empty(), l.values.get(path.as_slice())) {
                    for u in units.iter().filter(|u| !kept.contains(u)) {
                        copy_unit(e.to_mut(), src, u);
                        sized |= u == "size";
                    }
                }
            }
            place(&mut e, s, geo, stored, sized);
            let mut source: &'d Node = s;
            let mut sub: Option<Cx<'d>> = None;
            if s.kind == NodeKind::Instance {
                // A nested instance whose component or property values the instance changes is
                // built from its own main; otherwise its layers are copied as they are.
                let passed = Rc::new(Passed { up: cx.passed.clone(), path: path.clone(), node: s });
                let mut next = Cx {
                    owner: if s.instance_source.is_none() { Some(s.id) } else { cx.owner },
                    passed: Some(Rc::clone(&passed)),
                    ..cx.clone()
                };
                if let Some(main) = self.rebuilt_main(&e, s) {
                    self.rebuild(&mut e, s, main, &path, cx, &mut next);
                    source = main;
                }
                sub = Some(next);
            }
            let mut size = e.size;
            keep_owned(&e, &mut size, stored, geo.auto_layout);
            if e.size != size {
                e.to_mut().size = size;
            }
            if e.bound_variables.is_some() || e.styles.is_some() {
                let own = e.explicit_variable_modes.clone();
                let chain = self.modes_chain(parent, own.as_ref());
                doc.resolve_cow(&mut e, &ModeScope { chain, anchor: self.anchor });
            }
            let child_geo = Geo { from: source.size, to: e.size, auto_layout: e.auto_layout.is_some() };
            let path = stored.is_none().then_some(path);
            self.out.push(Expected { parent, stored, path, node: e });
            let at = self.out.len() - 1;
            if !doc.children(source.id).is_empty() {
                self.walk(source, sub.as_ref().unwrap_or(cx), Some(at), child_geo);
            }
        }
    }

    /// The main to build nested instance copy `e` (of source layer `s`) from, when the instance
    /// changed its component or property values (and that main exists).
    fn rebuilt_main(&self, e: &Node, s: &Node) -> Option<&'d Node> {
        let (now, was) = (e.instance.as_deref()?, s.instance.as_deref()?);
        if now.component_id == was.component_id && now.component_properties == was.component_properties {
            return None;
        }
        self.doc.get(now.component_id).filter(|m| m.kind == NodeKind::Component)
    }

    /// Make `e` (a nested instance copy at `path`) an instance of `main` with its new property
    /// values, and `next` what its layers are built with.
    fn rebuild(
        &self,
        e: &mut Cow<'d, Node>,
        s: &'d Node,
        main: &'d Node,
        path: &[NodeId],
        cx: &Cx<'d>,
        next: &mut Cx<'d>,
    ) {
        let doc = self.doc;
        let same_main = s.instance.as_ref().is_some_and(|w| w.component_id == main.id);
        if !same_main {
            // The swapped-in main's look, name and size (unless overridden by the instance; the
            // old main's overrides don't apply to it).
            let kept: Vec<String> = cx.levels.iter().flat_map(|l| l.units(path).iter().cloned()).collect();
            let keys: Vec<usize> = inherited(true)
                .iter()
                .copied()
                .filter(|&i| !matches!(crate::fields::KEYS[i], "size" | "name"))
                .collect();
            rebase(e, main, &keys, &kept);
            let name = doc.instance_name(main.id).unwrap_or_default();
            if !kept.iter().any(|u| u == "name") && e.name != name {
                e.to_mut().name = name;
            }
            if !kept.iter().any(|u| u == "size") && e.size != main.size {
                e.to_mut().size = main.size;
            }
            if e.instance.as_ref().is_some_and(|i| !i.overrides.is_empty()) {
                e.to_mut().instance.as_mut().expect("checked").overrides.clear();
            }
        }
        next.levels = if same_main { self.base_levels(next.passed.as_deref(), cx, s) } else { vec![] };
        next.levels.extend(cx.levels.iter().cloned());
        next.prefix = path.to_vec();
        next.props = Rc::new(e.instance.as_ref().map(|i| i.component_properties.clone()).unwrap_or_default());
        next.owner = None;
        next.passed = None;
    }

    /// The overrides of the instances in the source tree on the way down to `s` (and of `s`),
    /// innermost first, with `s`'s layers in the source as their values: what a nested instance
    /// rebuilt from its own main (new property values) keeps.
    fn base_levels(&self, passed: Option<&Passed<'d>>, cx: &Cx<'d>, s: &'d Node) -> Vec<Rc<Level<'d>>> {
        let doc = self.doc;
        // `s`'s layers in the source, by full path.
        let anchor = if s.instance_source.is_none() { Some(s.id) } else { cx.owner };
        let mut values: ByPath = HashMap::default();
        for n in doc.materialized(s.id) {
            let src = n.instance_source.as_ref().expect("materialized");
            let path: Vec<NodeId> = cx.prefix.iter().copied().chain(anchor).chain(src.iter().copied()).collect();
            values.entry(Cow::Owned(path)).or_insert(n);
        }
        let values = Rc::new(values);
        let mut out = vec![];
        let mut at = passed;
        while let Some(p) = at {
            if let Some(i) = &p.node.instance {
                out.push(Rc::new(Level::new(&p.path, &i.overrides, Rc::clone(&values))));
            }
            at = p.up.as_deref();
        }
        out
    }

    /// The explicit modes of a layer (`own`) and the layers above it in the instance, innermost
    /// first.
    fn modes_chain<'a>(
        &'a self,
        parent: Option<usize>,
        own: Option<&'a BTreeMap<NodeId, ModeId>>,
    ) -> Vec<&'a BTreeMap<NodeId, ModeId>> {
        let mut chain: Vec<&BTreeMap<NodeId, ModeId>> = own.into_iter().collect();
        let mut up = parent;
        while let Some(i) = up {
            chain.extend(self.out[i].node.explicit_variable_modes.iter());
            up = self.out[i].parent;
        }
        chain.extend(self.root_modes.as_ref());
        chain
    }
}

/// Component property values of the instance on its main's layer `s` (copied to `e`): a text
/// property gives the characters, a boolean the visibility, an instance swap the component —
/// unless the outermost instance overrides that (`kept`).
fn apply_props(
    e: &mut Cow<'_, Node>,
    s: &Node,
    props: &BTreeMap<String, ComponentPropertyValue>,
    doc: &Doc,
    kept: &[String],
) {
    let Some(refs) = s.component_property_references.as_deref() else { return };
    if props.is_empty() {
        return;
    }
    let get = |k: &Option<String>| k.as_ref().and_then(|k| props.get(k));
    let free = |u: &str| !kept.iter().any(|k| k == u);
    if let Some(ComponentPropertyValue::Boolean(b)) = get(&refs.visible)
        && e.visible != *b
        && free("visible")
    {
        e.to_mut().visible = *b;
    }
    if let Some(ComponentPropertyValue::String(t)) = get(&refs.characters)
        && e.text.as_ref().is_some_and(|x| x.characters != *t)
        && free("text.characters")
    {
        // A property's text is plain (Figma): the source's ranges don't fit it.
        let text = e.to_mut().text.as_mut().expect("checked");
        text.characters.clone_from(t);
        text.runs.clear();
        text.paragraphs.clear();
    }
    if let Some(ComponentPropertyValue::String(c)) = get(&refs.main_component)
        && let Ok(id) = c.parse::<NodeId>()
        && doc.get(id).is_some_and(|m| m.kind == NodeKind::Component)
        && e.instance.as_ref().is_some_and(|i| i.component_id != id)
        && free("instance.componentId")
    {
        e.to_mut().instance.as_mut().expect("checked").component_id = id;
    }
}

/// Place copy `e` of source layer `s`: where auto layout places it, as it is now (the layout
/// pass will); else by its constraints when its parent's size differs from the source's. Its
/// size is the source's, or the one the constraints give, unless an instance overrides it
/// (`sized`: `e` holds that size).
fn place(e: &mut Cow<'_, Node>, s: &Node, geo: Geo, stored: Option<&Node>, sized: bool) {
    let in_flow = geo.auto_layout && !s.layout.is_some_and(|l| l.absolute);
    let (mut transform, mut size) = (s.transform, s.size);
    if in_flow {
        if let Some(st) = stored {
            transform = st.transform;
        }
    } else if geo.from != geo.to {
        let bx = s.transform.bounds_of(s.size);
        let to = constrained_box(geo.from, geo.to, bx, s.constraints.unwrap_or_default());
        (transform, size) = placed(s, bx, to);
    }
    if sized {
        size = e.size;
    }
    keep_owned(e, &mut size, stored, geo.auto_layout);
    if e.transform != transform || e.size != size {
        let n = e.to_mut();
        (n.transform, n.size) = (transform, size);
    }
}

/// The sizes auto layout and text sizing own (they follow from content and the parent: the
/// layout pass works them out) stay as they are on `stored`.
fn keep_owned(e: &Node, size: &mut Size, stored: Option<&Node>, parent_al: bool) {
    let Some(st) = stored else { return };
    let (h, v) = sizing_of(e);
    let absolute = e.layout.is_some_and(|l| l.absolute);
    let owned = |s: Sizing| match s {
        Sizing::Fixed => false,
        Sizing::Hug => e.auto_layout.is_some() || e.text.is_some(),
        Sizing::Fill => parent_al && !absolute,
    };
    let (mut w, mut h) = (owned(h), owned(v));
    // Text measures itself whatever its rotation (`layout::text_ops`).
    if let Some(t) = &e.text {
        w |= t.resize == vangogh_schema::TextResize::AutoWidth;
        h |= t.resize != vangogh_schema::TextResize::Fixed;
    }
    if w {
        size.w = st.size.w;
    }
    if h {
        size.h = st.size.h;
    }
}

/// Give instance root `e` its main's resizing (hug, fill, fixed) on each axis the instance
/// doesn't override (`kept`: units `layout.sizingH`, `layout.sizingV`).
fn inherit_sizing(e: &mut Cow<'_, Node>, main: &Node, kept: &[String]) {
    let (want, have) = (main.layout.unwrap_or_default(), e.layout.unwrap_or_default());
    let own = |unit: &str| kept.iter().any(|u| u == unit);
    let h = if own("layout.sizingH") { have.sizing_h } else { want.sizing_h };
    let v = if own("layout.sizingV") { have.sizing_v } else { want.sizing_v };
    if (h, v) != (have.sizing_h, have.sizing_v) {
        let l = e.to_mut().layout.get_or_insert_with(Default::default);
        (l.sizing_h, l.sizing_v) = (h, v);
    }
}

/// Rewrite layer `have` as `want` if they differ.
fn write_node(have: &Node, want: Node, writes: &mut Vec<Write>) {
    let keys: Vec<usize> = (0..crate::fields::KEYS.len()).filter(|&i| !crate::fields::SAME[i](have, &want)).collect();
    if !keys.is_empty() {
        writes.push(Write::Node(Box::new(want), keys));
    }
}
