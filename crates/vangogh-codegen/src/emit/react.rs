//! React: a function component (TSX) + a CSS module with one class per node, and one such pair
//! per component the design's instances show (generated from its main: props from its component
//! properties, a branch per variant).

use std::cell::RefCell;
use std::collections::BTreeMap;

use vangogh_schema::NodeId;

use crate::emit::html::Classes;
use crate::emit::markup::{CLASS_PROP, Dialect, Imports, Styling, USE_ID, Writer, root_ctx};
use crate::emit::web::{self, Ctx, Flavor, Rule};
use crate::ir::*;
use crate::names::{Unique, block_comment, camel, js_reserved, js_string, jsx_prop, type_name};
use crate::{GeneratedFile, Options};

/// The component's import lines (code-linked and generated components), sorted.
/// The stylesheet holding the fonts' `@font-face` rules (React and Tailwind), as the root
/// component imports it.
pub(crate) const FONTS_CSS: &str = "./fonts.css";

pub(crate) fn import_lines(imports: &Imports) -> String {
    let mut out = String::new();
    for (spec, path) in imports {
        out.push_str(&format!("import {{ {spec} }} from {};\n", js_string(path)));
    }
    out
}

/// Wrap the JSX body of `name` in a function component.
pub(crate) fn component(name: &str, jsx: &str, notes: &[String]) -> String {
    let notes: String = notes.iter().map(|n| format!("  // {}\n", crate::names::line_comment(n))).collect();
    format!("export default function {name}() {{\n{notes}  return (\n{jsx}  );\n}}\n")
}

/// JS globals a generated component must not shadow.
const JS_RESERVED: &[&str] = &[
    "NaN", "Infinity", "Object", "Array", "String", "Number", "Boolean", "Symbol", "Map", "Set", "Promise", "Error",
    "Date", "Math", "JSON", "Function", "React",
];

/// A component property's names in code: the attribute a usage passes (`switch`), and the local
/// a definition binds it to (`switch_`: reserved words can be attributes, not bindings).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PropName {
    pub attr: String,
    pub local: String,
}

/// Props by design name.
pub(crate) type PropNames = BTreeMap<String, PropName>;

/// Locals a definition must not bind besides reserved words: its CSS module.
const TAKEN_LOCALS: &[&str] = &["styles"];

/// Props' code names, by design name: attributes unique and never `className`, locals bindable.
/// A definition and every usage of it share these, so a usage sets what the definition reads.
pub(crate) fn prop_names<'a>(design_names: impl IntoIterator<Item = &'a str>) -> PropNames {
    let mut attrs = Unique::new("");
    attrs.reserve(CLASS_PROP);
    design_names
        .into_iter()
        .map(|d| {
            let attr = attrs.get(&jsx_prop(d));
            // Attributes are camelCase (no `_`), so `attr_` is never another prop's local.
            let local = if js_reserved(&attr) || TAKEN_LOCALS.contains(&attr.as_str()) {
                format!("{attr}_")
            } else {
                attr.clone()
            };
            (d.to_string(), PropName { attr, local })
        })
        .collect()
}

/// The components a JSX file set references, named once for every file of the set.
#[derive(Debug, Default)]
pub(crate) struct JsxComponents {
    /// Generated definitions: source → code name and props.
    pub defs: BTreeMap<NodeId, (String, PropNames)>,
    /// Code-linked components: (exported name, import path) → the name it is imported as.
    pub linked: BTreeMap<(String, String), String>,
}

impl JsxComponents {
    /// Name what `ir` references: code-linked components first (their exported names, aliased
    /// `LinkedX` where one is taken), then the definitions (PascalCase, unique). Never the root
    /// component's name or a JS global.
    pub(crate) fn new(ir: &IrDocument, root: &str) -> JsxComponents {
        let mut names = Unique::new("");
        names.reserve(root);
        JS_RESERVED.iter().for_each(|r| names.reserve(r));
        let mut linked = BTreeMap::new();
        let mut stack: Vec<&IrNode> = std::iter::once(&ir.root)
            .chain(ir.components.iter().flat_map(|d| d.variants.iter().map(|v| &v.root)))
            .collect();
        stack.reverse();
        while let Some(n) = stack.pop() {
            if let Some(c) = &n.component
                && let Some(path) = &c.import
            {
                let exported = type_name(&c.name, "Component");
                linked.entry((exported.clone(), path.clone())).or_insert_with(|| {
                    if names.contains(&exported) {
                        names.get(&format!("Linked{exported}"))
                    } else {
                        names.get(&exported)
                    }
                });
            }
            stack.extend(n.children.iter().rev());
        }
        let defs = ir
            .components
            .iter()
            .map(|d| {
                let props = prop_names(d.props.iter().map(|p| p.name.as_str()));
                (d.source, (names.get(&type_name(&d.name, "Component")), props))
            })
            .collect();
        JsxComponents { defs, linked }
    }
}

/// A definition as a function component: its props type (with defaults), one branch per
/// non-default variant, the default variant last. `bodies` are the variants' JSX, in order.
pub(crate) fn definition_component(def: &IrComponentDef, name: &str, props: &PropNames, bodies: &[String]) -> String {
    let mut out = String::new();
    if !def.description.trim().is_empty() {
        out.push_str(&format!("/** {} */\n", block_comment(def.description.trim())));
    }
    out.push_str(&format!("export type {name}Props = {{\n"));
    for p in &def.props {
        let ty = match p.kind {
            IrPropKind::Text => "string".to_string(),
            IrPropKind::Boolean => "boolean".to_string(),
            IrPropKind::Variant if p.options.is_empty() => "string".to_string(),
            IrPropKind::Variant => p.options.iter().map(|o| js_string(o)).collect::<Vec<_>>().join(" | "),
        };
        out.push_str(&format!("  {}?: {ty};\n", props[&p.name].attr));
    }
    out.push_str(&format!("  {CLASS_PROP}?: string;\n}};\n\n"));
    let params: Vec<String> = def
        .props
        .iter()
        .map(|p| {
            let PropName { attr, local } = &props[&p.name];
            let bind = if attr == local { attr.clone() } else { format!("{attr}: {local}") };
            format!("{bind} = {}", prop_literal(&p.default))
        })
        .chain([CLASS_PROP.to_string()])
        .collect();
    out.push_str(&format!("export function {name}({{ {} }}: {name}Props) {{\n", params.join(", ")));
    if uses_ids(bodies) {
        out.push_str(&format!("  const {USE_ID} = useId();\n"));
    }
    for (v, body) in def.variants.iter().zip(bodies).skip(1) {
        let test: Vec<String> = v
            .values
            .iter()
            .filter_map(|(k, val)| Some(format!("{} === {}", props.get(k)?.local, js_string(val))))
            .collect();
        if test.is_empty() {
            continue;
        }
        out.push_str(&format!("  if ({}) {{\n    return (\n{}    );\n  }}\n", test.join(" && "), indent(body, 1)));
    }
    if let Some(body) = bodies.first() {
        out.push_str(&format!("  return (\n{body}  );\n"));
    }
    out.push_str("}\n");
    out
}

/// Whether a definition's bodies prefix their SVG ids with each use's own ([`USE_ID`]): its file
/// then imports `useId`.
pub(crate) fn uses_ids(bodies: &[String]) -> bool {
    let at = format!("${{{USE_ID}}}");
    bodies.iter().any(|b| b.contains(&at))
}

/// A prop value as a TS literal.
fn prop_literal(v: &IrPropValue) -> String {
    match v {
        IrPropValue::Text { value } | IrPropValue::Variant { value } => js_string(value),
        IrPropValue::Number { value } => crate::names::num_prec(*value, 6),
        IrPropValue::Boolean { value } => value.to_string(),
    }
}

/// Indent every non-empty line by `levels` × 2 spaces.
fn indent(s: &str, levels: usize) -> String {
    let pad = "  ".repeat(levels);
    s.lines().map(|l| if l.is_empty() { "\n".to_string() } else { format!("{pad}{l}\n") }).collect()
}

/// The CSS-module flavor: a class per node, the rules collected for the module.
struct Module<'o> {
    opts: &'o Options,
    classes: RefCell<Classes>,
}

impl<'o> Module<'o> {
    fn new(opts: &'o Options) -> Self {
        Module { opts, classes: RefCell::new(Classes::new("")) }
    }

    fn class(&self, n: &IrNode, ctx: Ctx) -> Styling {
        let rule = web::rule(n, ctx, Flavor::Css, self.opts);
        if rule.is_empty() {
            return Styling::default();
        }
        let class = self.classes.borrow_mut().layer(n, rule, camel, "");
        Styling { class: Some(format!("className={{styles.{class}}}")), ..Styling::default() }
    }

    fn inner(&self, n: &IrNode, hint: &'static str, rule: &Rule) -> Option<String> {
        self.classes.borrow_mut().inner(n, hint, rule, camel).map(|c| format!("className={{styles.{c}}}"))
    }

    /// The class a layer got.
    fn of(&self, source: NodeId) -> Option<String> {
        self.classes.borrow().of(source).cloned()
    }

    /// The module: a reset under each root class, then every rule. A definition's roots are
    /// `:where()`-wrapped (no specificity), so the placement a reference passes wins.
    fn css(&self, roots: &[String], weak_roots: bool) -> String {
        let mut css = roots.iter().map(|r| reset(r)).collect::<Vec<_>>().join("\n");
        for (class, rule) in &self.classes.borrow().rules {
            let selector =
                if weak_roots && roots.contains(class) { format!(":where(.{class})") } else { format!(".{class}") };
            css.push_str(&format!("\n{selector} {{\n{}}}\n", web::rule_body(rule, 2)));
            if !rule.after.is_empty() {
                css.push_str(&format!("\n.{class}::after {{\n{}}}\n", web::after_body(rule, 2)));
            }
        }
        css
    }
}

fn reset(root: &str) -> String {
    format!(
        ":where(.{root}, .{root} *) {{\n  box-sizing: border-box;\n  margin: 0;\n}}\n\n:where(.{root}) :where(h1, h2, h3, h4, h5, h6) {{\n  font-size: inherit;\n  font-weight: inherit;\n}}\n\n:where(.{root}) :where(button) {{\n  appearance: none;\n  background: none;\n  border: 0;\n  padding: 0;\n  font: inherit;\n  color: inherit;\n  text-align: inherit;\n  cursor: pointer;\n}}\n\n:where(.{root}) :where(a) {{\n  color: inherit;\n  text-decoration: none;\n}}\n\n:where(.{root}) :where(img, svg) {{\n  display: block;\n}}\n"
    )
}

pub(crate) fn emit(ir: &IrDocument, opts: &Options) -> Vec<GeneratedFile> {
    let name = crate::emit::component_name(ir, opts);
    let defs = JsxComponents::new(ir, &name);

    let module = Module::new(opts);
    let (jsx, imports) = {
        let mut class_attr = |n: &IrNode, ctx: Ctx| module.class(n, ctx);
        let mut sub_class = |n: &IrNode, hint: &'static str, rule: &Rule| module.inner(n, hint, rule);
        let mut w = Writer {
            dialect: Dialect::Jsx,
            flavor: Flavor::Css,
            opts,
            out: String::new(),
            imports: Default::default(),
            class_attr: &mut class_attr,
            sub_class: &mut sub_class,
            root_comments: Vec::new(),
            components: &defs,
            props: None,
        };
        w.node(&ir.root, root_ctx(), 2);
        (w.out, w.imports)
    };
    let root_class = module.of(ir.root.source).unwrap_or_else(|| "root".into());
    let css = module.css(&[root_class], false);
    let mut tsx = import_lines(&imports);
    let fonts = crate::assets::font_faces_css(opts, 0);
    if !fonts.is_empty() {
        tsx.push_str(&format!("import {};\n", js_string(FONTS_CSS)));
    }
    tsx.push_str(&format!("import styles from {};\n\n", js_string(&format!("./{name}.module.css"))));
    tsx.push_str(&component(&name, &jsx, &[]));
    let mut files = vec![
        GeneratedFile { path: format!("{name}.tsx"), contents: tsx },
        GeneratedFile { path: format!("{name}.module.css"), contents: css },
    ];
    if !fonts.is_empty() {
        files.push(GeneratedFile { path: FONTS_CSS[2..].into(), contents: fonts });
    }
    for def in &ir.components {
        files.extend(emit_definition(def, &defs, opts));
    }
    files
}

/// A definition's `Name.tsx` + `Name.module.css`.
fn emit_definition(def: &IrComponentDef, defs: &JsxComponents, opts: &Options) -> Vec<GeneratedFile> {
    let (name, props) = &defs.defs[&def.source];
    let module = Module::new(opts);
    let mut imports = Imports::new();
    let mut bodies = Vec::new();
    let mut roots = Vec::new();
    for v in &def.variants {
        let (out, used) = {
            let mut class_attr = |n: &IrNode, ctx: Ctx| module.class(n, ctx);
            let mut sub_class = |n: &IrNode, hint: &'static str, rule: &Rule| module.inner(n, hint, rule);
            let mut w = Writer {
                dialect: Dialect::Jsx,
                flavor: Flavor::Css,
                opts,
                out: String::new(),
                imports: Default::default(),
                class_attr: &mut class_attr,
                sub_class: &mut sub_class,
                root_comments: Vec::new(),
                components: defs,
                props: Some(props),
            };
            w.node(&v.root, root_ctx(), 2);
            (w.out, w.imports)
        };
        bodies.push(out);
        imports.extend(used);
        if let Some(root) = module.of(v.root.source) {
            roots.push(root);
        }
    }
    if uses_ids(&bodies) {
        imports.insert(("useId".into(), "react".into()));
    }
    let mut tsx = import_lines(&imports);
    tsx.push_str(&format!("import styles from {};\n\n", js_string(&format!("./{name}.module.css"))));
    tsx.push_str(&definition_component(def, name, props, &bodies));
    vec![
        GeneratedFile { path: format!("{name}.tsx"), contents: tsx },
        GeneratedFile { path: format!("{name}.module.css"), contents: module.css(&roots, true) },
    ]
}
