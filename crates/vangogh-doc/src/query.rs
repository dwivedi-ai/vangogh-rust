//! Find layers (TODO P0.4.13, P4.6): by name, kind, text content and visibility, and/or a CSS-like
//! [`Selector`], in document order (depth first, bottom to top within a parent — the layers panel
//! reversed). The structured form the AI tools and CLI use.

use crate::doc::Doc;
use crate::selector::{Selector, SelectorError};
use schemars::JsonSchema;
use serde::Deserialize;
use vangogh_schema::{Node, NodeId, NodeKind, ROOT_ID};

/// Default and largest number of results.
pub const QUERY_LIMIT: usize = 100;
pub const QUERY_LIMIT_MAX: usize = 1000;

/// What to look for. `kind: "screen"` means a frame placed directly on a page or section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum QueryKind {
    Page,
    Screen,
    Frame,
    Group,
    Rectangle,
    Ellipse,
    Text,
    Line,
    Polygon,
    Star,
    Vector,
    Boolean,
    Component,
    ComponentSet,
    Instance,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Query {
    /// CSS-like selector, combined with the other filters. Types: Page Screen Frame Group Rectangle
    /// Ellipse Text Line Polygon Star Vector Boolean Shape *; `#3:17`; attributes `[name^="Card"]`
    /// (= != ^= $= *= ~=, `i` = ignore case), numbers `[fontSize>=24]` `[width<44]` (also x y height
    /// rotation opacity), `[font="Inter"]`, colors `[fill="#1473E6"]` `[stroke=…]`, `[image]`,
    /// `[autoLayout=horizontal]`, `[device=phone]`, any property path `[text.align=center]`
    /// `[cornerRadius]` (bare = set); combinators `A B`, `A > B`, `A + B` (next sibling), `A ~ B`;
    /// `:visible` `:hidden` `:locked` (ancestors count) `:mask` `:empty` `:first-child` `:last-child`
    /// `:only-child` `:not(…)` `:is(…)` `:has(> Text)`; lists `A, B`.
    /// Design system: types Component ComponentSet Instance; `[component="Button"]` (an instance's
    /// set or main, `Button[Size=lg]`), `[variant.size=lg]`, `[bound="color/bg/*"]` (variables
    /// bound, also through styles; `*` = any), `[style="Body"]`, `:detached`.
    /// E.g. `Screen > Frame[autoLayout]:has(> Text[fontSize<12])`, `Instance[component="Button"][variant.kind=primary]`.
    pub selector: Option<String>,
    /// Where used: only layers that use this component (or set), variable, style or collection.
    pub uses: Option<NodeId>,
    /// Layer name contains this (case-insensitive).
    pub name: Option<String>,
    pub kind: Option<QueryKind>,
    /// Text layers whose content contains this (case-insensitive).
    pub text: Option<String>,
    /// Only inside this layer or page (default: the whole file).
    pub within: Option<NodeId>,
    /// Only visible (true) or hidden (false) layers.
    pub visible: Option<bool>,
    /// At most this many results (default 100, max 1000).
    pub limit: Option<usize>,
}

/// `hay` contains `needle_lc` (already lowercase), ignoring case; no allocation for ASCII needles.
fn contains_ci(hay: &str, needle_lc: &str) -> bool {
    if needle_lc.is_ascii() {
        let (h, n) = (hay.as_bytes(), needle_lc.as_bytes());
        return n.is_empty() || (n.len() <= h.len() && h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n)));
    }
    hay.to_lowercase().contains(needle_lc)
}

impl Query {
    fn matches(
        &self,
        doc: &Doc,
        n: &Node,
        name_lc: Option<&str>,
        text_lc: Option<&str>,
        sel: Option<&Selector>,
    ) -> bool {
        if n.kind == NodeKind::Document {
            return false;
        }
        if let Some(k) = self.kind {
            let ok = match k {
                QueryKind::Page => n.kind == NodeKind::Page,
                QueryKind::Screen => doc.is_screen(n.id),
                QueryKind::Frame => n.kind == NodeKind::Frame,
                QueryKind::Group => n.kind == NodeKind::Group,
                QueryKind::Rectangle => n.kind == NodeKind::Rectangle,
                QueryKind::Ellipse => n.kind == NodeKind::Ellipse,
                QueryKind::Text => n.kind == NodeKind::Text,
                QueryKind::Line => n.kind == NodeKind::Line,
                QueryKind::Polygon => n.kind == NodeKind::Polygon,
                QueryKind::Star => n.kind == NodeKind::Star,
                QueryKind::Vector => n.kind == NodeKind::Vector,
                QueryKind::Boolean => n.kind == NodeKind::BooleanOp,
                QueryKind::Component => n.kind == NodeKind::Component,
                QueryKind::ComponentSet => n.kind == NodeKind::ComponentSet,
                QueryKind::Instance => n.kind == NodeKind::Instance,
            };
            if !ok {
                return false;
            }
        }
        if let Some(q) = name_lc
            && !contains_ci(&n.name, q)
        {
            return false;
        }
        if let Some(q) = text_lc
            && !n.text.as_ref().is_some_and(|t| contains_ci(&t.characters, q))
        {
            return false;
        }
        if let Some(v) = self.visible
            && n.visible != v
        {
            return false;
        }
        sel.is_none_or(|s| s.matches(doc, n.id))
    }
}

impl Doc {
    /// Where definition `def` is used (Figma's "where used"), sorted by id: a component's
    /// instances (placed and nested; a set's: its variants'), the layers, styles and variables
    /// bound to a variable (aliases included), the layers linked to a style, the pages and layers
    /// choosing a collection's mode. Empty for anything else.
    pub fn where_used(&self, def: NodeId) -> Vec<NodeId> {
        let Some(n) = self.get(def) else { return vec![] };
        let refs: Vec<crate::Ref> = match n.kind {
            NodeKind::Component => vec![crate::Ref::Component(def)],
            NodeKind::ComponentSet => self
                .children(def)
                .iter()
                .filter(|c| self.get(**c).is_some_and(|c| c.kind == NodeKind::Component))
                .map(|c| crate::Ref::Component(*c))
                .collect(),
            NodeKind::Variable => vec![crate::Ref::Variable(def)],
            NodeKind::Style => vec![crate::Ref::Style(def)],
            NodeKind::VariableCollection => vec![crate::Ref::Collection(def)],
            _ => vec![],
        };
        let mut out: Vec<NodeId> = refs.iter().flat_map(|r| self.users_of(r)).collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Ids of every node under `root` (inclusive) that satisfies `pred`, in document order.
    pub fn find(&self, root: NodeId, mut pred: impl FnMut(&Node) -> bool) -> Vec<NodeId> {
        self.subtree(root).into_iter().filter(|id| self.get(*id).is_some_and(&mut pred)).collect()
    }

    /// Run a [`Query`]. Unknown `within` → no results; an invalid selector → why.
    pub fn query(&self, q: &Query) -> Result<Vec<NodeId>, SelectorError> {
        let sel = q.selector.as_deref().map(Selector::parse).transpose()?;
        let name = q.name.as_deref().map(str::to_lowercase).filter(|s| !s.is_empty());
        let text = q.text.as_deref().map(str::to_lowercase).filter(|s| !s.is_empty());
        let limit = q.limit.unwrap_or(QUERY_LIMIT).min(QUERY_LIMIT_MAX);
        let users: Option<std::collections::HashSet<NodeId>> = q.uses.map(|d| self.where_used(d).into_iter().collect());
        let root = q.within.unwrap_or(ROOT_ID);
        let mut out = vec![];
        // Depth-first walk (same order as `subtree`) that stops at the limit.
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let Some(n) = self.get(id) else { continue };
            if users.as_ref().is_none_or(|u| u.contains(&id))
                && q.matches(self, n, name.as_deref(), text.as_deref(), sel.as_ref())
            {
                out.push(id);
                if out.len() >= limit {
                    break;
                }
            }
            // The whole file = its pages (definitions are reached through `within`).
            if id == ROOT_ID {
                stack.extend(self.pages().iter().rev());
            } else {
                stack.extend(self.children(id).iter().rev());
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Actor, Op, Transaction};
    use vangogh_schema::TextData;

    fn add(doc: &mut Doc, id: &str, kind: NodeKind, parent: NodeId, name: &str) -> NodeId {
        let id: NodeId = id.parse().unwrap();
        let index = doc.index_for_append(parent);
        let mut n = Node::new(id, kind, Some(parent), index, name);
        if kind == NodeKind::Text {
            n.text = Some(TextData { characters: format!("{name} label"), ..TextData::default() });
        }
        doc.apply(Transaction::new(vec![Op::create(n)], Actor::System, "add")).unwrap();
        id
    }

    #[test]
    fn finds_by_name_kind_text_scope_and_visibility() {
        let mut doc = Doc::new_with_page("Page 1");
        let page = doc.pages()[0];
        let login = add(&mut doc, "1:1", NodeKind::Frame, page, "Login");
        let card = add(&mut doc, "1:2", NodeKind::Frame, login, "Card");
        let btn = add(&mut doc, "1:3", NodeKind::Rectangle, card, "Primary Button");
        let label = add(&mut doc, "1:4", NodeKind::Text, card, "Sign in");
        let home = add(&mut doc, "1:5", NodeKind::Frame, page, "Home");
        let btn2 = add(&mut doc, "1:6", NodeKind::Rectangle, home, "button / secondary");
        doc.apply(Transaction::new(vec![Op::set(btn2, "visible", false)], Actor::System, "hide")).unwrap();

        let q = |q: Query| doc.query(&q).unwrap();
        assert_eq!(q(Query { name: Some("BUTTON".into()), ..Default::default() }), vec![btn, btn2]);
        assert_eq!(q(Query { kind: Some(QueryKind::Screen), ..Default::default() }), vec![login, home]);
        assert_eq!(
            q(Query { kind: Some(QueryKind::Frame), within: Some(login), ..Default::default() }),
            vec![login, card]
        );
        assert_eq!(q(Query { text: Some("sign IN".into()), ..Default::default() }), vec![label]);
        assert_eq!(q(Query { name: Some("button".into()), visible: Some(true), ..Default::default() }), vec![btn]);
        assert_eq!(q(Query { kind: Some(QueryKind::Page), ..Default::default() }), vec![page]);
        assert_eq!(q(Query { limit: Some(2), ..Default::default() }).len(), 2);
        assert!(q(Query { within: Some("9:9".parse().unwrap()), ..Default::default() }).is_empty());
        assert_eq!(doc.find(page, |n| n.kind == NodeKind::Rectangle), vec![btn, btn2]);
        // A selector narrows the other filters.
        let sel = |s: &str, more: Query| doc.query(&Query { selector: Some(s.into()), ..more });
        assert_eq!(sel("Screen > Frame", Query::default()).unwrap(), vec![card]);
        assert_eq!(sel("Rect", Query { name: Some("button".into()), ..Default::default() }).unwrap(), vec![btn, btn2]);
        assert_eq!(sel("Rect:visible", Query { within: Some(home), ..Default::default() }).unwrap(), vec![]);
        assert_eq!(sel("Frame > *", Query { limit: Some(1), ..Default::default() }).unwrap(), vec![card]);
        assert!(sel("Frame >", Query::default()).unwrap_err().message.contains("found the end"));
        assert!(contains_ci("Ünïcode Button", "ünï") && contains_ci("abc", "") && !contains_ci("ab", "abc"));
    }
}
