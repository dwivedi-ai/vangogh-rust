//! React + Tailwind CSS (v3 class names): the web declarations translated to utilities. Values
//! on Tailwind's default scale use it (`p-4`, `gap-2`, `rounded-lg`); everything else is an
//! arbitrary value (`w-[393px]`); tokens are `var()` references (`bg-[var(--color-primary)]`).

use crate::emit::markup::{Dialect, Imports, Styling, Writer, jsx_attr_name, root_ctx};
use crate::emit::react::{
    FONTS_CSS, JsxComponents, PropNames, component, definition_component, import_lines, uses_ids,
};
use crate::emit::web::{self, Ctx, Decl, Flavor, Rule, tw_arb};
use crate::ir::*;
use crate::names::js_string;
use crate::{GeneratedFile, Options};

/// A node's utilities as a `className` attribute. A component reference's placement utilities
/// are `!important`, so they win over the referenced component's own root utilities.
fn class_attr(n: &IrNode, ctx: Ctx, opts: &Options) -> Styling {
    let rule = web::rule(n, ctx, Flavor::Tailwind, opts);
    let mut classes = rule_classes(&rule);
    if ctx.component_ref {
        classes = classes.into_iter().map(|c| format!("!{c}")).collect();
    }
    // (Template literals: a picture's address is an expression.)
    let style = (!rule.inline.is_empty()).then(|| {
        let decls: Vec<String> =
            rule.inline.iter().map(|d| format!("{}: `{}`", jsx_attr_name(d.prop), d.value)).collect();
        format!("style={{{{ {} }}}}", decls.join(", "))
    });
    Styling { class: class_name(&classes), style, comments: rule.comments }
}

/// A rule's utilities, its `::after` box's with the `after:` variant.
fn rule_classes(rule: &Rule) -> Vec<String> {
    let after = rule.after.iter().flat_map(classes).map(|c| format!("after:{c}"));
    rule.decls.iter().flat_map(classes).chain(after).collect()
}

/// `className="…"`, or `className={"…"}` when the classes hold quotes or backslashes.
fn class_name(classes: &[String]) -> Option<String> {
    if classes.is_empty() {
        return None;
    }
    let v = classes.join(" ");
    Some(if v.contains('"') || v.contains('\\') {
        format!("className={{{}}}", js_string(&v))
    } else {
        format!("className=\"{v}\"")
    })
}

pub(crate) fn emit(ir: &IrDocument, opts: &Options) -> Vec<GeneratedFile> {
    let name = crate::emit::component_name(ir, opts);
    let defs = JsxComponents::new(ir, &name);
    let (jsx, imports, notes) = write(&ir.root, opts, &defs, None);
    let mut tsx = import_lines(&imports);
    let fonts = crate::assets::font_faces_css(opts, 0);
    if !fonts.is_empty() {
        tsx.push_str(&format!("import {};\n", js_string(FONTS_CSS)));
    }
    if !tsx.is_empty() {
        tsx.push('\n');
    }
    tsx.push_str(&component(&name, &jsx, &notes));
    let mut files = vec![GeneratedFile { path: format!("{name}.tsx"), contents: tsx }];
    if !fonts.is_empty() {
        files.push(GeneratedFile { path: FONTS_CSS[2..].into(), contents: fonts });
    }
    for def in &ir.components {
        let (def_name, props) = &defs.defs[&def.source];
        let mut imports = Imports::new();
        let mut bodies = Vec::new();
        for v in &def.variants {
            let (jsx, used, _) = write(&v.root, opts, &defs, Some(props));
            bodies.push(jsx);
            imports.extend(used);
        }
        if uses_ids(&bodies) {
            imports.insert(("useId".into(), "react".into()));
        }
        let mut tsx = import_lines(&imports);
        if !tsx.is_empty() {
            tsx.push('\n');
        }
        tsx.push_str(&definition_component(def, def_name, props, &bodies));
        files.push(GeneratedFile { path: format!("{def_name}.tsx"), contents: tsx });
    }
    files
}

/// The JSX of a tree, its imports and its root's comments.
fn write(
    root: &IrNode,
    opts: &Options,
    defs: &JsxComponents,
    props: Option<&PropNames>,
) -> (String, Imports, Vec<String>) {
    let mut attr = |n: &IrNode, ctx: Ctx| class_attr(n, ctx, opts);
    let mut sub = |_: &IrNode, _: &'static str, rule: &Rule| class_name(&rule_classes(rule));
    let mut w = Writer {
        dialect: Dialect::Jsx,
        flavor: Flavor::Tailwind,
        opts,
        out: String::new(),
        imports: Default::default(),
        class_attr: &mut attr,
        sub_class: &mut sub,
        root_comments: Vec::new(),
        components: defs,
        props,
    };
    w.node(root, root_ctx(), 2);
    (w.out, w.imports, w.root_comments)
}

/// Tailwind's default spacing scale (px → key).
const SPACING: &[(f64, &str)] = &[
    (0.0, "0"),
    (1.0, "px"),
    (2.0, "0.5"),
    (4.0, "1"),
    (6.0, "1.5"),
    (8.0, "2"),
    (10.0, "2.5"),
    (12.0, "3"),
    (14.0, "3.5"),
    (16.0, "4"),
    (20.0, "5"),
    (24.0, "6"),
    (28.0, "7"),
    (32.0, "8"),
    (36.0, "9"),
    (40.0, "10"),
    (44.0, "11"),
    (48.0, "12"),
    (56.0, "14"),
    (64.0, "16"),
    (80.0, "20"),
    (96.0, "24"),
    (112.0, "28"),
    (128.0, "32"),
    (144.0, "36"),
    (160.0, "40"),
    (176.0, "44"),
    (192.0, "48"),
    (208.0, "52"),
    (224.0, "56"),
    (240.0, "60"),
    (256.0, "64"),
    (288.0, "72"),
    (320.0, "80"),
    (384.0, "96"),
];

fn parse_px(v: &str) -> Option<f64> {
    if v == "0" {
        return Some(0.0);
    }
    v.strip_suffix("px")?.parse().ok()
}

/// `prefix-key` on the spacing scale, `-prefix-key` for negative scale values (when allowed),
/// else `prefix-[value]`.
fn spacing(prefix: &str, v: &str, negative_ok: bool) -> String {
    if let Some(p) = parse_px(v)
        && let Some((_, k)) = SPACING.iter().find(|(s, _)| (s - p.abs()).abs() < 1e-9)
    {
        if p >= 0.0 {
            return format!("{prefix}-{k}");
        }
        if negative_ok {
            return format!("-{prefix}-{k}");
        }
    }
    format!("{prefix}-[{}]", tw_arb(v))
}

/// A CSS sides shorthand (`1px`, `1px 2px`, …) as top, right, bottom, left.
fn four(v: &str) -> Option<[&str; 4]> {
    match v.split_whitespace().collect::<Vec<_>>()[..] {
        [a] => Some([a; 4]),
        [a, b] => Some([a, b, a, b]),
        [a, b, c] => Some([a, b, c, b]),
        [a, b, c, d] => Some([a, b, c, d]),
        _ => None,
    }
}

/// One utility when the four sides agree (`all`), else one per side (`sides`, top first).
fn per_side(v: &str, all: &str, sides: [&str; 4], class: impl Fn(&str, &str) -> String) -> Vec<String> {
    match four(v) {
        Some(s) if s.iter().all(|x| *x == s[0]) => vec![class(all, s[0])],
        Some(s) => sides.iter().zip(s).map(|(p, x)| class(p, x)).collect(),
        None => vec![format!("[{all}:{}]", tw_arb(v))],
    }
}

/// `border-t` (1px), `border-t-0|2|4|8`, else `border-t-[3px]`.
fn border_width(prefix: &str, v: &str) -> String {
    match parse_px(v) {
        Some(1.0) => prefix.to_string(),
        Some(p) if [0.0, 2.0, 4.0, 8.0].contains(&p) => format!("{prefix}-{p}"),
        _ => format!("{prefix}-[{}]", tw_arb(v)),
    }
}

fn radius(v: &str) -> String {
    const NAMED: &[(f64, &str)] = &[
        (0.0, "rounded-none"),
        (2.0, "rounded-sm"),
        (4.0, "rounded"),
        (6.0, "rounded-md"),
        (8.0, "rounded-lg"),
        (12.0, "rounded-xl"),
        (16.0, "rounded-2xl"),
        (24.0, "rounded-3xl"),
    ];
    let named = parse_px(v).and_then(|p| NAMED.iter().find(|(s, _)| *s == p).map(|(_, n)| *n));
    named.map(String::from).unwrap_or_else(|| format!("rounded-[{}]", tw_arb(v)))
}

fn weight(v: &str) -> String {
    match v {
        "100" => "font-thin".into(),
        "200" => "font-extralight".into(),
        "300" => "font-light".into(),
        "400" => "font-normal".into(),
        "500" => "font-medium".into(),
        "600" => "font-semibold".into(),
        "700" => "font-bold".into(),
        "800" => "font-extrabold".into(),
        "900" => "font-black".into(),
        _ => format!("font-[{v}]"),
    }
}

fn opacity(v: &str) -> String {
    match v.parse::<f64>() {
        Ok(o) if ((o * 100.0).round() - o * 100.0).abs() < 1e-9 && (o * 100.0).round() as i64 % 5 == 0 => {
            format!("opacity-{}", (o * 100.0).round() as i64)
        }
        _ => format!("opacity-[{}]", tw_arb(v)),
    }
}

fn align_class(prefix: &str, v: &str) -> String {
    let k = match v {
        "flex-start" | "start" => "start",
        "flex-end" | "end" => "end",
        "center" => "center",
        "baseline" => "baseline",
        "stretch" => "stretch",
        "space-between" => "between",
        other => other,
    };
    format!("{prefix}-{k}")
}

/// Tailwind classes for one declaration.
pub(crate) fn classes(d: &Decl) -> Vec<String> {
    raw_classes(d).into_iter().map(named_colors).collect()
}

/// `bg-[#FFFFFF]` → `bg-white` (and black), for background, text, border and outline colors.
fn named_colors(c: String) -> String {
    for p in ["bg-", "text-", "border-", "outline-", "text-[color:", "border-[color:", "outline-[color:"] {
        let Some(rest) = c.strip_prefix(p) else { continue };
        let prefix = p.trim_end_matches("[color:");
        let prefix = if prefix.ends_with('-') { prefix.to_string() } else { format!("{prefix}-") };
        match rest.trim_start_matches('[').trim_end_matches(']') {
            "#FFFFFF" => return format!("{prefix}white"),
            "#000000" => return format!("{prefix}black"),
            _ => {}
        }
    }
    c
}

fn raw_classes(d: &Decl) -> Vec<String> {
    if let Some(t) = &d.tw {
        return t.clone();
    }
    let v = d.value.as_str();
    let one = |s: String| vec![s];
    match d.prop {
        "position" => one(v.to_string()),
        "display" => one(match v {
            "none" => "hidden".into(),
            other => other.to_string(),
        }),
        "left" | "right" | "top" | "bottom" => one(spacing(d.prop, v, true)),
        "inset" => per_side(v, "inset", ["top", "right", "bottom", "left"], |p, x| spacing(p, x, true)),
        "border-width" => per_side(v, "border", ["border-t", "border-r", "border-b", "border-l"], border_width),
        "border-style" => one(format!("border-{v}")),
        "border-color" if v == "transparent" => one("border-transparent".into()),
        "border-color" => one(format!("border-[color:{}]", tw_arb(v))),
        "content" if v == "\"\"" => one("content-['']".into()),
        "box-sizing" => one(if v == "border-box" { "box-border".into() } else { "box-content".into() }),
        "z-index" => one(format!("z-[{v}]")),
        "width" | "height" => {
            let p = if d.prop == "width" { "w" } else { "h" };
            one(match v {
                "max-content" => format!("{p}-max"),
                _ => spacing(p, v, false),
            })
        }
        "min-width" => one(format!("min-w-[{}]", tw_arb(v))),
        "max-width" => one(format!("max-w-[{}]", tw_arb(v))),
        "min-height" => one(format!("min-h-[{}]", tw_arb(v))),
        "max-height" => one(format!("max-h-[{}]", tw_arb(v))),
        "flex-direction" => one("flex-col".into()),
        "flex-wrap" => one("flex-wrap".into()),
        "flex-shrink" => one("shrink-0".into()),
        "gap" => {
            let parts: Vec<&str> = v.split_whitespace().collect();
            match parts.as_slice() {
                [a, b] => vec![spacing("gap-y", a, false), spacing("gap-x", b, false)],
                _ => one(spacing("gap", v, false)),
            }
        }
        "row-gap" => one(spacing("gap-y", v, false)),
        "column-gap" => one(spacing("gap-x", v, false)),
        "justify-content" => one(align_class("justify", v)),
        "align-items" => one(align_class("items", v)),
        "align-content" => one(align_class("content", v)),
        "align-self" => one(align_class("self", v)),
        "justify-self" => one(align_class("justify-self", v)),
        "justify-items" => one(align_class("justify-items", v)),
        "padding" => {
            let p: Vec<&str> = v.split_whitespace().collect();
            match p.as_slice() {
                [a] => vec![spacing("p", a, false)],
                [a, b] => vec![spacing("py", a, false), spacing("px", b, false)],
                [a, b, c] => vec![spacing("pt", a, false), spacing("px", b, false), spacing("pb", c, false)],
                [a, b, c, e] => vec![
                    spacing("pt", a, false),
                    spacing("pr", b, false),
                    spacing("pb", c, false),
                    spacing("pl", e, false),
                ],
                _ => one(format!("[padding:{}]", tw_arb(v))),
            }
        }
        "margin" => one(spacing("m", v, true)),
        "margin-left" => one(spacing("ml", v, true)),
        "margin-top" => one(spacing("mt", v, true)),
        "margin-right" => one(spacing("mr", v, true)),
        "margin-bottom" => one(spacing("mb", v, true)),
        "padding-left" => one(spacing("pl", v, false)),
        "text-indent" => one(format!("indent-[{}]", tw_arb(v))),
        "font-style" => one(if v == "italic" { "italic".into() } else { "not-italic".into() }),
        "text-decoration-line" => one(match v {
            "underline" => "underline".into(),
            "line-through" => "line-through".into(),
            _ => "no-underline".into(),
        }),
        "text-decoration-style" => one(format!("decoration-{v}")),
        "text-underline-offset" => one(format!("underline-offset-[{}]", tw_arb(v))),
        "text-decoration-thickness" if v == "from-font" => one("decoration-from-font".into()),
        "text-decoration-thickness" => one(format!("decoration-[length:{}]", tw_arb(v))),
        "text-transform" => one(match v {
            "none" => "normal-case".into(),
            other => other.to_string(),
        }),
        "font-variant-caps" => one(format!("[font-variant-caps:{v}]")),
        "user-select" => one(format!("select-{v}")),
        "pointer-events" => one(format!("pointer-events-{v}")),
        "border-radius" => one(radius(v)),
        "opacity" => one(opacity(v)),
        "mix-blend-mode" => one(format!("mix-blend-{v}")),
        "overflow" => one(format!("overflow-{v}")),
        "font-weight" => one(weight(v)),
        "line-height" => one(format!("leading-[{}]", tw_arb(v))),
        "letter-spacing" => one(format!("tracking-[{}]", tw_arb(v))),
        "text-align" => one(format!("text-{v}")),
        "white-space" => one(format!("whitespace-{v}")),
        "background-clip" => one("bg-clip-text".into()),
        "color" if v == "transparent" => one("text-transparent".into()),
        "color" => one(format!("text-[color:{}]", tw_arb(v))),
        "object-fit" => one(format!("object-{v}")),
        "transform-origin" => one("origin-top-left".into()),
        "grid-auto-rows" => one("auto-rows-max".into()),
        "grid-auto-columns" => one("auto-cols-max".into()),
        prop => one(format!("[{prop}:{}]", tw_arb(v))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(prop: &'static str, value: &str) -> Vec<String> {
        classes(&Decl { prop, value: value.into(), tw: None })
    }

    #[test]
    fn scale_or_arbitrary() {
        assert_eq!(d("width", "393px"), ["w-[393px]"]);
        assert_eq!(d("width", "16px"), ["w-4"]);
        assert_eq!(d("width", "max-content"), ["w-max"]);
        assert_eq!(d("left", "-24px"), ["-left-6"]);
        assert_eq!(d("left", "-23px"), ["left-[-23px]"]);
        assert_eq!(d("left", "calc(50% + 12px)"), ["left-[calc(50%_+_12px)]"]);
        assert_eq!(d("padding", "12px 24px"), ["py-3", "px-6"]);
        assert_eq!(d("gap", "8px 13px"), ["gap-y-2", "gap-x-[13px]"]);
        assert_eq!(d("border-radius", "8px"), ["rounded-lg"]);
        assert_eq!(d("border-radius", "10px"), ["rounded-[10px]"]);
        assert_eq!(d("opacity", "0.5"), ["opacity-50"]);
        assert_eq!(d("opacity", "0.33"), ["opacity-[0.33]"]);
        assert_eq!(d("font-weight", "600"), ["font-semibold"]);
        assert_eq!(d("font-weight", "450"), ["font-[450]"]);
        assert_eq!(d("justify-content", "space-between"), ["justify-between"]);
        assert_eq!(d("color", "var(--text)"), ["text-[color:var(--text)]"]);
        assert_eq!(d("mix-blend-mode", "color-burn"), ["mix-blend-color-burn"]);
        assert_eq!(d("cursor", "pointer"), ["[cursor:pointer]"]);
        assert_eq!(d("color", "#FFFFFF"), ["text-white"]);
        assert_eq!(named_colors("bg-[#000000]".into()), "bg-black");
        assert_eq!(named_colors("outline-[color:#FFFFFF]".into()), "outline-white");
        assert_eq!(named_colors("bg-[#000001]".into()), "bg-[#000001]");
    }
}
