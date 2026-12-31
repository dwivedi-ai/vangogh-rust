//! HTML + CSS: one standalone page, one class per node, the docs/07 CSS mapping.

use std::cell::RefCell;
use std::collections::HashMap;

use vangogh_schema::NodeId;

use crate::emit::markup::{Dialect, Styling, Writer, root_ctx};
use crate::emit::web::{self, Ctx, Flavor, Rule};
use crate::ir::*;
use crate::names::{Unique, html_text, kebab};
use crate::{GeneratedFile, Options};

/// The rules a page collects: one class per styled element, inner elements of a text layer named
/// after it (`price-span`) and shared when they style alike.
#[derive(Default)]
pub(crate) struct Classes {
    /// (class, rule), in document order.
    pub rules: Vec<(String, Rule)>,
    names: Option<Unique>,
    /// Each layer's class, so the elements inside its text are named after it.
    of: HashMap<NodeId, String>,
    /// Inner elements by (layer, what, declarations): one class for elements that style alike.
    inner: HashMap<(NodeId, &'static str, String), String>,
}

impl Classes {
    pub(crate) fn new(sep: &'static str) -> Self {
        Classes { names: Some(Unique::new(sep)), ..Default::default() }
    }

    fn names(&mut self) -> &mut Unique {
        self.names.as_mut().expect("made with Classes::new")
    }

    /// The class of a layer's rule, from its name (`case` turns words into a class name).
    pub(crate) fn layer(&mut self, n: &IrNode, rule: Rule, case: fn(&str) -> String, sep: &str) -> String {
        let k = case(&n.name);
        let base = if k.is_empty() {
            kind_word(n.kind).to_string()
        } else if k.starts_with(|c: char| c.is_ascii_digit()) {
            format!("{}{sep}{k}", kind_word(n.kind))
        } else {
            k
        };
        let class = self.names().get(&base);
        self.of.insert(n.source, class.clone());
        self.rules.push((class.clone(), rule));
        class
    }

    /// The class a layer got.
    pub(crate) fn of(&self, source: NodeId) -> Option<&String> {
        self.of.get(&source)
    }

    /// The class of an element inside `n`'s text.
    pub(crate) fn inner(
        &mut self,
        n: &IrNode,
        hint: &'static str,
        rule: &Rule,
        case: fn(&str) -> String,
    ) -> Option<String> {
        if rule.is_empty() {
            return None;
        }
        let key = (n.source, hint, web::rule_body(rule, 0) + &web::after_body(rule, 0));
        if let Some(c) = self.inner.get(&key) {
            return Some(c.clone());
        }
        let owner = self.of.get(&n.source).cloned().unwrap_or_else(|| kind_word(n.kind).to_string());
        let class = self.names().get(&case(&format!("{owner} {hint}")));
        self.inner.insert(key, class.clone());
        self.rules.push((class.clone(), rule.clone()));
        Some(class)
    }
}

/// A class-name stem for nodes whose name has no usable characters.
pub(crate) fn kind_word(k: IrKind) -> &'static str {
    match k {
        IrKind::Stack => "stack",
        IrKind::Grid => "grid",
        IrKind::Box => "box",
        IrKind::Text => "text",
        IrKind::Image => "image",
        IrKind::Vector => "vector",
        IrKind::ComponentRef => "component",
    }
}

pub(crate) fn emit(ir: &IrDocument, opts: &Options) -> Vec<GeneratedFile> {
    let classes = RefCell::new(Classes::new("-"));
    let mut class_attr = |n: &IrNode, ctx: Ctx| {
        let rule = web::rule(n, ctx, Flavor::Css, opts);
        if rule.is_empty() {
            return Styling::default();
        }
        let class = classes.borrow_mut().layer(n, rule, kebab, "-");
        Styling { class: Some(format!("class=\"{class}\"")), ..Styling::default() }
    };
    let mut sub_class = |n: &IrNode, hint: &'static str, rule: &Rule| {
        classes.borrow_mut().inner(n, hint, rule, kebab).map(|c| format!("class=\"{c}\""))
    };
    let mut w = Writer {
        dialect: Dialect::Html,
        flavor: Flavor::Css,
        opts,
        out: String::new(),
        imports: Default::default(),
        class_attr: &mut class_attr,
        sub_class: &mut sub_class,
        root_comments: Vec::new(),
        components: &Default::default(),
        props: None,
    };
    w.node(&ir.root, root_ctx(), 2);
    let body = w.out;
    let rules = classes.into_inner().rules;

    let mut css = crate::assets::font_faces_css(opts, 6);
    if !css.is_empty() {
        css.push('\n');
    }
    css.push_str(
        "      *,\n      *::before,\n      *::after {\n        box-sizing: border-box;\n        margin: 0;\n      }\n",
    );
    let uses = |tag: &str| body.contains(&format!("<{tag} ")) || body.contains(&format!("<{tag}>"));
    if ["h1", "h2", "h3", "h4", "h5", "h6"].iter().any(|t| uses(t)) {
        css.push_str("\n      h1,\n      h2,\n      h3,\n      h4,\n      h5,\n      h6 {\n        font-size: inherit;\n        font-weight: inherit;\n      }\n");
    }
    if uses("button") {
        css.push_str(
            "\n      button {\n        appearance: none;\n        background: none;\n        border: 0;\n        padding: 0;\n        font: inherit;\n        color: inherit;\n        text-align: inherit;\n        cursor: pointer;\n      }\n",
        );
    }
    if uses("a") {
        css.push_str("\n      a {\n        color: inherit;\n        text-decoration: none;\n      }\n");
    }
    if uses("img") || uses("svg") {
        css.push_str("\n      img,\n      svg {\n        display: block;\n      }\n");
    }
    for (class, rule) in &rules {
        css.push_str(&format!("\n      .{class} {{\n{}      }}\n", web::rule_body(rule, 8)));
        if !rule.after.is_empty() {
            css.push_str(&format!("\n      .{class}::after {{\n{}      }}\n", web::after_body(rule, 8)));
        }
    }

    let title = html_text(&ir.root.name);
    let contents = format!(
        "<!doctype html>\n<html lang=\"en\">\n  <head>\n    <meta charset=\"utf-8\" />\n    <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n    <title>{title}</title>\n    <style>\n{css}    </style>\n  </head>\n  <body>\n{body}  </body>\n</html>\n"
    );
    let stem = kebab(&ir.root.name);
    let stem = if stem.is_empty() { "design".to_string() } else { stem };
    vec![GeneratedFile { path: format!("{stem}.html"), contents }]
}
