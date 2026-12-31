//! Design-system structure and links (D27–D31): what may sit where beyond the kind rules, and
//! that what a node points at — variables, styles, collections' modes, main components — exists
//! and fits. Placement rules run per op (they guard the tree as it changes); link rules run once
//! per transaction over what it touched (a mode added to a collection and to its variables is
//! inconsistent between its ops), and fully in [`Doc::check_invariants`] and on load.

use crate::doc::Doc;
use crate::ids::IdMap;
use crate::refs::Ref;
use std::collections::BTreeSet;
use vangogh_schema::{ModeId, Node, NodeId, NodeKind, ROOT_ID};

type Problem = (&'static str, String);

/// Whether layer `n` has anything for the link checks or the variable pass to look at: links of
/// its own (bindings, styles, chosen modes, its main) or users that depend on it (a variable,
/// style or collection; a main component). A created layer without any is skipped by both — on
/// a paste or undo of 100k plain layers, all of them. Keep in step with [`Doc::check_links`],
/// [`Doc::check_component_nesting`], [`crate::refs::refs_of`] and `Doc::resolve_targets`.
pub(crate) fn has_links(n: &Node) -> bool {
    use NodeKind::*;
    n.bound_variables.is_some()
        || n.styles.is_some()
        || n.explicit_variable_modes.is_some()
        || n.instance.is_some()
        || n.variable.is_some()
        || matches!(n.kind, Variable | Style | VariableCollection | Component | ComponentSet | Instance)
}

impl Doc {
    /// The file's `Definitions` node (variables, styles, library components), if it has one.
    pub fn definitions(&self) -> Option<NodeId> {
        self.children(ROOT_ID).iter().copied().find(|c| self.get(*c).is_some_and(|n| n.kind == NodeKind::Definitions))
    }

    /// Whether `id` is `Definitions` or inside it (not on any page).
    pub fn in_definitions(&self, id: NodeId) -> bool {
        std::iter::once(id)
            .chain(self.ancestors(id))
            .any(|a| self.get(a).is_some_and(|n| n.kind == NodeKind::Definitions))
    }

    /// The main component of an instance; `None` when it isn't an instance or its main is
    /// gone (deleted: the instance keeps its layers and shows as missing its main).
    pub fn main_component(&self, instance: NodeId) -> Option<NodeId> {
        let id = self.get(instance)?.instance.as_ref()?.component_id;
        self.get(id).is_some_and(|n| n.kind == NodeKind::Component).then_some(id)
    }

    /// The content direction of `id`: its own, else the nearest ancestor's, else left to right.
    pub fn layout_direction(&self, id: NodeId) -> vangogh_schema::LayoutDirection {
        std::iter::once(id)
            .chain(self.ancestors(id))
            .find_map(|a| self.get(a).and_then(|n| n.layout_direction))
            .unwrap_or_default()
    }

    /// The nearest component, set or instance that `id` is in (or is), if any.
    fn component_scope(&self, id: NodeId) -> Option<&Node> {
        std::iter::once(id)
            .chain(self.ancestors(id))
            .filter_map(|a| self.get(a))
            .find(|n| matches!(n.kind, NodeKind::Component | NodeKind::ComponentSet | NodeKind::Instance))
    }

    /// Rules for placing `node` (as it is or will be) under `parent` that depend on more than
    /// kinds and hold op by op (see also [`Doc::check_component_nesting`]).
    pub(crate) fn check_structure(&self, node: &Node, parent: &Node) -> Result<(), Problem> {
        use NodeKind::*;
        if node.kind == Definitions && self.definitions().is_some_and(|d| d != node.id) {
            return Err(("invalid_parent", "a document has at most one Definitions node".into()));
        }
        // Instances hold copies of their main's layers, nothing else (slots excepted).
        let materializes = parent.kind == Instance || parent.instance_source.is_some();
        let own_content = parent.instance_source.is_some()
            && parent.component_property_references.as_ref().is_some_and(|r| r.slot.is_some());
        if node.instance_source.is_some() && !materializes {
            return Err((
                "invalid_parent",
                format!("{} is a layer of an instance; it can only be inside one", node.id),
            ));
        }
        if node.instance_source.is_none() && materializes && !own_content {
            return Err((
                "invalid_parent",
                format!(
                    "{} can't go inside instance {}: an instance holds only its main component's layers \
                     (edit the main, or detach the instance)",
                    node.id, parent.id
                ),
            ));
        }
        Ok(())
    }

    /// No main component inside a main, a set's variant or an instance (Figma): for `n`, created
    /// or moved (`moved`: with its subtree) by a transaction. Checked once the transaction's ops
    /// are applied, not per op, so a restore may move a main out of a frame after moving that
    /// frame into a main.
    fn check_component_nesting(&self, n: &Node, moved: bool) -> Result<(), Problem> {
        use NodeKind::*;
        let brings_component = matches!(n.kind, Component | ComponentSet)
            || (moved
                && n.kind.is_container()
                && self
                    .subtree(n.id)
                    .iter()
                    .any(|d| self.get(*d).is_some_and(|n| matches!(n.kind, Component | ComponentSet))));
        if !brings_component {
            return Ok(());
        }
        let Some(parent) = n.parent.and_then(|p| self.get(p)) else { return Ok(()) };
        let scope = if parent.kind == ComponentSet && n.kind == Component {
            parent.parent.and_then(|p| self.component_scope(p))
        } else {
            self.component_scope(parent.id)
        };
        match scope {
            Some(s) => Err((
                "invalid_parent",
                format!("a main component can't be inside another component or an instance ({})", s.id),
            )),
            None => Ok(()),
        }
    }

    /// Check the links of everything a transaction touched: `touched` (created, set or moved)
    /// and `moved` (brought their subtrees along). On a problem: the offending node and why.
    /// (What it deleted is checked after the derive passes: [`Doc::check_deleted_refs`].)
    pub(crate) fn check_touched_links(
        &self,
        touched: &[NodeId],
        created: &[NodeId],
        moved: &[NodeId],
    ) -> Result<(), (NodeId, Problem)> {
        for (ids, is_move) in [(created, false), (moved, true)] {
            for &id in ids {
                if let Some(n) = self.get(id) {
                    self.check_component_nesting(n, is_move).map_err(|p| (id, p))?;
                }
            }
        }
        // What depends on a changed definition, checked once however many changes reach it.
        // (The touched layers themselves aren't remembered: they are listed at most a few
        // times, and a 100k-layer paste or undo shouldn't fill a set of them.)
        let mut checked: IdMap<()> = IdMap::default();
        let mut check = |id: NodeId| -> Result<(), (NodeId, Problem)> {
            if checked.insert(id, ()).is_some() {
                return Ok(());
            }
            match self.get(id) {
                Some(n) => self.check_links(n).map_err(|p| (id, p)),
                None => Ok(()),
            }
        };
        // Variable names are unique per collection: checked once per collection touched.
        let mut collections: IdMap<()> = IdMap::default();
        for &id in touched {
            let Some(n) = self.get(id) else { continue };
            self.check_links(n).map_err(|p| (id, p))?;
            match n.kind {
                NodeKind::Variable => {
                    collections.insert(n.parent.expect("variables have a collection"), ());
                }
                NodeKind::VariableCollection => {
                    collections.insert(id, ());
                }
                _ => {}
            }
            // What depends on a definition that changed.
            // (Not layers that have the link from their main: the instance pass that follows
            // brings them in line with it, and the main's layer is checked.)
            let users = |r: Ref, unit: &'static str| self.users_of(&r).filter(move |u| !self.inherits(*u, unit));
            let dependents: Vec<NodeId> = match n.kind {
                NodeKind::Variable => users(Ref::Variable(id), "boundVariables").collect(),
                NodeKind::Style => users(Ref::Style(id), "styles").collect(),
                NodeKind::VariableCollection => self
                    .children(id)
                    .iter()
                    .copied()
                    .chain(users(Ref::Collection(id), "explicitVariableModes"))
                    .collect(),
                NodeKind::Component => {
                    // Its instances: only whether they still may be one (a cycle).
                    for d in self.users_of(&Ref::Component(id)) {
                        self.check_instance(self.get(d).expect("indexed users exist")).map_err(|p| (d, p))?;
                    }
                    vec![]
                }
                _ => vec![],
            };
            for d in dependents {
                check(d)?;
            }
        }
        for c in collections.keys() {
            self.check_variable_names(*c)?;
        }
        // Instances moved into a main along with their parents can close a cycle.
        for &id in moved {
            if self.get(id).is_some_and(|n| n.kind.is_container())
                && self.component_scope(id).is_some_and(|s| s.kind == NodeKind::Component)
            {
                for d in self.subtree(id) {
                    if self.get(d).is_some_and(|n| n.kind == NodeKind::Instance) {
                        check(d)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Variables, styles and collections a transaction deleted that something still uses, once
    /// the derive passes ran: layers that had them from their main (instances) follow its edit.
    pub(crate) fn check_deleted_refs(&self, deleted: &[NodeId]) -> Result<(), (NodeId, Problem)> {
        if !self.refs_index().has_node_refs() {
            return Ok(());
        }
        for &id in deleted {
            for r in [Ref::Variable(id), Ref::Style(id), Ref::Collection(id)] {
                if let Some(user) = self.users_of(&r).next() {
                    let what = match r {
                        Ref::Variable(_) => "variable",
                        Ref::Style(_) => "style",
                        _ => "collection",
                    };
                    return Err((
                        user,
                        (
                            "in_use",
                            format!("{what} {id} can't be deleted: {user} still uses it (unbind or detach it first)"),
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Whether what `n` points at exists and fits.
    pub(crate) fn check_links(&self, n: &Node) -> Result<(), Problem> {
        let bad = |m: String| Err(("invalid_reference", m));
        let id = n.id;
        for (path, var) in n.bound_variables.iter().flatten() {
            let Some(t) = self.get(*var).and_then(|v| v.variable.as_ref()).map(|v| v.resolved_type) else {
                return bad(format!("{id}: boundVariables.{path} points at {var}, which isn't a variable"));
            };
            let fits = Node::bindable_types(path);
            if !fits.contains(&t) {
                return bad(format!("{id}: {path} takes {fits:?}, not the {t:?} variable {var}"));
            }
        }
        for (slot, s, t) in n.styles.iter().flat_map(|s| s.links()) {
            match self.get(s).and_then(|s| s.style.as_ref()) {
                Some(st) if st.style_type == t => {}
                Some(st) => {
                    return bad(format!("{id}: styles.{slot} needs a {t:?} style; {s} is a {:?} style", st.style_type));
                }
                None => return bad(format!("{id}: styles.{slot} points at {s}, which isn't a style")),
            }
        }
        for (c, mode) in n.explicit_variable_modes.iter().flatten() {
            match self.get(*c).and_then(|c| c.variable_collection.as_ref()) {
                Some(col) if col.has_mode(*mode) => {}
                Some(_) => return bad(format!("{id}: collection {c} has no mode {mode}")),
                None => {
                    return bad(format!("{id}: explicitVariableModes names {c}, which isn't a variable collection"));
                }
            }
        }
        self.check_instance(n)?;
        if n.kind == NodeKind::Component
            && n.component.as_ref().is_some_and(|c| !c.component_property_definitions.is_empty())
            && n.parent.and_then(|p| self.get(p)).is_some_and(|p| p.kind == NodeKind::ComponentSet)
        {
            return bad(format!("{id}: a variant has no properties of its own (the set declares them)"));
        }
        if let Some(v) = &n.variable {
            let Some(col) = n.parent.and_then(|p| self.get(p)).and_then(|p| p.variable_collection.as_ref()) else {
                return bad(format!("{id}: a variable belongs to a collection"));
            };
            if col.modes.len() != v.values_by_mode.len()
                || !col.modes.iter().all(|m| v.values_by_mode.contains_key(&m.mode_id))
            {
                return bad(format!("{id}: a variable has one value per mode of its collection"));
            }
            for target in v.aliases() {
                match self.get(target).and_then(|t| t.variable.as_ref()) {
                    Some(t) if t.resolved_type == v.resolved_type => {}
                    Some(t) => {
                        return bad(format!(
                            "{id}: a {:?} variable can't alias the {:?} variable {target}",
                            v.resolved_type, t.resolved_type
                        ));
                    }
                    None => return bad(format!("{id}: alias target {target} isn't a variable")),
                }
            }
            if let Some(mode) = self.alias_cycle(n.parent.expect("in a collection"), id) {
                let name = col.modes.iter().find(|m| m.mode_id == mode).map_or("", |m| m.name.as_str());
                return bad(format!("{id}: in mode {name:?} its aliases lead back to it (a cycle)"));
            }
        }
        Ok(())
    }

    /// Whether instance `n` (if it is one) may be an instance of its main: a component, not one
    /// around it (a cycle). A missing main is allowed (deleted: the instance shows it).
    fn check_instance(&self, n: &Node) -> Result<(), Problem> {
        let Some(i) = &n.instance else { return Ok(()) };
        let Some(main) = self.get(i.component_id) else { return Ok(()) };
        let id = n.id;
        if main.kind != NodeKind::Component {
            return Err((
                "invalid_reference",
                format!("{id}: componentId {} is a {:?}, not a component", main.id, main.kind),
            ));
        }
        // (An instance's scope is itself; look from its parent.)
        if let Some(home) = n.parent.and_then(|p| self.component_scope(p)).filter(|s| s.kind == NodeKind::Component)
            && self.component_reaches(main.id, home.id)
        {
            return Err((
                "invalid_reference",
                format!("{id}: an instance of {} inside {} would contain itself (component cycle)", main.id, home.id),
            ));
        }
        Ok(())
    }

    /// Collection `c`'s variables: at most [`vangogh_schema::MAX_VARIABLES_PER_COLLECTION`], each
    /// name once (one pass, whatever how many of them a transaction touched).
    fn check_variable_names(&self, c: NodeId) -> Result<(), (NodeId, Problem)> {
        let vars = self.children(c);
        if vars.len() > vangogh_schema::MAX_VARIABLES_PER_COLLECTION {
            let m = format!("a collection has at most {} variables", vangogh_schema::MAX_VARIABLES_PER_COLLECTION);
            return Err((c, ("invalid_reference", m)));
        }
        let mut names: std::collections::HashSet<&str> = std::collections::HashSet::with_capacity(vars.len());
        for v in vars {
            let Some(n) = self.get(*v).filter(|n| n.kind == NodeKind::Variable) else { continue };
            if !names.insert(n.name.as_str()) {
                let m = format!("{v}: another variable in the collection is named {:?}", n.name);
                return Err((*v, ("invalid_reference", m)));
            }
        }
        Ok(())
    }

    /// The mode of `collection` in which following its variable `start`'s aliases comes back to
    /// it. An alias inside a collection keeps the mode, as resolving does: `a` may follow `b` in
    /// Dark while `b` follows `a` in Light. One into another collection may land in any of its
    /// modes. (`vangogh-tokens` checks token sets by the same rule.)
    fn alias_cycle(&self, collection: NodeId, start: NodeId) -> Option<ModeId> {
        let modes = |c: NodeId| {
            let c = self.get(c).and_then(|c| c.variable_collection.as_ref());
            c.into_iter().flat_map(|c| c.modes.iter().map(|m| m.mode_id))
        };
        let next = |(v, mode): (NodeId, ModeId)| -> Vec<(NodeId, ModeId)> {
            let Some(n) = self.get(v) else { return vec![] };
            let Some(target) = n.variable.as_ref().and_then(|d| d.values_by_mode.get(&mode)?.alias()) else {
                return vec![];
            };
            match self.get(target).and_then(|t| t.parent) {
                Some(c) if n.parent == Some(c) => vec![(target, mode)],
                Some(c) => modes(c).map(|m| (target, m)).collect(),
                None => vec![],
            }
        };
        modes(collection).find(|&mode| {
            let mut seen = BTreeSet::new();
            let mut stack = next((start, mode));
            while let Some(at) = stack.pop() {
                if at == (start, mode) {
                    return true;
                }
                if seen.insert(at) {
                    stack.extend(next(at));
                }
            }
            false
        })
    }

    /// Whether `component` is `target` or its layers contain (through nested instances, at any
    /// depth) an instance of `target`.
    fn component_reaches(&self, component: NodeId, target: NodeId) -> bool {
        let mut seen = BTreeSet::new();
        let mut stack = vec![component];
        while let Some(c) = stack.pop() {
            if c == target {
                return true;
            }
            if !seen.insert(c) {
                continue;
            }
            for d in self.subtree(c) {
                if let Some(i) = self.get(d).and_then(|n| n.instance.as_ref()) {
                    stack.push(i.component_id);
                }
            }
        }
        false
    }

    /// Every design-system rule over the whole document (invariants, loading).
    pub(crate) fn check_all_links(&self) -> Result<(), String> {
        for n in self.document().nodes.values() {
            let relevant = n.kind.is_definition()
                || n.instance.is_some()
                || n.bound_variables.is_some()
                || n.styles.is_some()
                || n.explicit_variable_modes.is_some()
                || n.component.is_some();
            if relevant {
                self.check_links(n).map_err(|(_, m)| m)?;
            }
            if n.kind == NodeKind::VariableCollection {
                self.check_variable_names(n.id).map_err(|(_, (_, m))| m)?;
            }
            if let Some(p) = n.parent.and_then(|p| self.get(p))
                && (n.kind.is_definition()
                    || n.instance_source.is_some()
                    || p.kind == NodeKind::Instance
                    || p.instance_source.is_some()
                    || matches!(n.kind, NodeKind::Component | NodeKind::ComponentSet))
            {
                self.check_structure(n, p).map_err(|(_, m)| m)?;
                self.check_component_nesting(n, false).map_err(|(_, m)| m)?;
            }
        }
        Ok(())
    }

    /// Mode ids are minted from session counters like node ids; [`crate::IdGen`] skips them.
    pub(crate) fn minted_ids(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.document()
            .nodes
            .values()
            .flat_map(|n| n.variable_collection.iter().flat_map(|c| c.modes.iter().map(|m| m.mode_id)))
    }
}
