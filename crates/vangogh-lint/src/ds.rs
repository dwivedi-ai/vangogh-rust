//! The design system as the rules see it, read from the document (D27–D31): variables with their
//! values in each layer's modes, what a property is bound to (directly or through a style),
//! semantics, components and instances.
//!
//! Values are resolved per **mode context**: the layers below the same explicit mode choices see
//! the same values, so a run resolves each variable once per context (a handful per file), not
//! once per layer. A variable is a candidate for a property only when its type fits and its
//! scopes offer that property (`variable.bind`'s own check), so every bind fix the rules suggest
//! is one the registry accepts.

use crate::index::Ctx;
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use vangogh_schema::{
    BindableField, Color, Node, NodeId, NodeKind, ROOT_ID, Role, VariableData, VariableScope, VariableType,
    VariableValue, bindable_field,
};

/// A side of a box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    pub const ALL: [Side; 4] = [Side::Top, Side::Right, Side::Bottom, Side::Left];

    pub fn as_str(self) -> &'static str {
        match self {
            Side::Top => "top",
            Side::Right => "right",
            Side::Bottom => "bottom",
            Side::Left => "left",
        }
    }
}

/// A layer property a variable can be bound to (or, for [`Prop::RunFill`], can't).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Prop {
    /// The color of solid fill `i`.
    Fill(usize),
    /// The color of solid stroke `i`.
    Stroke(usize),
    /// The color of solid fill `paint` of text style run `run` (ranges can't be bound).
    RunFill {
        run: usize,
        paint: usize,
    },
    FontSize,
    CornerRadius,
    /// Auto-layout main-axis gap.
    Gap,
    /// Auto-layout gap between wrapped lines.
    CrossGap,
    /// Auto-layout padding on one side.
    Padding(Side),
    GridColumnGap,
    GridRowGap,
}

impl Prop {
    /// Numerical spacing properties, in the order used by lint and draft evidence.
    pub const SPACING: [(Self, &'static str); 9] = [
        (Self::Gap, "gap"),
        (Self::CrossGap, "line gap"),
        (Self::GridColumnGap, "column gap"),
        (Self::GridRowGap, "row gap"),
        (Self::Padding(Side::Top), "top padding"),
        (Self::Padding(Side::Right), "right padding"),
        (Self::Padding(Side::Bottom), "bottom padding"),
        (Self::Padding(Side::Left), "left padding"),
        (Self::CornerRadius, "corner radius"),
    ];

    /// Only the values used by the current layout. A switch to grid keeps
    /// the old stack gap and its variable, but neither affects the tracks.
    pub fn spacing_value(self, n: &Node) -> Option<f64> {
        if self == Self::CornerRadius {
            return n.kind.is_rect_like().then_some(n.corner_radius);
        }
        let al = n.auto_layout.as_ref()?;
        let grid = al.mode == vangogh_schema::LayoutMode::Grid;
        match self {
            Self::Gap if !grid && (al.wrap || al.main_align != vangogh_schema::MainAlign::SpaceBetween) => Some(al.gap),
            Self::CrossGap if !grid && al.wrap => Some(al.cross_gap),
            Self::GridColumnGap if grid => Some(al.grid.as_ref()?.column_gap),
            Self::GridRowGap if grid => Some(al.grid.as_ref()?.row_gap),
            Self::Padding(side) => Some(match side {
                Side::Top => al.padding.top,
                Side::Right => al.padding.right,
                Side::Bottom => al.padding.bottom,
                Side::Left => al.padding.left,
            }),
            _ => None,
        }
    }

    /// The document property path, as `boundVariables` keys it and `variable.bind` takes it:
    /// `fills.0.color`, `text.fontSize`, `autoLayout.padding.left`, …
    pub fn path(&self) -> String {
        match self {
            Prop::Fill(i) => format!("fills.{i}.color"),
            Prop::Stroke(i) => format!("strokes.{i}.color"),
            Prop::RunFill { run, paint } => format!("text.runs.{run}.style.fills.{paint}.color"),
            Prop::FontSize => "text.fontSize".into(),
            Prop::CornerRadius => "cornerRadius".into(),
            Prop::Gap => "autoLayout.gap".into(),
            Prop::CrossGap => "autoLayout.crossGap".into(),
            Prop::Padding(s) => format!("autoLayout.padding.{}", s.as_str()),
            Prop::GridColumnGap => "autoLayout.grid.columnGap".into(),
            Prop::GridRowGap => "autoLayout.grid.rowGap".into(),
        }
    }

    /// Whether `node`'s value of this property comes from the design system: bound to a
    /// variable, or styled (a fill, stroke or text style sets it).
    pub fn is_bound(&self, node: &Node) -> bool {
        let styles = node.styles.as_deref();
        let styled = match self {
            Prop::Fill(_) => styles.is_some_and(|s| s.fill.is_some()),
            Prop::Stroke(_) => styles.is_some_and(|s| s.stroke.is_some()),
            Prop::FontSize => styles.is_some_and(|s| s.text.is_some()),
            _ => false,
        };
        styled || node.bound_variables.as_ref().is_some_and(|b| b.contains_key(&self.path()))
    }
}

/// A variable of the file (local, or copied from a library).
#[derive(Debug, Clone, Copy)]
pub struct Variable<'a> {
    pub id: NodeId,
    /// Slash path: `color/bg/surface`.
    pub name: &'a str,
    pub data: &'a VariableData,
}

/// A variable offered for a property, with its value at the layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candidate {
    /// Index into [`Ctx::variables`].
    pub var: usize,
    pub value: Value,
    /// How specifically its scopes name the property: 2 = the property's own scope, 1 = all
    /// fills, 0 = all scopes. Rules prefer the most specific candidates.
    pub rank: u8,
}

/// A resolved variable value the rules compare with layer values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Value {
    Color(Color),
    Number(f64),
}

/// The file's main components by the name their instances take (a variant's set's), local ones
/// and library copies.
#[derive(Debug, Default)]
pub(crate) struct Components {
    /// Library key → the main component copied into the file with it.
    pub by_key: HashMap<String, NodeId>,
    /// Instance name → a library component (or set) copied into the file, and its library.
    pub library: HashMap<String, (NodeId, String)>,
}

/// What a candidate list depends on: the mode context and the field's type and scope.
type OfferKey = (u32, VariableType, Option<VariableScope>);

/// Per-run design-system state, built on first use.
pub(crate) struct Ds<'a> {
    vars: Vec<Variable<'a>>,
    /// Each mode context's anchor: a layer whose explicit modes (and its ancestors') define it
    /// (context 0: the root, every collection's default mode).
    anchors: Vec<NodeId>,
    values: Vec<OnceCell<Vec<Option<Value>>>>,
    offered: RefCell<HashMap<OfferKey, Rc<[Candidate]>>>,
    components: OnceCell<Components>,
}

impl<'a> Ds<'a> {
    pub(crate) fn new(doc: &'a vangogh_doc::Doc, anchors: Vec<NodeId>) -> Ds<'a> {
        let mut vars = vec![];
        if let Some(defs) = doc.definitions() {
            for c in doc.children(defs) {
                if doc.get(*c).is_none_or(|n| n.kind != NodeKind::VariableCollection) {
                    continue;
                }
                for v in doc.children(*c) {
                    if let Some(n) = doc.get(*v)
                        && let Some(data) = n.variable.as_deref()
                    {
                        vars.push(Variable { id: n.id, name: &n.name, data });
                    }
                }
            }
        }
        let values = anchors.iter().map(|_| OnceCell::new()).collect();
        Ds { vars, anchors, values, offered: RefCell::new(HashMap::new()), components: OnceCell::new() }
    }
}

/// The numbers of the variables scoped to `scope` itself (not "all scopes") at entry `i`: the
/// file's spacing or type scale there.
pub(crate) fn scale_values(cx: &Ctx, i: usize, scope: VariableScope) -> Vec<f64> {
    let field = BindableField { resolved_type: VariableType::Float, scope: Some(scope) };
    let mut v: Vec<f64> = cx
        .offered_field(i, field)
        .iter()
        .filter(|c| c.rank == 2)
        .filter_map(|c| match c.value {
            Value::Number(x) => Some(x),
            Value::Color(_) => None,
        })
        .collect();
    v.sort_by(f64::total_cmp);
    v.dedup();
    v
}

/// Mode-context anchor for the default modes.
pub(crate) const DEFAULT_ANCHOR: NodeId = ROOT_ID;

impl<'a> Ctx<'a> {
    /// The file's variables (local and from libraries), in Definitions order.
    pub fn variables(&self) -> &[Variable<'a>] {
        &self.ds().vars
    }

    /// The variables `variable.bind` would accept for `path` of entry `i`, with their values in
    /// the layer's modes, most specific scopes first (then file order).
    pub fn offered(&self, i: usize, path: &str) -> Rc<[Candidate]> {
        match bindable_field(self.node(i).node.kind, path) {
            Some(field) => self.offered_field(i, field),
            None => Rc::from([]),
        }
    }

    /// [`Ctx::offered`] for a field of any layer kind (e.g. what spacing variables entry `i`
    /// sees, whatever it is).
    pub fn offered_field(&self, i: usize, field: BindableField) -> Rc<[Candidate]> {
        let n = self.node(i);
        let ds = self.ds();
        let key = (n.modes, field.resolved_type, field.scope);
        if let Some(hit) = ds.offered.borrow().get(&key) {
            return hit.clone();
        }
        let values = self.values_in(n.modes);
        let mut list: Vec<Candidate> = ds
            .vars
            .iter()
            .enumerate()
            .filter(|(_, v)| v.data.resolved_type == field.resolved_type && field.offers(&v.data.scopes))
            .filter_map(|(k, v)| Some(Candidate { var: k, value: values[k]?, rank: rank(&field, &v.data.scopes) }))
            .collect();
        list.sort_by_key(|c| (std::cmp::Reverse(c.rank), c.var));
        let list: Rc<[Candidate]> = list.into();
        ds.offered.borrow_mut().insert(key, list.clone());
        list
    }

    /// Every variable's value in mode context `modes` (`None`: not a color or number, or broken).
    fn values_in(&self, modes: u32) -> &[Option<Value>] {
        let ds = self.ds();
        ds.values[modes as usize].get_or_init(|| {
            let at = ds.anchors[modes as usize];
            ds.vars
                .iter()
                .map(|v| match self.doc.resolve_variable(v.id, at)? {
                    VariableValue::Color(c) => Some(Value::Color(c)),
                    VariableValue::Float(x) if x.is_finite() => Some(Value::Number(x)),
                    _ => None,
                })
                .collect()
        })
    }

    /// Every main component of the file (pages and Definitions), by instance name.
    pub(crate) fn components(&self) -> &Components {
        self.ds().components.get_or_init(|| {
            let doc = self.doc;
            let mut c = Components::default();
            // The pages' layers (in paint order), then library copies in Definitions.
            let defs = doc.definitions().map(|d| doc.subtree(d)).unwrap_or_default();
            let nodes = self.nodes().iter().map(|e| e.node).chain(defs.iter().filter_map(|id| doc.get(*id)));
            for n in nodes {
                let in_set = |n: &Node| n.parent.and_then(|p| doc.get(p)).filter(|p| p.kind == NodeKind::ComponentSet);
                match n.kind {
                    NodeKind::Component => {
                        let set = in_set(n);
                        let name = set.unwrap_or(n).name.clone();
                        if let Some(lib) = n.library.as_deref().or(set.and_then(|s| s.library.as_deref())) {
                            c.library.entry(name).or_insert((set.unwrap_or(n).id, lib.file_key.clone()));
                        }
                        if let Some(lib) = n.library.as_deref() {
                            c.by_key.insert(lib.key.clone(), n.id);
                        }
                    }
                    NodeKind::ComponentSet => {
                        if let Some(lib) = n.library.as_deref() {
                            c.library.entry(n.name.clone()).or_insert((n.id, lib.file_key.clone()));
                        }
                    }
                    _ => {}
                }
            }
            c
        })
    }

    /// The semantics of entry `i` (role, label, alt…), if it has any.
    pub fn semantics(&self, i: usize) -> Option<&'a vangogh_schema::Semantics> {
        self.node(i).node.semantics.as_deref()
    }

    /// For an instance whose main component is in this file's pages (not a library copy in
    /// Definitions): that main. What the instance shows comes from it, so a finding on what the
    /// instance doesn't override belongs on the main.
    pub fn local_main(&self, i: usize) -> Option<NodeId> {
        let n = self.node(i).node;
        let main = (n.kind == NodeKind::Instance).then(|| self.doc.main_component(n.id)).flatten()?;
        (!self.doc.in_definitions(main)).then_some(main)
    }

    /// The component name entry `i` shows as: an instance's main (a variant's set), or a main
    /// component's own (a variant's set). `None` for other layers and instances whose main is gone.
    pub fn component_name(&self, i: usize) -> Option<String> {
        let n = self.node(i).node;
        match n.kind {
            NodeKind::Instance => self.doc.instance_name(self.doc.main_component(n.id)?),
            NodeKind::Component => self.doc.instance_name(n.id),
            _ => None,
        }
    }
}

/// How specifically `scopes` offer `field` (see [`Candidate::rank`]).
fn rank(field: &BindableField, scopes: &[VariableScope]) -> u8 {
    match field.scope {
        Some(s) if scopes.contains(&s) => 2,
        Some(VariableScope::FrameFill | VariableScope::ShapeFill | VariableScope::TextFill)
            if scopes.contains(&VariableScope::AllFills) =>
        {
            1
        }
        _ => 0,
    }
}

/// The most specific candidates of `list` that `matches` (several when the file has more than one
/// variable with the value: the caller can't pick between them).
pub fn best(list: &[Candidate], mut matches: impl FnMut(&Candidate) -> bool) -> Vec<&Candidate> {
    let found: Vec<&Candidate> = list.iter().filter(|c| matches(c)).collect();
    let top = found.iter().map(|c| c.rank).max().unwrap_or(0);
    found.into_iter().filter(|c| c.rank == top).collect()
}

impl<'a> Ctx<'a> {
    /// Entry `i`'s auto layout as vanGogh's layout pass reads it (`vangogh_doc::layout::layout_style`):
    /// gap, padding, grid tracks. A gap that "Auto" spacing ignores (space between, no wrap) is
    /// `Gap::Auto`. `None` for layers without auto layout.
    pub fn auto_layout(&self, i: usize) -> Option<vangogh_layout::AutoLayout> {
        let node = self.node(i).node;
        node.auto_layout.as_ref()?;
        let mut al = vangogh_doc::layout::layout_style(node).layout?;
        if al.main_align == vangogh_layout::MainAlign::SpaceBetween && !al.wrap {
            al.gap = vangogh_layout::Gap::Auto;
        }
        Some(al)
    }
}

/// What the rules need to know about a role (docs/12 F9).
pub trait RoleExt {
    /// People act on it (tap, type, toggle).
    fn is_interactive(&self) -> bool;
    /// Assistive technology needs a name for it (from `label`, `alt` or its text).
    fn needs_name(&self) -> bool;
    /// The JSON name (`textField`).
    fn as_str(&self) -> &'static str;
}

impl RoleExt for Role {
    fn is_interactive(&self) -> bool {
        matches!(
            self,
            Role::Button
                | Role::Link
                | Role::TextField
                | Role::Checkbox
                | Role::Radio
                | Role::Switch
                | Role::Tab
                | Role::MenuItem
                | Role::Slider
        )
    }

    fn needs_name(&self) -> bool {
        self.is_interactive() || matches!(self, Role::Image | Role::Dialog)
    }

    fn as_str(&self) -> &'static str {
        match self {
            Role::Button => "button",
            Role::Link => "link",
            Role::TextField => "textField",
            Role::Checkbox => "checkbox",
            Role::Radio => "radio",
            Role::Switch => "switch",
            Role::Tab => "tab",
            Role::MenuItem => "menuItem",
            Role::Slider => "slider",
            Role::Heading => "heading",
            Role::Image => "image",
            Role::Icon => "icon",
            Role::List => "list",
            Role::ListItem => "listItem",
            Role::Navigation => "navigation",
            Role::Header => "header",
            Role::Footer => "footer",
            Role::Main => "main",
            Role::Section => "section",
            Role::Dialog => "dialog",
            Role::Card => "card",
            Role::Presentation => "presentation",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_names_are_the_json_names() {
        use Role::*;
        for r in [
            Button,
            Link,
            TextField,
            Checkbox,
            Radio,
            Switch,
            Tab,
            MenuItem,
            Slider,
            Heading,
            Image,
            Icon,
            List,
            ListItem,
            Navigation,
            Header,
            Footer,
            Main,
            Section,
            Dialog,
            Card,
            Presentation,
        ] {
            assert_eq!(serde_json::to_value(r).unwrap(), r.as_str());
        }
    }

    #[test]
    fn paths_are_bindable_where_bindings_exist() {
        use vangogh_schema::NodeKind::*;
        for (kind, prop) in [
            (Rectangle, Prop::Fill(0)),
            (Text, Prop::Fill(1)),
            (Frame, Prop::Stroke(0)),
            (Text, Prop::FontSize),
            (Rectangle, Prop::CornerRadius),
            (Frame, Prop::Gap),
            (Frame, Prop::CrossGap),
            (Instance, Prop::Padding(Side::Left)),
            (Component, Prop::GridColumnGap),
            (Frame, Prop::GridRowGap),
        ] {
            assert!(bindable_field(kind, &prop.path()).is_some(), "{kind:?} {}", prop.path());
        }
        assert!(bindable_field(Text, &Prop::RunFill { run: 0, paint: 0 }.path()).is_none());
    }
}
