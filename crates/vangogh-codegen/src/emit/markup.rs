//! Writes the element tree for HTML and JSX: tags, attributes, text, inline SVG and component
//! references. The caller decides how each node's class is written (a class name, a CSS-module
//! reference or Tailwind utilities) through a callback that also sees the node's [`Ctx`].

use std::collections::{BTreeSet, HashSet};
use vangogh_schema::NodeId;

use crate::Options;
use crate::emit::react::{JsxComponents, PropNames, prop_names};
use crate::emit::web::{self, Ctx, Flavor, Inline, Rule, StrokeSvg, SvgShape};
use crate::ir::*;
use crate::names::{html_attr, html_comment, html_text, js_string, type_name};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Dialect {
    Html,
    Jsx,
}

/// What an element's styling puts on its tag, and before it.
#[derive(Default)]
pub(crate) struct Styling {
    /// Its class attribute (`class="x"`, `className={styles.x}`, …), if any.
    pub class: Option<String>,
    /// Its `style` attribute, if any: what a class can't hold ([`Rule::inline`]).
    pub style: Option<String>,
    /// Comments to write before it.
    pub comments: Vec<String>,
}

/// Called once per element: its [`Styling`].
pub(crate) type ClassAttr<'a> = &'a mut dyn FnMut(&IrNode, Ctx) -> Styling;

/// Called once per element inside a text layer (a styled range, a paragraph, a list marker):
/// its class attribute for `rule`, if any. `hint` says what it is (`span`, `paragraph`).
pub(crate) type SubClass<'a> = &'a mut dyn FnMut(&IrNode, &'static str, &Rule) -> Option<String>;

/// Imports a JSX file needs for referenced components: (specifier, path), the specifier `Card`
/// or `Card as LinkedCard`.
pub(crate) type Imports = BTreeSet<(String, String)>;

pub(crate) struct Writer<'a> {
    pub dialect: Dialect,
    pub flavor: Flavor,
    pub opts: &'a Options,
    pub out: String,
    pub imports: Imports,
    /// Returns the class attribute (`class="x"`, `className={styles.x}`, …), if any, and
    /// comments to write before the element.
    pub class_attr: ClassAttr<'a>,
    /// Returns the class attribute of an element inside a text layer.
    pub sub_class: SubClass<'a>,
    /// Comments for the root element (JSX cannot put them inside `return (…)`).
    pub root_comments: Vec<String>,
    /// JSX: the components the file set defines or links: their instances are referenced
    /// (`<Button label="Save" />`, imported from `./Button` or the code link), not expanded.
    pub components: &'a JsxComponents,
    /// Writing a component definition: its props. Bound text is the prop, bound layers show
    /// when it is true, and the root takes the caller's `className`.
    pub props: Option<&'a PropNames>,
}

/// A link or a button: HTML allows no link (and no button) inside one.
fn is_control(tag: &str) -> bool {
    matches!(tag, "a" | "button")
}

/// Placement classes a reference passes win over the definition's own: the definition's root
/// rule is `:where()`-wrapped (CSS) or the reference's utilities are `!important` (Tailwind).
pub(crate) const CLASS_PROP: &str = "className";

/// A reversed stack creates a CSS stacking context. Without an explicit level on its
/// outer siblings, the browser paints that entire stack over later static flex items.
/// Mark only branches that need stacking, once per exported tree.
fn mark_stacks(n: &IrNode, parents: &mut HashSet<NodeId>) -> bool {
    let mut needed = n.children.len() > 1 && n.layout.auto_layout.as_ref().is_some_and(|al| al.reverse_z);
    for child in &n.children {
        needed |= mark_stacks(child, parents);
    }
    if needed && n.children.len() > 1 {
        parents.insert(n.source);
    }
    needed
}

/// Whether the browser paints the element of `r` after the plain items of its flow: positioned,
/// or making a stacking context (see-through, turned, filtered, masked, blended).
fn raised(r: &Rule) -> bool {
    r.decls.iter().any(|d| match d.prop {
        "position" => d.value != "static",
        "opacity" | "transform" | "filter" | "backdrop-filter" | "mask-image" | "clip-path" => true,
        "mix-blend-mode" => d.value != "normal",
        "isolation" => d.value == "isolate",
        _ => false,
    })
}

/// What a component definition's SVG ids start with: its use's own prefix (React's `useId`),
/// so two uses on one page don't share the first one's clips, masks, filters and gradients.
pub(crate) const USE_ID: &str = "uid";

/// A definition's `<defs>` markup with its ids and references to them prefixed ([`USE_ID`]).
fn scope_ids(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    loop {
        let next = [(" id=\"", true), ("=\"url(#", false)]
            .into_iter()
            .filter_map(|(pat, id)| rest.find(pat).map(|i| (i, pat, id)))
            .min_by_key(|(i, ..)| *i);
        let Some((i, pat, id)) = next else {
            out.push_str(rest);
            return out;
        };
        out.push_str(&rest[..i]);
        rest = &rest[i + pat.len()..];
        let end = rest.find('"').unwrap_or(rest.len());
        let value = &rest[..end];
        out.push_str(&if id {
            format!(" id={{`${{{USE_ID}}}{value}`}}")
        } else {
            format!("={{`url(#${{{USE_ID}}}{value}`}}")
        });
        rest = rest.get(end + 1..).unwrap_or("");
    }
}

impl Writer<'_> {
    /// Writing a component definition, whose SVG ids each use prefixes ([`USE_ID`]).
    fn scoped(&self) -> bool {
        self.dialect == Dialect::Jsx && self.props.is_some()
    }

    fn attr(&self, name: &str, value: &str) -> String {
        match self.dialect {
            Dialect::Html => format!("{name}=\"{}\"", html_attr(value)),
            Dialect::Jsx => {
                let name = jsx_attr_name(name);
                if name == "src" {
                    return format!("src={{{}}}", web::bundled_url(value));
                }
                if self.scoped() && name == "id" {
                    return format!("id={{`${{{USE_ID}}}{value}`}}");
                }
                if self.scoped() && value.contains("url(#") {
                    return format!("{name}={{`{}`}}", value.replace("url(#", &format!("url(#${{{USE_ID}}}")));
                }
                if JSX_NUMBER_ATTRS.contains(&name.as_str()) && value.parse::<i32>().is_ok() {
                    return format!("{name}={{{value}}}");
                }
                if value.chars().any(|c| matches!(c, '"' | '\\' | '{' | '}' | '&' | '<' | '>') || c.is_control()) {
                    format!("{name}={{{}}}", js_string(value))
                } else {
                    format!("{name}=\"{value}\"")
                }
            }
        }
    }

    fn comment(&self, pad: &str, text: &str) -> String {
        match self.dialect {
            Dialect::Html => format!("{pad}<!-- {} -->\n", html_comment(text)),
            Dialect::Jsx => format!("{pad}{{/* {} */}}\n", crate::names::block_comment(text)),
        }
    }

    fn comments(&mut self, ctx: Ctx, pad: &str, comments: Vec<String>) {
        if ctx.parent.is_none() && self.dialect == Dialect::Jsx {
            self.root_comments.extend(comments);
            return;
        }
        for c in comments {
            let line = self.comment(pad, &c);
            self.out.push_str(&line);
        }
    }

    fn text(&self, s: &str) -> String {
        match self.dialect {
            Dialect::Html => html_text(s),
            Dialect::Jsx => {
                let simple = !s.is_empty()
                    && !s
                        .chars()
                        .any(|c| matches!(c, '{' | '}' | '<' | '>' | '&' | '"' | '\'' | '\\') || c.is_control())
                    && !s.starts_with(' ')
                    && !s.ends_with(' ')
                    && !s.contains("  ");
                if simple { s.to_string() } else { format!("{{{}}}", js_string(s)) }
            }
        }
    }

    /// Write `n` (and its subtree) at `depth` (indent = 2 × depth spaces).
    pub fn node(&mut self, n: &IrNode, ctx: Ctx, depth: usize) {
        let mut stacks = HashSet::new();
        mark_stacks(n, &mut stacks);
        self.write(n, ctx, depth, &stacks);
    }

    fn write(&mut self, n: &IrNode, ctx: Ctx, depth: usize, stacks: &HashSet<NodeId>) {
        // A layer a boolean property shows: rendered when it's true.
        if let Some(prop) = self.bound(n.bind.as_ref().and_then(|b| b.visible.as_deref())) {
            let pad = "  ".repeat(depth);
            self.out.push_str(&format!("{pad}{{{prop} && (\n"));
            self.element(n, ctx, depth + 1, stacks);
            self.out.push_str(&format!("{pad})}}\n"));
            return;
        }
        self.element(n, ctx, depth, stacks);
    }

    /// The local of a prop wired to a layer (definitions only).
    fn bound(&self, prop: Option<&str>) -> Option<String> {
        Some(self.props?.get(prop?)?.local.clone())
    }

    fn element(&mut self, n: &IrNode, ctx: Ctx, depth: usize, stacks: &HashSet<NodeId>) {
        let pad = "  ".repeat(depth);
        // A component with a code link, or defined alongside, is referenced, not expanded (JSX).
        if self.dialect == Dialect::Jsx
            && let Some(c) = n
                .component
                .as_ref()
                .filter(|c| c.import.is_some() || c.source.is_some_and(|s| self.components.defs.contains_key(&s)))
        {
            self.component(n, c, ctx, &pad);
            return;
        }
        let el = web::element(n, ctx.inline_tag, self.opts);
        let mut attrs: Vec<String> = Vec::new();
        let Styling { class, style, comments } = (self.class_attr)(n, ctx);
        self.comments(ctx, &pad, comments);
        // A definition's root also takes the class its reference passes.
        let class = match (self.props.is_some() && ctx.parent.is_none(), class) {
            (true, Some(c)) => Some(merge_class(&c)),
            (true, None) => Some(format!("{CLASS_PROP}={{{CLASS_PROP}}}")),
            (false, c) => c,
        };
        attrs.extend(class);
        attrs.extend(style);
        if el.tag == "svg"
            && let Some(vb) = web::view_box(n)
        {
            attrs.push(self.attr("viewBox", &vb));
            attrs.push(self.attr("preserveAspectRatio", "none"));
        }
        for (k, v) in &el.attrs {
            attrs.push(self.attr(k, v));
        }
        let open = if attrs.is_empty() { format!("<{}", el.tag) } else { format!("<{} {}", el.tag, attrs.join(" ")) };

        match n.kind {
            IrKind::Text => {
                let links = !(ctx.in_control || is_control(el.tag));
                if !links && n.text.as_ref().is_some_and(|t| t.runs.iter().any(|r| r.style.link.is_some())) {
                    let note = "Its links are written as text: HTML puts no link inside a link or a button.";
                    self.comments(ctx, &pad, vec![note.into()]);
                }
                let content = match self.bound(n.bind.as_ref().and_then(|b| b.text.as_deref())) {
                    Some(prop) => format!("{{{prop}}}"),
                    None => match web::text_content(n, self.flavor, links) {
                        Some(inlines) => inlines.iter().map(|i| self.inline(n, i)).collect(),
                        None => self.text(n.text.as_ref().map(|t| t.content.as_str()).unwrap_or("")),
                    },
                };
                self.out.push_str(&format!("{pad}{open}>{content}</{}>\n", el.tag));
            }
            IrKind::Image if el.tag == "img" => {
                let close = if self.dialect == Dialect::Jsx { " />" } else { ">" };
                self.out.push_str(&format!("{pad}{open}{close}\n"));
            }
            IrKind::Vector => {
                let mut notes = Vec::new();
                let (paths, defs) = web::svg_paths(n, self.flavor, &mut notes);
                for note in &notes {
                    let c = self.comment(&pad, note);
                    self.out.push_str(&c);
                }
                if paths.is_empty() && defs.is_empty() {
                    let close = if self.dialect == Dialect::Jsx { " />" } else { "></svg>" };
                    self.out.push_str(&format!("{pad}{open}{close}\n"));
                    return;
                }
                self.out.push_str(&format!("{pad}{open}>\n"));
                if !defs.is_empty() {
                    let d = defs.join("");
                    let d = if self.dialect == Dialect::Jsx {
                        d.replace("stop-color=", "stopColor=")
                            .replace("stop-opacity=", "stopOpacity=")
                            .replace("clip-rule=", "clipRule=")
                            .replace("fill-rule=", "fillRule=")
                            .replace("flood-color=", "floodColor=")
                            .replace("flood-opacity=", "floodOpacity=")
                            .replace("color-interpolation-filters=", "colorInterpolationFilters=")
                    } else {
                        d
                    };
                    let d = if self.scoped() { scope_ids(&d) } else { d };
                    self.out.push_str(&format!("{pad}  <defs>{d}</defs>\n"));
                }
                let inner = format!("{pad}  ");
                for p in &paths {
                    self.shape(&inner, p);
                }
                self.out.push_str(&format!("{pad}</svg>\n"));
            }
            _ => {
                // A dashed stroke: an SVG over the content, written last.
                let stroke = web::stroke_svg(n, self.flavor);
                if n.children.is_empty() && stroke.is_none() {
                    let close =
                        if self.dialect == Dialect::Jsx { " />".to_string() } else { format!("></{}>", el.tag) };
                    self.out.push_str(&format!("{pad}{open}{close}\n"));
                    return;
                }
                self.out.push_str(&format!("{pad}{open}>\n"));
                let mut first = true;
                let stack = stacks.contains(&n.source) || self.out_of_order(n, ctx, el.phrasing);
                let reverse = n.layout.auto_layout.as_ref().is_some_and(|al| al.reverse_z);
                // Out of an auto layout, the layers above a mask are held by one box that shows
                // them through it, as one picture (`mask::group_rule`).
                let grouped = n.layout.auto_layout.is_none();
                let mut group = false;
                let inner = format!("{pad}  ");
                for (i, c) in n.children.iter().enumerate() {
                    if grouped && c.mask.is_some() {
                        if std::mem::take(&mut group) {
                            self.out.push_str(&format!("{inner}</div>\n"));
                        }
                        let shows = n.children.get(i + 1).is_some_and(|k| k.mask.is_none());
                        if shows {
                            self.mask_group(n, c, stack, ctx, &inner);
                            group = true;
                        }
                        continue;
                    }
                    // Out of a flow, a mask leaves nothing to write: it isn't drawn.
                    if c.mask.is_some() && c.layout.position != IrPosition::Flow {
                        continue;
                    }
                    let cctx = Ctx {
                        parent: Some(n),
                        z_index: stack.then_some(if reverse { n.children.len() - i } else { 0 }),
                        first_in_flow: first && c.layout.position == IrPosition::Flow,
                        inline_tag: el.phrasing,
                        component_ref: false,
                        in_control: ctx.in_control || is_control(el.tag),
                        mask: if grouped { None } else { n.mask_for(c) },
                        in_mask_group: group,
                        origin: web::child_origin(n, ctx),
                    };
                    if c.layout.position == IrPosition::Flow {
                        first = false;
                    }
                    self.write(c, cctx, depth + 1 + usize::from(group), stacks);
                }
                if group {
                    self.out.push_str(&format!("{inner}</div>\n"));
                }
                if let Some(s) = stroke {
                    self.stroke_svg(n, &s, &format!("{pad}  "));
                }
                self.out.push_str(&format!("{pad}</{}>\n", el.tag));
            }
        }
    }

    /// Whether the browser would paint the layers of the auto layout `n` (at `ctx`) out of their
    /// order where they overlap: an earlier one raised (see [`raised`]) over a later plain one.
    /// One paint level for all of them keeps the canvas's order.
    fn out_of_order(&self, n: &IrNode, ctx: Ctx, phrasing: bool) -> bool {
        if n.layout.auto_layout.is_none() {
            return false;
        }
        let drawn: Vec<&IrNode> = n.children.iter().filter(|c| c.mask.is_none()).collect();
        if !crate::emit::overlapping(&drawn) {
            return false;
        }
        let raised: Vec<bool> = drawn
            .iter()
            .map(|c| {
                let cctx = Ctx {
                    parent: Some(n),
                    z_index: None,
                    first_in_flow: false,
                    inline_tag: phrasing,
                    component_ref: false,
                    in_control: false,
                    mask: n.mask_for(c),
                    in_mask_group: false,
                    origin: web::child_origin(n, ctx),
                };
                raised(&web::rule(c, cctx, self.flavor, self.opts))
            })
            .collect();
        drawn.iter().enumerate().any(|(i, a)| {
            raised[i]
                && drawn[i + 1..].iter().zip(&raised[i + 1..]).any(|(b, up)| !up && crate::emit::overlapping(&[a, b]))
        })
    }

    /// Open the box that shows the layers above the mask `m` (children of `p`) through it, at
    /// `pad`. `stacked`: `p`'s layers have a paint level.
    fn mask_group(&mut self, p: &IrNode, m: &IrNode, stacked: bool, ctx: Ctx, pad: &str) {
        let mut rule = web::mask_group_rule(p, m, stacked);
        let notes = std::mem::take(&mut rule.comments);
        self.comments(Ctx { parent: Some(p), ..ctx }, pad, notes);
        let mut attrs = Vec::new();
        if let Some(class) = (self.sub_class)(p, "masked", &rule) {
            attrs.push(class);
        }
        let open = if attrs.is_empty() { "<div>".to_string() } else { format!("<div {}>", attrs.join(" ")) };
        self.out.push_str(&format!("{pad}{open}\n"));
    }

    /// An SVG element and what it holds, one per line.
    fn shape(&mut self, pad: &str, s: &SvgShape) {
        let mut a: Vec<String> = s.attrs.iter().map(|(k, v)| self.attr(k, v)).collect();
        if !s.style.is_empty() {
            a.push(match self.dialect {
                Dialect::Html => {
                    let v = s.style.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("; ");
                    format!("style=\"{}\"", html_attr(&v))
                }
                Dialect::Jsx => {
                    let v = s
                        .style
                        .iter()
                        .map(|(k, v)| format!("{}: {}", jsx_attr_name(k), js_string(v)))
                        .collect::<Vec<_>>()
                        .join(", ");
                    format!("style={{{{ {v} }}}}")
                }
            });
        }
        let open = if a.is_empty() { format!("<{}", s.tag) } else { format!("<{} {}", s.tag, a.join(" ")) };
        if s.children.is_empty() {
            let close = if self.dialect == Dialect::Jsx { " />".to_string() } else { format!("></{}>", s.tag) };
            self.out.push_str(&format!("{pad}{open}{close}\n"));
            return;
        }
        self.out.push_str(&format!("{pad}{open}>\n"));
        let inner = format!("{pad}  ");
        for c in &s.children {
            self.shape(&inner, c);
        }
        self.out.push_str(&format!("{pad}</{}>\n", s.tag));
    }

    /// The SVG drawing `n`'s dashed stroke over its content.
    fn stroke_svg(&mut self, n: &IrNode, s: &StrokeSvg, pad: &str) {
        for note in &s.notes {
            let c = self.comment(pad, note);
            self.out.push_str(&c);
        }
        let mut attrs = Vec::new();
        if let Some(class) = (self.sub_class)(n, "stroke", &s.rule) {
            attrs.push(class);
        }
        attrs.push(self.attr("aria-hidden", "true"));
        self.out.push_str(&format!("{pad}<svg {}>\n", attrs.join(" ")));
        let inner = format!("{pad}  ");
        for c in &s.content {
            self.shape(&inner, c);
        }
        self.out.push_str(&format!("{pad}</svg>\n"));
    }

    /// One piece of a text layer's content, on one line.
    fn inline(&mut self, n: &IrNode, i: &Inline) -> String {
        match i {
            Inline::Text(t) => self.text(t),
            Inline::Break => if self.dialect == Dialect::Jsx { "<br />" } else { "<br>" }.to_string(),
            Inline::El(el) => {
                let mut attrs: Vec<String> = Vec::new();
                if let Some(c) = (self.sub_class)(n, el.hint, &el.rule) {
                    attrs.push(c);
                }
                for (k, v) in &el.attrs {
                    attrs.push(self.attr(k, v));
                }
                let kids: String = el.children.iter().map(|c| self.inline(n, c)).collect();
                let open =
                    if attrs.is_empty() { el.tag.to_string() } else { format!("{} {}", el.tag, attrs.join(" ")) };
                format!("<{open}>{kids}</{}>", el.tag)
            }
        }
    }

    fn component(&mut self, n: &IrNode, c: &IrComponent, ctx: Ctx, pad: &str) {
        // A usage passes the props by the names its definition reads them by.
        let (name, spec, path, props) = match (&c.import, c.source.and_then(|s| self.components.defs.get(&s))) {
            (Some(path), _) => {
                let exported = type_name(&c.name, "Component");
                let local = self.components.linked[&(exported.clone(), path.clone())].clone();
                let spec = if local == exported { local.clone() } else { format!("{exported} as {local}") };
                (local, spec, path.clone(), prop_names(c.props.keys().map(String::as_str)))
            }
            (None, Some((name, props))) => (name.clone(), name.clone(), format!("./{name}"), props.clone()),
            (None, None) => unreachable!("referenced components have a code link or a definition"),
        };
        // (A definition referring to itself would be a component cycle, which vanGogh rejects.)
        self.imports.insert((spec, path));
        let mut attrs: Vec<String> = Vec::new();
        let Styling { class, style, comments } = (self.class_attr)(n, Ctx { component_ref: true, ..ctx });
        self.comments(ctx, pad, comments);
        attrs.extend(class);
        attrs.extend(style);
        for (k, v) in &c.props {
            // (A value for a property the definition doesn't have: nothing to pass it to.)
            let Some(key) = props.get(k).map(|p| p.attr.clone()) else { continue };
            attrs.push(match v {
                IrPropValue::Text { value } | IrPropValue::Variant { value } => self.attr(&key, value),
                IrPropValue::Number { value } => format!("{key}={{{}}}", crate::names::num_prec(*value, 6)),
                IrPropValue::Boolean { value: true } => key,
                IrPropValue::Boolean { value: false } => format!("{key}={{false}}"),
            });
        }
        if self.opts.node_ids {
            attrs.push(self.attr("data-node-id", &n.source.to_string()));
        }
        self.out.push_str(&format!("{pad}<{name}{}{} />\n", if attrs.is_empty() { "" } else { " " }, attrs.join(" ")));
    }
}

/// `className={styles.x}` / `className="flex"` → the same classes plus the `className` prop.
fn merge_class(attr: &str) -> String {
    let expr = match attr.strip_prefix("className=") {
        Some(v) if v.starts_with('{') && v.ends_with('}') => v[1..v.len() - 1].to_string(),
        Some(v) => v.to_string(),
        None => return attr.to_string(),
    };
    format!("{CLASS_PROP}={{[{expr}, {CLASS_PROP}].filter(Boolean).join(\" \")}}")
}

/// Attributes React types as numbers (`tabIndex={0}`, not `tabIndex="0"`).
const JSX_NUMBER_ATTRS: &[&str] = &["tabIndex", "aria-level", "aria-valuenow"];

/// JSX attribute name for an HTML/SVG attribute (`class` → `className`, `fill-rule` →
/// `fillRule`); `aria-*` and `data-*` keep their dashes.
pub(crate) fn jsx_attr_name(name: &str) -> String {
    match name {
        "class" => return "className".into(),
        "tabindex" => return "tabIndex".into(),
        _ => {}
    }
    if name.starts_with("aria-") || name.starts_with("data-") || !name.contains('-') {
        return name.to_string();
    }
    let mut out = String::new();
    let mut up = false;
    for c in name.chars() {
        if c == '-' {
            up = true;
        } else if up {
            out.push(c.to_ascii_uppercase());
            up = false;
        } else {
            out.push(c);
        }
    }
    out
}

/// The default context of the root.
pub(crate) fn root_ctx<'a>() -> Ctx<'a> {
    Ctx {
        parent: None,
        z_index: None,
        first_in_flow: true,
        inline_tag: false,
        component_ref: false,
        in_control: false,
        mask: None,
        in_mask_group: false,
        origin: [0.0; 2],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jsx_names() {
        assert_eq!(jsx_attr_name("class"), "className");
        assert_eq!(jsx_attr_name("tabindex"), "tabIndex");
        assert_eq!(jsx_attr_name("fill-rule"), "fillRule");
        assert_eq!(jsx_attr_name("stroke-dasharray"), "strokeDasharray");
        assert_eq!(jsx_attr_name("aria-label"), "aria-label");
        assert_eq!(jsx_attr_name("viewBox"), "viewBox");
    }
}
