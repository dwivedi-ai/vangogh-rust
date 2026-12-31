//! Shared judgment calls: what a layer's name says, whether it looks interactive, what it should
//! be called, and whether its paints show.

use crate::ds::RoleExt;
use crate::index::{Ctx, LintNode};
use vangogh_schema::{Node, NodeKind, Paint, Role};

/// Lowercase words of a layer name: split on anything non-alphanumeric, camelCase humps and
/// letter/digit boundaries (`"primaryBtn-2"` → `primary`, `btn`, `2`).
pub fn name_words(name: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let mut cur = String::new();
    let mut prev: Option<char> = None;
    for c in name.chars() {
        if !c.is_alphanumeric() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev = None;
            continue;
        }
        let boundary =
            prev.is_some_and(|p| (p.is_lowercase() && c.is_uppercase()) || (p.is_alphabetic() != c.is_alphabetic()));
        if boundary && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        cur.extend(c.to_lowercase());
        prev = Some(c);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Words that mark an interactive element, and the role they imply.
const INTERACTIVE_WORDS: &[(&str, Role)] = &[
    ("button", Role::Button),
    ("btn", Role::Button),
    ("cta", Role::Button),
    ("link", Role::Link),
    ("tab", Role::Tab),
    ("toggle", Role::Switch),
    ("switch", Role::Switch),
    ("checkbox", Role::Checkbox),
    ("radio", Role::Radio),
    ("input", Role::TextField),
    ("field", Role::TextField),
    ("textfield", Role::TextField),
];

/// Words that mark a container of interactive things or a part of one, not the thing itself
/// ("Tab bar", "Button group", "Button background"), when they come after the interactive word.
const NOT_INTERACTIVE_WORDS: &[&str] = &[
    "bar",
    "bars",
    "group",
    "groups",
    "list",
    "row",
    "rows",
    "stack",
    "container",
    "wrapper",
    "section",
    "nav",
    "navigation",
    "menu",
    "tabs",
    "buttons",
    "links",
    "fields",
    "toolbar",
    "panel",
    "area",
    "header",
    "footer",
    "bg",
    "background",
    "label",
    "text",
    "title",
    "shadow",
    "outline",
    "border",
    "icon",
    "glyph",
    "fill",
    "track",
    "thumb",
];

/// Why a layer counts as interactive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Interactive {
    /// Its semantics give it an interactive role.
    Role(Role),
    /// Its component's name has an interactive word.
    Component { word: &'static str, role: Role },
    /// Its layer name has an interactive word.
    Name { word: &'static str, role: Role },
    /// It looks like a button or field: a filled or outlined box around one short label.
    Shape,
}

impl Interactive {
    /// The role it most likely has.
    pub fn role(&self) -> Role {
        match self {
            Interactive::Role(r) => *r,
            Interactive::Component { role, .. } | Interactive::Name { role, .. } => *role,
            Interactive::Shape => Role::Button,
        }
    }

    /// Short machine-readable reason (`role`, `component`, `name`, `shape`).
    pub fn reason(&self) -> &'static str {
        match self {
            Interactive::Role(_) => "role",
            Interactive::Component { .. } => "component",
            Interactive::Name { .. } => "name",
            Interactive::Shape => "shape",
        }
    }
}

/// The interactive word of a name and its role. The last telling word decides, as English puts
/// the head noun last: "Icon button" is a button, "Button icon" and "Tab bar" are not.
fn interactive_word(name: &str) -> Option<(&'static str, Role)> {
    // Most names have no interactive word at all: skip splitting them (no allocation).
    let has = |k: &str| name.as_bytes().windows(k.len()).any(|w| w.eq_ignore_ascii_case(k.as_bytes()));
    if name.is_ascii() && !INTERACTIVE_WORDS.iter().any(|(k, _)| has(k)) {
        return None;
    }
    for w in name_words(name).iter().rev() {
        if NOT_INTERACTIVE_WORDS.contains(&w.as_str()) {
            return None;
        }
        if let Some((k, r)) = INTERACTIVE_WORDS.iter().find(|(k, _)| k == w) {
            return Some((k, *r));
        }
    }
    None
}

/// Whether entry `i` looks interactive. Its semantics decide when they give a role
/// (and `use_semantics` is set); otherwise names, component names and shape heuristics do
/// ([`Ctx::looks_interactive`], computed once per run). Text layers are never interactive by
/// heuristics (inline links are exempt from target sizes).
pub fn interactive(cx: &Ctx, i: usize, use_semantics: bool) -> Option<Interactive> {
    if use_semantics && let Some(role) = cx.semantics(i).and_then(|s| s.role) {
        return role.is_interactive().then_some(Interactive::Role(role));
    }
    cx.looks_interactive(i)
}

/// The name, component and shape heuristics of [`interactive`], without semantics.
pub(crate) fn heuristic_interactive(cx: &Ctx, i: usize) -> Option<Interactive> {
    let n = cx.node(i);
    let node = n.node;
    if !node.kind.is_scene() || matches!(node.kind, NodeKind::Text | NodeKind::Line) || cx.is_screen(i) {
        return None;
    }
    let found = if let Some(c) = cx.component_name(i)
        && let Some((word, role)) = interactive_word(&c)
    {
        Interactive::Component { word, role }
    } else if let Some((word, role)) = interactive_word(&node.name) {
        Interactive::Name { word, role }
    } else {
        // Labels that only inform look like small buttons: "New" badges, status tags, avatars.
        // The layer's name says so, or the component it is (a Tooltip's variant `Placement=top`).
        let says = |name: &str| name_words(name).iter().any(|w| NOT_CONTROL_WORDS.contains(&w.as_str()));
        if n.bounds.h < 24.0 || n.bounds.w < 24.0 || says(&node.name) || cx.component_name(i).is_some_and(|c| says(&c))
        {
            return None;
        }
        button_label(cx, i)?;
        Interactive::Shape
    };
    // A layer holding main components (a design system's documentation frame named after its
    // component) is a container of definitions, not a control.
    let holds_mains = node.kind != NodeKind::Component
        && (i + 1..n.end).any(|d| matches!(cx.node(d).node.kind, NodeKind::Component | NodeKind::ComponentSet));
    // Inside an image (a figure's diagram) or a decorative layer, shapes are parts of one picture
    // to assistive technology, not controls.
    let in_picture = std::iter::successors(n.parent, |p| cx.node(*p).parent)
        .any(|p| cx.semantics(p).and_then(|s| s.role).is_some_and(|r| matches!(r, Role::Image | Role::Presentation)));
    (!holds_mains && !in_picture).then_some(found)
}

/// Names of button-shaped things that aren't controls.
const NOT_CONTROL_WORDS: &[&str] = &[
    "badge",
    "tag",
    "tags",
    "status",
    "label",
    "avatar",
    "tooltip",
    "toast",
    "counter",
    "indicator",
    "pill",
    "title",
    "callout",
    "banner",
    "code",
];

/// The label of a button-shaped container: a frame or group (≤ 96 px tall, ≤ 3 visible children)
/// (the shape heuristic also wants it at least 24×24 and not named like a badge or tag)
/// with exactly one short single-line text child (≤ 32 characters, ≤ 4 words, smaller than
/// 24 px) on a visible background (its own fill or stroke, or a filled rectangle under the
/// text). Returns the text entry.
pub fn button_label(cx: &Ctx, i: usize) -> Option<usize> {
    let n = cx.node(i);
    if !(n.node.kind.is_frame_like() || n.node.kind == NodeKind::Group) || cx.is_screen(i) || n.bounds.h > 96.0 {
        return None;
    }
    let kids: Vec<usize> = cx.children(i).filter(|c| cx.node(*c).node.visible).collect();
    if kids.is_empty() || kids.len() > 3 {
        return None;
    }
    let texts: Vec<usize> = kids.iter().copied().filter(|c| cx.node(*c).node.kind == NodeKind::Text).collect();
    let [t] = texts.as_slice() else { return None };
    let tn = cx.node(*t);
    let td = tn.node.text.as_ref()?;
    let label = td.characters.trim();
    if label.is_empty() || label.contains('\n') || label.chars().count() > 32 || label.split_whitespace().count() > 4 {
        return None;
    }
    if td.font_size >= 24.0 {
        return None;
    }
    // A border on some sides only (a rule above a block) is a separator, not a button's outline.
    let outlined = has_visible_stroke(n.node)
        && n.node
            .stroke_style
            .as_ref()
            .and_then(|s| s.weights)
            .is_none_or(|w| w.top.min(w.right).min(w.bottom).min(w.left) > 0.0);
    let own_background = n.node.kind.is_frame_like() && (has_visible_fill(n.node) || outlined);
    let rect_background = kids.iter().any(|c| {
        let r = cx.node(*c);
        r.node.kind == NodeKind::Rectangle
            && (has_visible_fill(r.node) || has_visible_stroke(r.node))
            && r.bounds.inflate(0.5).contains_rect(&tn.bounds)
    });
    (own_background || rect_background).then_some(*t)
}

/// A variant's values (its name, `State=Disabled`) say it is the disabled or inactive state:
/// some property has the value `disabled` or `inactive` (`State=Disabled`), or a property named
/// `Disabled` / `Inactive` is on (`Disabled=true`, `yes`, `on`). Case doesn't matter.
pub fn inactive_variant(name: &str) -> bool {
    let is = |s: &str, words: &[&str]| words.iter().any(|w| s.eq_ignore_ascii_case(w));
    vangogh_schema::variant_values(name).is_some_and(|values| {
        values.iter().any(|(k, v)| {
            is(v, &["disabled", "inactive"]) || (is(k, &["disabled", "inactive"]) && is(v, &["true", "yes", "on"]))
        })
    })
}

/// Entry `i` belongs to an inactive control: it is in (or is) a disabled variant of a component
/// set, or in an instance of one. WCAG 1.4.3 exempts the text of inactive components from
/// contrast, and design systems document a disabled text color for exactly this. Only the
/// component state counts: a layer's name or the variable its color is bound to is a choice of
/// look, not a state, and exempting it would let any text opt out.
pub fn inactive(cx: &Ctx, i: usize) -> bool {
    let doc = cx.doc;
    let variant_in_set = |n: &Node| {
        n.kind == NodeKind::Component
            && n.parent.and_then(|p| doc.get(p)).is_some_and(|p| p.kind == NodeKind::ComponentSet)
            && inactive_variant(&n.name)
    };
    let mut at = Some(i);
    while let Some(a) = at {
        let n = cx.node(a).node;
        let main = n.instance.as_ref().and_then(|d| doc.get(d.component_id));
        if variant_in_set(n) || main.is_some_and(&variant_in_set) {
            return true;
        }
        at = cx.node(a).parent;
    }
    false
}

pub fn has_visible_fill(n: &Node) -> bool {
    n.fills.iter().any(Paint::is_drawn)
}

pub fn has_visible_stroke(n: &Node) -> bool {
    n.stroke_weight > 0.0 && n.strokes.iter().any(Paint::is_drawn)
}

pub fn has_image_fill(n: &Node) -> bool {
    n.fills.iter().any(|p| matches!(p, Paint::Image { .. }) && p.is_drawn())
}

pub fn has_visible_effects(n: &Node) -> bool {
    n.effects.as_ref().is_some_and(|e| !e.is_empty())
}

/// Base words of the names tools give new layers.
const DEFAULT_BASES: &[&str] = &[
    "frame",
    "group",
    "rectangle",
    "rect",
    "ellipse",
    "line",
    "polygon",
    "star",
    "vector",
    "text",
    "image",
    "boolean",
    "union",
    "subtract",
    "intersect",
    "exclude",
    "component",
    "instance",
    "section",
    "slice",
    "arrow",
    "path",
    "shape",
    "layer",
];

/// A tool-generated name: `"Frame"`, `"Rectangle 12"`, `"text 3"` (one base word, optionally a
/// number).
pub fn is_default_name(name: &str) -> bool {
    let name = name.trim();
    let base = match name.rsplit_once(' ') {
        Some((b, n)) if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => b.trim_end(),
        _ => name,
    };
    DEFAULT_BASES.iter().any(|d| base.eq_ignore_ascii_case(d))
}

/// [`is_default_name`] for a layer of `kind`: a name a tool gives only to some kinds isn't a
/// default name on others ("Arrow" is the arrow tool's line, but a text "→" named Arrow is named).
pub fn is_default_name_of(kind: NodeKind, name: &str) -> bool {
    let base = name.trim().split(' ').next().unwrap_or_default();
    is_default_name(name) && (!base.eq_ignore_ascii_case("arrow") || matches!(kind, NodeKind::Line | NodeKind::Vector))
}

/// First line of a text, at most 40 characters (how text layers are named after their content).
pub fn text_name(characters: &str) -> Option<String> {
    let first = characters.lines().map(str::trim).find(|l| !l.is_empty())?;
    let mut s: String = first.chars().take(40).collect();
    s = s.trim_end().to_string();
    (!s.is_empty()).then_some(s)
}

/// A better name for entry `i`, when its content makes one clear.
pub fn suggest_name(cx: &Ctx, i: usize) -> Option<String> {
    let n: &LintNode = cx.node(i);
    let node = n.node;
    let (w, h) = (n.bounds.w, n.bounds.h);
    let small = w <= 48.0 && h <= 48.0;
    match node.kind {
        NodeKind::Text => node.text.as_ref().and_then(|t| text_name(&t.characters)),
        NodeKind::Line => Some("Divider".into()),
        NodeKind::Rectangle | NodeKind::Ellipse => {
            if has_image_fill(node) {
                let round = node.kind == NodeKind::Ellipse && (w - h).abs() <= 1.0 && w <= 128.0;
                return Some(if round { "Avatar" } else { "Image" }.into());
            }
            let thin = (h <= 2.0 && w >= 16.0) || (w <= 2.0 && h >= 16.0);
            if node.kind == NodeKind::Rectangle && thin {
                return Some("Divider".into());
            }
            // The bottom layer filling most of its parent is the parent's background.
            let parent = n.parent?;
            let p = cx.node(parent);
            let first_child = cx.children(parent).next() == Some(i);
            let area = |r: &vangogh_geometry::Rect| r.w * r.h;
            if first_child
                && p.node.kind.is_scene()
                && area(&p.bounds) > 0.0
                && area(&n.bounds) >= 0.9 * area(&p.bounds)
            {
                return Some("Background".into());
            }
            None
        }
        NodeKind::Vector | NodeKind::BooleanOp | NodeKind::Star | NodeKind::Polygon => {
            small.then(|| "Icon".to_string())
        }
        k if k.is_frame_like() || k == NodeKind::Group => {
            if cx.looks_interactive(i) == Some(Interactive::Shape)
                && let Some(t) = button_label(cx, i)
            {
                let label = text_name(&cx.node(t).node.text.as_ref()?.characters)?;
                let lower = label.to_lowercase();
                return Some(if lower.ends_with("button") { label } else { format!("{label} button") });
            }
            let kids: Vec<usize> = cx.children(i).collect();
            if kids.is_empty() {
                return (node.kind.is_frame_like() && has_image_fill(node)).then(|| "Image".to_string());
            }
            // Name a container after its most prominent text (largest font, then topmost).
            let mut best: Option<(f64, f64, usize)> = None;
            for c in kids {
                let cn = cx.node(c);
                if let Some(t) = cn.node.text.as_ref()
                    && cn.node.visible
                    && text_name(&t.characters).is_some()
                {
                    let key = (t.font_size, -cn.bounds.y, c);
                    if best.is_none_or(|b| key.0 > b.0 || (key.0 == b.0 && key.1 > b.1)) {
                        best = Some(key);
                    }
                }
            }
            best.and_then(|(_, _, t)| text_name(&cx.node(t).node.text.as_ref()?.characters))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_variants_by_their_values() {
        for yes in ["State=Disabled", "Size=lg, State=disabled", "Disabled=true", "inactive=Yes", "Status=Inactive"] {
            assert!(inactive_variant(yes), "{yes}");
        }
        for no in ["State=default", "Disabled=false", "Disabled", "Button/Disabled", "Label=Disabled text", ""] {
            assert!(!inactive_variant(no), "{no}");
        }
    }

    #[test]
    fn splits_names_into_words() {
        assert_eq!(name_words("primaryBtn-2"), vec!["primary", "btn", "2"]);
        assert_eq!(name_words("Close button"), vec!["close", "button"]);
        assert_eq!(name_words("Button/Primary/Large"), vec!["button", "primary", "large"]);
        assert_eq!(name_words("TabBar"), vec!["tab", "bar"]);
        assert_eq!(name_words("  "), Vec::<String>::new());
    }

    #[test]
    fn interactive_words_skip_containers_and_parts() {
        assert_eq!(interactive_word("Close button").map(|w| w.1), Some(Role::Button));
        assert_eq!(interactive_word("submitBtn").map(|w| w.1), Some(Role::Button));
        assert_eq!(interactive_word("Terms link").map(|w| w.1), Some(Role::Link));
        assert_eq!(interactive_word("Email field").map(|w| w.1), Some(Role::TextField));
        assert_eq!(interactive_word("Dark mode toggle").map(|w| w.1), Some(Role::Switch));
        assert_eq!(interactive_word("IconButton/Small").map(|w| w.1), Some(Role::Button));
        assert_eq!(interactive_word("Nav link").map(|w| w.1), Some(Role::Link));
        for no in [
            "Tab bar",
            "Button group",
            "Button background",
            "Button icon",
            "Table",
            "Tablet frame",
            "Linked list",
            "Card",
        ] {
            assert!(interactive_word(no).is_none(), "{no}");
        }
    }

    #[test]
    fn default_names() {
        for yes in ["Frame", "Frame 3", "Rectangle 12", "text", "Ellipse 1", "Vector", "Group 10", "Union"] {
            assert!(is_default_name(yes), "{yes}");
        }
        for no in ["Frame of mind", "Card", "Rectangle bg", "Hero 2", "Button 1", "3", ""] {
            assert!(!is_default_name(no), "{no}");
        }
        assert_eq!(text_name("\n  Sign in  \nnow").as_deref(), Some("Sign in"));
        assert_eq!(text_name("   "), None);
    }
}
