//! Definitions from other files (D31): a library's components, variables and styles, or what
//! layers pasted from another file use. The receiving file keeps its own copies in
//! `Definitions`, each tagged with where it came from (`library {fileKey, key, version}`), so
//! every file stays whole and renders offline. Commands: `library.enable` / `library.disable`
//! (the file's list of libraries), `library.import` (copy items in), `library.update` (bring
//! copied items to a newer published version: one undoable step; instances follow).
//!
//! A copy's id is derived from the source file and the id there ([`vangogh_doc::library_id`]): the
//! same item copied again — by another paste, an update, another replica — is the same node.
//! Items the source itself had from a library keep their ids (derived from their origin
//! already), so a library item is one node wherever it travelled from.

use crate::variables::definitions;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use vangogh_doc::{Doc, Op, library_id};
use vangogh_schema::{
    CollectionData, EnabledLibrary, LibraryRef, ModeId, Node, NodeId, NodeKind, ROOT_ID, VariableData,
};

pub fn register(r: &mut Registry) {
    r.register(
        "library.enable",
        "Enable library",
        "Make a published library's components, variables and styles available in this file (Figma's \
         Libraries ▸ enable). Nothing is copied until it is used.",
        enable,
    );
    r.register(
        "library.disable",
        "Disable library",
        "Stop offering a library in this file. What the file already uses from it stays (its own copies).",
        disable,
    );
    r.register(
        "library.import",
        "Import from library",
        "Copy definitions of another file (a library's published items and what they use, as the server \
         gives them) into this file's Definitions, tagged with where they came from. Items the file has \
         already are left as they are (library.update brings them up to date).",
        import_command,
    );
    r.register(
        "library.setHidden",
        "Hide when publishing",
        "Hide main components, component sets or styles from this file's library (Figma's Hide when publishing; \
         they stay usable here), or show them again. Variables and collections: variable.setHidden. A name \
         starting with . or _ hides an item too.",
        set_hidden,
    );
    r.register(
        "library.update",
        "Update library items",
        "Bring items this file copied from a library to the version given (all of them, or `items` by key), \
         in one undoable step: their instances, bound layers and styled layers follow.",
        update,
    );
}

/// The kinds a file defines for others to use.
pub(crate) fn defines(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::VariableCollection
            | NodeKind::Variable
            | NodeKind::Style
            | NodeKind::Component
            | NodeKind::ComponentSet
    )
}

/// Definitions of another file as they are to be here.
pub(crate) struct Incoming {
    /// Source id → id here.
    pub(crate) map: HashMap<NodeId, NodeId>,
    /// The copies, in the source's order (parents first). A root's parent is the file's
    /// Definitions, filled in when it is created.
    nodes: Vec<Node>,
    /// Where each copy is in `nodes`, by its id here.
    at: HashMap<NodeId, usize>,
    /// Ids here of the roots (sets, lone mains, collections, styles; variables whose collection
    /// isn't among them).
    roots: BTreeSet<NodeId>,
    /// Collections (ids here) the change brings to the version these are: what comes in keeps
    /// its modes of them. Those of any other collection the file has fit the file's copy.
    moving: BTreeSet<NodeId>,
}

/// `nodes` (definitions of file `file_key` at `version`, as `Doc::definitions_closure` lists
/// them) named and tagged as they are to be here.
pub(crate) fn incoming(nodes: &[Node], file_key: &str, version: &str) -> Result<Incoming, CommandError> {
    if file_key.trim().is_empty() || version.trim().is_empty() {
        return Err(CommandError::invalid("a library needs its file and version"));
    }
    let by_id: HashMap<NodeId, &Node> = nodes.iter().map(|n| (n.id, n)).collect();
    if by_id.len() != nodes.len() {
        return Err(CommandError::invalid("definitions must have unique ids"));
    }
    let root = |n: &Node| n.parent.is_none_or(|p| !by_id.contains_key(&p));
    if let Some(n) = nodes.iter().find(|n| root(n) && !defines(n.kind)) {
        return Err(CommandError::invalid(format!("{} is a {:?}, not a definition", n.id, n.kind)));
    }
    // Whether a node belongs to an item the source had from a library (ids kept).
    let from_library = |n: &Node| {
        std::iter::successors(Some(n), |x| x.parent.and_then(|p| by_id.get(&p).copied())).any(|x| x.library.is_some())
    };
    let map: HashMap<NodeId, NodeId> =
        nodes.iter().map(|n| (n.id, if from_library(n) { n.id } else { library_id(file_key, n.id) })).collect();
    let here = |id: NodeId| map.get(&id).copied().unwrap_or(id);
    let mut out = Incoming {
        map: HashMap::new(),
        nodes: vec![],
        at: HashMap::new(),
        roots: BTreeSet::new(),
        moving: BTreeSet::new(),
    };
    for n in nodes {
        let mut c = n.clone();
        c.id = here(n.id);
        c.remap_ids(&here, &swap_keys(n, &|id| by_id.get(&id).copied()));
        if defines(n.kind) {
            let tag = match n.library.as_deref() {
                Some(l) => l.clone(),
                None => LibraryRef { file_key: file_key.into(), key: n.id.to_string(), version: version.into() },
            };
            c.library = Some(Box::new(tag));
        }
        if root(n) {
            out.roots.insert(c.id);
            c.parent = None;
            c.transform = vangogh_schema::Affine::IDENTITY;
            c.screen = None;
        } else {
            c.parent = n.parent.map(here);
        }
        out.at.insert(c.id, out.nodes.len());
        out.nodes.push(c);
    }
    out.map = map;
    Ok(out)
}

/// Which of instance `n`'s property values name a component (instance-swap properties; a text
/// value may look like an id), its main and set found through `lookup` (the nodes it was copied
/// with). A main not among them: the values that name a component among them.
pub(crate) fn swap_keys<'a>(n: &Node, lookup: &dyn Fn(NodeId) -> Option<&'a Node>) -> impl Fn(&str) -> bool + use<'a> {
    let mut keys: BTreeSet<String> = BTreeSet::new();
    if let Some(i) = n.instance.as_deref() {
        match lookup(i.component_id) {
            Some(main) => {
                let set = main.parent.and_then(lookup).filter(|p| p.kind == NodeKind::ComponentSet);
                let defs = set.unwrap_or(main).component.as_ref().map(|c| &c.component_property_definitions);
                keys.extend(
                    defs.into_iter()
                        .flatten()
                        .filter(|(_, d)| d.kind == vangogh_schema::ComponentPropertyType::InstanceSwap)
                        .map(|(k, _)| k.clone()),
                );
            }
            None => keys.extend(i.component_properties.iter().filter_map(|(k, v)| match v {
                vangogh_schema::ComponentPropertyValue::String(s)
                    if s.parse::<NodeId>().ok().and_then(lookup).is_some_and(|c| c.kind == NodeKind::Component) =>
                {
                    Some(k.clone())
                }
                _ => None,
            })),
        }
    }
    move |k: &str| keys.contains(k)
}

/// Whether `have` (a node here) is the copy `want` names: the same kind and, for definitions,
/// the same library item.
fn same_item(have: &Node, want: &Node) -> bool {
    let key = |n: &Node| n.library.as_deref().map(|l| (l.file_key.clone(), l.key.clone()));
    have.kind == want.kind && (!defines(want.kind) || key(have) == key(want))
}

fn clash(have: &Node) -> CommandError {
    CommandError::invalid(format!(
        "{} is already a different layer here ({:?} {:?}); the definitions can't be copied in",
        have.id, have.kind, have.name
    ))
}

/// Give variable `v` one value per mode of `to`, the collection it is to be in, coming from
/// `from` (its modes till now): a mode it has no value for takes its value in the default mode,
/// as a new mode does (`variable.addMode`); a value of a mode that is gone goes.
fn fit_values(v: &mut VariableData, from: &CollectionData, to: &CollectionData) {
    let values = &v.values_by_mode;
    let default = [to.default_mode_id, from.default_mode_id].iter().find_map(|m| values.get(m));
    let Some(default) = default.or_else(|| values.values().next()).cloned() else { return };
    v.values_by_mode = to
        .modes
        .iter()
        .map(|m| (m.mode_id, values.get(&m.mode_id).cloned().unwrap_or_else(|| default.clone())))
        .collect();
}

impl Incoming {
    fn node(&self, id: NodeId) -> Option<&Node> {
        self.at.get(&id).map(|i| &self.nodes[*i])
    }

    /// Node `n` of these as the file is to get it. A file can hold a collection at another
    /// version, with other modes: a variable gets one value per mode the collection has here,
    /// and a layer set to a mode it doesn't have is Auto.
    fn fitted(&self, doc: &Doc, n: &Node) -> Node {
        let mut c = n.clone();
        let here = |col: NodeId| {
            if self.moving.contains(&col) { None } else { doc.get(col)?.variable_collection.as_ref() }
        };
        let parent = n.parent.or_else(|| doc.get(n.id)?.parent);
        if let (Some(v), Some(col)) = (c.variable.as_mut(), parent)
            && let Some(to) = here(col)
        {
            let from = self.node(col).and_then(|n| n.variable_collection.as_ref()).unwrap_or(to);
            fit_values(v, from, to);
        }
        if let Some(mut modes) = c.explicit_variable_modes.take() {
            modes.retain(|col, mode| here(*col).is_none_or(|h| h.has_mode(*mode)));
            c.explicit_variable_modes = (!modes.is_empty()).then_some(modes);
        }
        c
    }

    /// Whether collection `c` has other modes in `doc` than in these.
    fn modes_change(&self, doc: &Doc, c: NodeId) -> bool {
        let modes = |n: Option<&Node>| -> BTreeSet<ModeId> {
            let col = n.and_then(|n| n.variable_collection.as_ref());
            col.into_iter().flat_map(|c| &c.modes).map(|m| m.mode_id).collect()
        };
        modes(doc.get(c)) != modes(self.node(c))
    }

    /// Whether item `n` names modes of a collection `of` picks: a variable of it, or an item with
    /// a layer set to one of its modes.
    fn names_modes_of(&self, n: &Node, of: &dyn Fn(NodeId) -> bool) -> bool {
        if n.kind == NodeKind::Variable {
            return n.parent.is_some_and(of);
        }
        let set = |n: &Node| n.explicit_variable_modes.iter().flatten().any(|(c, _)| of(*c));
        self.subtree(n.id).into_iter().filter_map(|d| self.node(d)).any(set)
    }

    /// The node `id` here and everything under it.
    fn subtree(&self, id: NodeId) -> BTreeSet<NodeId> {
        let mut out = BTreeSet::from([id]);
        for n in &self.nodes {
            if n.parent.is_some_and(|p| out.contains(&p)) {
                out.insert(n.id);
            }
        }
        out
    }

    /// The nodes that `start` (ids here) need, `start` included: a main's whole set, a
    /// variable with its collection (not the collection's other variables), and what those use.
    pub(crate) fn needed(&self, start: &BTreeSet<NodeId>) -> BTreeSet<NodeId> {
        let by_id: HashMap<NodeId, &Node> = self.nodes.iter().map(|n| (n.id, n)).collect();
        let mut out: BTreeSet<NodeId> = BTreeSet::new();
        let mut queue: Vec<NodeId> = start.iter().copied().collect();
        while let Some(id) = queue.pop() {
            let Some(n) = by_id.get(&id) else { continue };
            let whole = match n.kind {
                NodeKind::Component => match n.parent.and_then(|p| by_id.get(&p)) {
                    Some(p) if p.kind == NodeKind::ComponentSet => self.subtree(p.id),
                    _ => self.subtree(id),
                },
                NodeKind::ComponentSet => self.subtree(id),
                _ => BTreeSet::from([id]),
            };
            for d in whole {
                if out.insert(d) {
                    queue.extend(by_id.get(&d).map(|x| vangogh_doc::definitions::uses(x)).unwrap_or_default());
                }
            }
        }
        out
    }
}

/// Create (into `ops`) the copies `inc` names that this file doesn't have yet, of those `want`
/// picks; check that those it has are the same items. Returns the roots created.
pub(crate) fn create_missing(
    ctx: &mut CommandCtx,
    inc: &Incoming,
    want: &dyn Fn(NodeId) -> bool,
    ops: &mut Vec<Op>,
) -> Result<Vec<NodeId>, CommandError> {
    let mut home = None;
    let mut made = vec![];
    for n in &inc.nodes {
        if !want(n.id) {
            continue;
        }
        if let Some(have) = ctx.doc.get(n.id) {
            if !same_item(have, n) {
                return Err(clash(have));
            }
            continue;
        }
        let mut c = inc.fitted(ctx.doc, n);
        if inc.roots.contains(&n.id) {
            let defs = *home.get_or_insert_with(|| definitions(ctx, ops));
            c.parent = Some(defs);
            c.index = ctx.doc.index_for_append(defs);
            made.push(c.id);
        }
        ops.push(Op::create(c));
    }
    Ok(made)
}

/// Another file's definitions, as the server hands them on (`library.import`, a paste from
/// another file, an instance of a library component).
#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct From {
    /// The library's (source) file id.
    pub file: String,
    /// Its published version ("0" for a file that hasn't published).
    pub version: Option<String>,
    /// The definitions: the items and what they use.
    pub definitions: Vec<Node>,
}

impl From {
    /// Copy what this file lacks in (into `ops`); where each source node is here.
    pub(crate) fn import(
        &self,
        ctx: &mut CommandCtx,
        ops: &mut Vec<Op>,
    ) -> Result<HashMap<NodeId, NodeId>, CommandError> {
        let inc = incoming(&self.definitions, &self.file, self.version.as_deref().unwrap_or("0"))?;
        create_missing(ctx, &inc, &|_| true, ops)?;
        Ok(inc.map)
    }
}

/// Where `id` is here: itself, or — from another file (`from`; `id` its id there) — its copy,
/// with what the file lacks copied in first (into `ops`). With the document as it will be after
/// those ops when anything comes in (read the copies from it).
pub(crate) fn bring(
    ctx: &mut CommandCtx,
    from: Option<&From>,
    id: NodeId,
    ops: &mut Vec<Op>,
) -> Result<(NodeId, Option<vangogh_doc::Doc>), CommandError> {
    let Some(f) = from else { return Ok((id, None)) };
    let here = f
        .import(ctx, ops)?
        .get(&id)
        .copied()
        .ok_or_else(|| CommandError::invalid(format!("{id} isn't among the library's definitions")))?;
    Ok((here, imported(ctx, ops)?))
}

/// The document as it will be after `ops` (copies coming in), when there are any: what reads
/// the copies reads them from it.
pub(crate) fn imported(ctx: &CommandCtx, ops: &[Op]) -> Result<Option<vangogh_doc::Doc>, CommandError> {
    if ops.is_empty() {
        return Ok(None);
    }
    let mut d = ctx.doc.clone();
    d.apply(vangogh_doc::Transaction::new(ops.to_vec(), ctx.actor.clone(), "import"))
        .map_err(|e| CommandError::invalid(e.message))?;
    Ok(Some(d))
}

fn import_command(ctx: &mut CommandCtx, a: From) -> CommandResult {
    let inc = incoming(&a.definitions, &a.file, a.version.as_deref().unwrap_or("0"))?;
    let mut ops = vec![];
    let made = create_missing(ctx, &inc, &|_| true, &mut ops)?;
    if ops.is_empty() {
        return Err(CommandError::new("no_op", "this file has these items already"));
    }
    let n = made.len();
    let label = if n == 1 { "Import library item".into() } else { format!("Import {n} library items") };
    Ok(CommandOutput::ops(ops).label(label))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Update {
    /// The library's file id.
    file: String,
    /// The version the definitions are.
    version: String,
    /// The library's definitions at that version: the items and what they use.
    definitions: Vec<Node>,
    /// Only these items (library keys); default: every item of that library the file has.
    items: Option<Vec<String>>,
}

fn update(ctx: &mut CommandCtx, a: Update) -> CommandResult {
    let mut inc = incoming(&a.definitions, &a.file, &a.version)?;
    let ours = |n: &Node| n.library.as_deref().is_some_and(|l| l.file_key == a.file) && ctx.doc.get(n.id).is_some();
    let picked = |n: &Node| {
        let key = |keys: &Vec<String>| n.library.as_deref().is_some_and(|l| keys.contains(&l.key));
        ours(n) && a.items.as_ref().is_none_or(key)
    };
    // The items to update: the library's roots that the file has, and variables picked by key
    // (without the rest of their collection).
    let item = |n: &Node| inc.roots.contains(&n.id) || n.kind == NodeKind::Variable;
    let roots = inc.nodes.iter().filter(|n| inc.roots.contains(&n.id) && picked(n));
    let mut items: BTreeSet<NodeId> = roots.map(|n| n.id).collect();
    let lone = |n: &&Node| item(n) && picked(n) && n.parent.is_none_or(|p| !items.contains(&p));
    let lone: Vec<NodeId> = inc.nodes.iter().filter(lone).map(|n| n.id).collect();
    items.extend(lone);
    if items.is_empty() {
        return Err(CommandError::new("no_op", "this file has none of those items from that library"));
    }
    let count = items.len();
    // What the new versions use: what the file lacks of it comes in first, and the collections
    // it has get their new modes with it (values and layers name them).
    let (updated, needed, moving) = loop {
        let updated: BTreeSet<NodeId> = items.iter().flat_map(|i| inc.subtree(*i)).collect();
        let needed = inc.needed(&updated);
        let of_file = |n: &&Node| n.kind == NodeKind::VariableCollection && needed.contains(&n.id) && ours(n);
        let moving: BTreeSet<NodeId> = inc.nodes.iter().filter(of_file).map(|n| n.id).collect();
        // An item copied at this version already was fitted to the modes the file had
        // ([`Incoming::fitted`]): it comes again when those change.
        let fitted: Vec<NodeId> = inc
            .nodes
            .iter()
            .filter(|n| item(n) && ours(n) && !updated.contains(&n.id))
            .filter(|n| ctx.doc.get(n.id).is_some_and(|have| have.library == n.library))
            .filter(|n| inc.names_modes_of(n, &|c| moving.contains(&c) && inc.modes_change(ctx.doc, c)))
            .map(|n| n.id)
            .collect();
        if fitted.is_empty() {
            break (updated, needed, moving);
        }
        items.extend(fitted);
    };
    inc.moving = moving;
    let inc = inc;
    // The variables of a collection that come at the new version: all of them when it is an item
    // itself, else the picked ones and those the file lacks. The rest stay as they are, as does
    // one the definitions don't list (Figma keeps what a library removed too).
    let comes = |id: NodeId| updated.contains(&id) || (needed.contains(&id) && ctx.doc.get(id).is_none());
    let in_moving = |id: NodeId| inc.node(id).and_then(|n| n.parent).is_some_and(|p| inc.moving.contains(&p));
    let mut ops = auto_where_gone(ctx, &inc, &items);
    let missing = |id: NodeId| needed.contains(&id) && !updated.contains(&id) && !in_moving(id);
    create_missing(ctx, &inc, &missing, &mut ops)?;
    for &root in items.iter().filter(|id| !in_moving(**id)).chain(inc.moving.iter().filter(|id| !items.contains(id))) {
        let have = ctx.doc.get(root).expect("checked");
        let new = inc.node(root).expect("listed");
        if !same_item(have, new) {
            return Err(clash(have));
        }
        let subtree: Vec<Node> = match (&have.variable_collection, &new.variable_collection) {
            (Some(was), Some(now)) => {
                let theirs = inc.nodes.iter().filter(|n| n.parent == Some(root) && comes(n.id));
                let mut all: Vec<Node> = std::iter::once(new).chain(theirs).cloned().collect();
                let coming: BTreeSet<NodeId> = all.iter().map(|n| n.id).collect();
                for v in ctx.doc.children(root).iter().filter(|v| !coming.contains(v)) {
                    let mut v = ctx.doc.get(*v).expect("a child").clone();
                    if let Some(values) = v.variable.as_mut() {
                        fit_values(values, was, now);
                    }
                    all.push(v);
                }
                all
            }
            _ => {
                let inside = inc.subtree(root);
                inc.nodes.iter().filter(|n| inside.contains(&n.id)).map(|n| inc.fitted(ctx.doc, n)).collect()
            }
        };
        ops.extend(vangogh_doc::subtree_ops(ctx.doc, root, &subtree).map_err(CommandError::invalid)?);
    }
    if ops.is_empty() {
        return Err(CommandError::new("no_op", "these items are up to date"));
    }
    let label = if count == 1 { "Update library item".into() } else { format!("Update {count} library items") };
    Ok(CommandOutput::ops(ops).label(label))
}

/// Layers here set to a mode that a collection in `inc.moving` no longer has go back to Auto, as
/// when a mode is removed here (`items`, and what is under them, come as their new versions).
fn auto_where_gone(ctx: &CommandCtx, inc: &Incoming, items: &BTreeSet<NodeId>) -> Vec<Op> {
    let gone: BTreeMap<NodeId, BTreeSet<ModeId>> = inc
        .moving
        .iter()
        .filter_map(|c| {
            let had = ctx.doc.get(*c)?.variable_collection.as_ref()?;
            let now = inc.node(*c)?.variable_collection.as_ref()?;
            Some((*c, had.modes.iter().map(|m| m.mode_id).filter(|m| !now.has_mode(*m)).collect()))
        })
        .collect();
    let replaced = |id: NodeId| std::iter::once(id).chain(ctx.doc.ancestors(id)).any(|a| items.contains(&a));
    crate::variables::back_to_auto(ctx.doc, &gone, &replaced)
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetHidden {
    /// Main components (not variants: their set), component sets or styles of this file.
    ids: Vec<NodeId>,
    hidden: bool,
}

fn set_hidden(ctx: &mut CommandCtx, a: SetHidden) -> CommandResult {
    crate::helpers::require_ids(&a.ids)?;
    let mut ops = vec![];
    for id in &a.ids {
        let n = crate::helpers::node(ctx.doc, *id)?;
        let in_set = n.parent.and_then(|p| ctx.doc.get(p)).is_some_and(|p| p.kind == NodeKind::ComponentSet);
        let path = match n.kind {
            NodeKind::Component if in_set => {
                return Err(CommandError::invalid(format!("{id} is a variant: hide its set")));
            }
            NodeKind::Component | NodeKind::ComponentSet => "component.hiddenFromPublishing",
            NodeKind::Style => "style.hiddenFromPublishing",
            k => return Err(CommandError::invalid(format!("{id} is a {k:?}, not a main component, set or style"))),
        };
        if n.library.is_some() {
            return Err(CommandError::invalid(format!("{id} comes from a library: it is published there")));
        }
        let now = match n.kind {
            NodeKind::Style => n.style.as_ref().is_some_and(|s| s.hidden_from_publishing),
            _ => n.component.as_ref().is_some_and(|c| c.hidden_from_publishing),
        };
        if now != a.hidden {
            ops.push(Op::set(*id, path, a.hidden));
        }
    }
    if ops.is_empty() {
        return Err(CommandError::new("no_op", "they are like that already"));
    }
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Enable {
    /// The library's file id.
    file: String,
    /// Its name, as the libraries list shows it.
    name: String,
}

/// The libraries enabled in the file.
pub(crate) fn enabled(ctx: &CommandCtx) -> Vec<EnabledLibrary> {
    ctx.doc.get(ROOT_ID).and_then(|r| r.document.as_ref()).map(|d| d.libraries.clone()).unwrap_or_default()
}

pub(crate) fn set_enabled(ctx: &CommandCtx, list: Vec<EnabledLibrary>) -> Op {
    let mut data = ctx.doc.get(ROOT_ID).and_then(|r| r.document.clone()).unwrap_or_default();
    data.libraries = list;
    Op::set(ROOT_ID, "document", data)
}

fn enable(ctx: &mut CommandCtx, a: Enable) -> CommandResult {
    if a.file.trim().is_empty() {
        return Err(CommandError::invalid("file is the library's file id"));
    }
    let mut list = enabled(ctx);
    if list.iter().any(|l| l.file_key == a.file) {
        return Err(CommandError::new("no_op", format!("{} is enabled already", a.name)));
    }
    list.push(EnabledLibrary { file_key: a.file, name: a.name });
    Ok(CommandOutput::ops(vec![set_enabled(ctx, list)]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Disable {
    /// The library's file id.
    file: String,
}

fn disable(ctx: &mut CommandCtx, a: Disable) -> CommandResult {
    let mut list = enabled(ctx);
    let before = list.len();
    list.retain(|l| l.file_key != a.file);
    if list.len() == before {
        return Err(CommandError::new("no_op", "that library isn't enabled in this file"));
    }
    Ok(CommandOutput::ops(vec![set_enabled(ctx, list)]))
}

// --- Publishing ----------------------------------------------------------------------------------

/// What kind of item a library offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, JsonSchema, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LibraryItemKind {
    Component,
    ComponentSet,
    Variable,
    Style,
}

/// An item a library offers: its key (its id in the library file), what it is, a hash of its
/// content (equal hashes = nothing a consumer sees changed between two versions), and where it is
/// in the file (Figma's Assets group a library's components by page ▸ frame).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, JsonSchema, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryItem {
    pub key: String,
    pub kind: LibraryItemKind,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub hash: String,
    /// Components and sets: the name of the page they are on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub page: Option<String>,
    /// Components and sets inside a frame or section: the name of the top-level one around them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub frame: Option<String>,
}

/// What a file has to publish: the items it offers, and those it keeps to itself with why.
pub struct Items {
    /// Items with their ids in the file.
    pub published: Vec<(NodeId, LibraryItem)>,
    /// Hidden items with the reason (a name starting with `.` or `_`, Hide when publishing).
    pub hidden: Vec<(LibraryItem, &'static str)>,
}

/// Why item `n` of the file isn't published (Figma: a name starting with `.` or `_`; Hide when
/// publishing on a main, set or style; a variable hidden from publishing, or in a hidden
/// collection), if it isn't.
pub fn hidden_reason(doc: &vangogh_doc::Doc, n: &Node) -> Option<&'static str> {
    let prefixed = |name: &str| name.trim_start().starts_with(['.', '_']);
    if prefixed(&n.name) {
        return Some("its name starts with . or _");
    }
    let flagged = match n.kind {
        NodeKind::Component | NodeKind::ComponentSet => n.component.as_ref().is_some_and(|c| c.hidden_from_publishing),
        NodeKind::Style => n.style.as_ref().is_some_and(|s| s.hidden_from_publishing),
        NodeKind::Variable => n.variable.as_ref().is_some_and(|v| v.hidden_from_publishing),
        _ => false,
    };
    if flagged {
        return Some("hidden from publishing");
    }
    if n.kind != NodeKind::Variable {
        return None;
    }
    let collection = n.parent.and_then(|p| doc.get(p)).filter(|c| c.kind == NodeKind::VariableCollection)?;
    if prefixed(&collection.name) {
        return Some("its collection's name starts with . or _");
    }
    collection
        .variable_collection
        .as_ref()
        .is_some_and(|c| c.hidden_from_publishing)
        .then_some("its collection is hidden from publishing")
}

/// The file's own items (its main components and sets, styles and variables — not what it has
/// from other libraries, nor copies inside instances), published or hidden, sorted by kind and
/// name.
pub fn items(doc: &vangogh_doc::Doc) -> Items {
    let mut out = Items { published: vec![], hidden: vec![] };
    for n in doc.document().nodes.values() {
        let local = n.library.is_none() && n.instance_source.is_none();
        let in_set = n.parent.and_then(|p| doc.get(p)).is_some_and(|p| p.kind == NodeKind::ComponentSet);
        let (kind, description) = match n.kind {
            NodeKind::ComponentSet => (LibraryItemKind::ComponentSet, component_description(n)),
            NodeKind::Component if !in_set => (LibraryItemKind::Component, component_description(n)),
            NodeKind::Style => {
                (LibraryItemKind::Style, n.style.as_ref().map(|s| s.description.clone()).unwrap_or_default())
            }
            NodeKind::Variable => {
                (LibraryItemKind::Variable, n.variable.as_ref().map(|v| v.description.clone()).unwrap_or_default())
            }
            _ => continue,
        };
        // Mains inside instances are copies; a library's own items only.
        if !local || doc.ancestors(n.id).any(|a| doc.get(a).is_some_and(|a| a.kind == NodeKind::Instance)) {
            continue;
        }
        let nodes: Vec<&Node> = match kind {
            LibraryItemKind::Variable | LibraryItemKind::Style => vec![n],
            _ => doc.subtree(n.id).into_iter().filter_map(|d| doc.get(d)).collect(),
        };
        let (page, frame) = match kind {
            LibraryItemKind::Component | LibraryItemKind::ComponentSet => place_of(doc, n.id),
            _ => (None, None),
        };
        let item = LibraryItem {
            key: n.id.to_string(),
            kind,
            name: n.name.clone(),
            description,
            hash: content_hash(&nodes),
            page,
            frame,
        };
        match hidden_reason(doc, n) {
            Some(reason) => out.hidden.push((item, reason)),
            None => out.published.push((n.id, item)),
        }
    }
    let order = |i: &LibraryItem| (i.kind as u8, i.name.clone());
    out.published.sort_by_key(|(_, i)| order(i));
    out.hidden.sort_by_key(|(i, _)| order(i));
    out
}

/// The page a main is on and the top-level frame (or section) around it, by name.
fn place_of(doc: &vangogh_doc::Doc, id: NodeId) -> (Option<String>, Option<String>) {
    let Some(page) = doc.page_of(id) else { return (None, None) };
    let top = std::iter::once(id).chain(doc.ancestors(id)).find(|a| doc.get(*a).and_then(|n| n.parent) == Some(page));
    let frame = top
        .filter(|t| *t != id)
        .and_then(|t| doc.get(t))
        .filter(|t| matches!(t.kind, NodeKind::Frame | NodeKind::Section))
        .map(|t| t.name.clone());
    (doc.get(page).map(|p| p.name.clone()), frame)
}

/// A file's library as it publishes it: its published items (hidden ones left out: [`items`])
/// and a document holding them and what they use, under `Definitions` (ids as in the file).
pub fn snapshot(doc: &vangogh_doc::Doc) -> Result<(vangogh_schema::Document, Vec<LibraryItem>), CommandError> {
    let items = items(doc).published;
    if items.is_empty() {
        return Err(CommandError::invalid(
            "this file has nothing to publish: no components, styles or variables of its own that aren't hidden",
        ));
    }
    let ids: Vec<NodeId> = items.iter().map(|(id, _)| *id).collect();
    let nodes = doc.definitions_of(&ids);
    // A document of its own: one page, and the definitions under Definitions.
    let mut lib = vangogh_doc::Doc::new_with_page("Library");
    let defs_id = doc.definitions().unwrap_or_else(|| vangogh_doc::IdGen::for_session(0, &lib).next_id());
    let defs = Node::new(defs_id, NodeKind::Definitions, Some(ROOT_ID), lib.index_for_append(ROOT_ID), "Definitions");
    let listed: BTreeSet<NodeId> = nodes.iter().map(|n| n.id).collect();
    if listed.contains(&defs_id) {
        return Err(CommandError::invalid(format!("{defs_id} can't be published (its id is taken)")));
    }
    let mut ops = vec![Op::create(defs)];
    for mut n in nodes {
        if lib.get(n.id).is_some() {
            return Err(CommandError::invalid(format!("{} can't be published (its id is taken)", n.id)));
        }
        if n.parent.is_none_or(|p| !listed.contains(&p)) {
            n.parent = Some(defs_id);
            n.transform = vangogh_schema::Affine::IDENTITY;
            n.screen = None;
        }
        ops.push(Op::create(n));
    }
    lib.apply(vangogh_doc::Transaction::new(ops, vangogh_doc::Actor::System, "publish"))
        .map_err(|e| CommandError::invalid(format!("the library can't be published: {}", e.message)))?;
    Ok((lib.into_document(), items.into_iter().map(|(_, i)| i).collect()))
}

fn component_description(n: &Node) -> String {
    n.component.as_ref().map(|c| c.description.clone()).unwrap_or_default()
}

/// A stable hash of what a consumer sees of an item, or of items and what they use (FNV-1a over
/// the nodes' JSON, 16 hex digits): not where an item itself sits in the file (a root among
/// `nodes`, whose parent isn't listed: its parent, place, lock, visibility on the canvas — an
/// instance's own, Figma), so moving a main isn't a change.
pub fn content_hash(nodes: &[&Node]) -> String {
    let listed: BTreeSet<NodeId> = nodes.iter().map(|n| n.id).collect();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for n in nodes {
        let bytes = if n.parent.is_none_or(|p| !listed.contains(&p)) {
            let mut root = (*n).clone();
            root.parent = None;
            root.index = vangogh_schema::FractionalIndex::first();
            root.transform = vangogh_schema::Affine::IDENTITY;
            root.constraints = None;
            root.locked = false;
            root.visible = true;
            serde_json::to_vec(&root)
        } else {
            serde_json::to_vec(n)
        };
        for b in bytes.expect("nodes serialize") {
            h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
    }
    format!("{h:016x}")
}
