//! Emitters: pure functions from IR to source files. Deterministic (same IR → same bytes),
//! formatted like hand-written code, and token-aware.

mod compose;
pub(crate) mod html;
pub(crate) mod markup;
mod native;
mod react;
mod swiftui;
mod tailwind;
pub(crate) mod web;

use crate::ir::IrDocument;
use crate::names::type_name;
use crate::{GeneratedFile, Options, Target};

/// Native theme exports expose colors. For lengths the emitters use the
/// resolved mode, retaining the token name beside the value in source.
fn native_notes(n: &crate::ir::IrNode, linked: bool) -> Vec<String> {
    use crate::ir::IrSizing;
    let mut notes: Vec<_> = if linked { Vec::new() } else { n.notes.iter().map(|x| x.message.clone()).collect() };
    let layout = &n.layout;
    let fixed_token = |sizing, value: &Option<crate::ir::StyleValue<f64>>| {
        sizing == IrSizing::Fixed && value.as_ref().is_some_and(|v| v.token().is_some())
    };
    if fixed_token(layout.sizing.x, &layout.width) || fixed_token(layout.sizing.y, &layout.height) {
        notes.push(
            "Size tokens use the current mode's values. Bind them to your native theme for live switching.".into(),
        );
    }
    notes
}

/// Whether any two of `layers` (siblings) paint over each other: their boxes, turned, with what
/// they draw past them (strokes, shadows, blur, overflowing children).
pub(crate) fn overlapping(layers: &[&crate::ir::IrNode]) -> bool {
    let area = |k: &crate::ir::IrNode| {
        let b = k.layout.bounds;
        let [l, t, r, bottom] = k.layout.turned_box(b.width, b.height);
        let out = native::reach(k);
        [b.x + l - out, b.y + t - out, b.x + r + out, b.y + bottom + out]
    };
    layers.iter().enumerate().any(|(i, a)| {
        let a = area(a);
        layers[i + 1..].iter().map(|k| area(k)).any(|b| a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3])
    })
}

/// Said on `n`, the first layer shown through the mask `m` in the auto layout `p`, when masking
/// each of them on its own (a box holding them would break the auto layout) draws them apart from
/// the canvas, which masks them as one picture: where they overlap and the mask is faint, a lower
/// one shows through an upper one; a blend mode mixes with what is below them too.
pub(crate) fn masked_apart(p: &crate::ir::IrNode, m: &crate::ir::IrNode, n: &crate::ir::IrNode) -> Option<String> {
    use crate::ir::{IrKind, IrMaskKind, IrNode, IrPaint};
    let shown: Vec<&IrNode> = p.children.iter().filter(|k| p.mask_for(k).is_some_and(|x| std::ptr::eq(x, m))).collect();
    if !shown.first().is_some_and(|f| std::ptr::eq(*f, n)) {
        return None;
    }
    // A mask that shows all or nothing (an outline, or one opaque paint) masks them alike.
    let hard = m.mask == Some(IrMaskKind::Vector)
        || (m.style.opacity.is_none()
            && m.style.effects.is_empty()
            && m.style.stroke.is_none()
            && m.children.is_empty()
            && m.kind != IrKind::Image
            && matches!(m.style.fills.as_slice(), [IrPaint::Solid { color }] if {
                let c = color.value();
                c.a >= 1.0 && (m.mask != Some(IrMaskKind::Luminance) || c.r.min(c.g).min(c.b) >= 1.0)
            }));
    let overlap = overlapping(&shown);
    let blends = shown.iter().any(|k| k.style.blend_mode.is_some());
    let apart = match (!hard && overlap, blends) {
        (false, false) => return None,
        (true, false) => "where they overlap, a lower one shows through an upper one where the mask is faint",
        (false, true) => "their blend modes also mix them with what is below them",
        (true, true) => {
            "where they overlap, a lower one shows through an upper one where the mask is faint, and their \
             blend modes also mix them with what is below them"
        }
    };
    Some(format!(
        "Each layer shown through the mask is masked on its own (a box holding them would break the auto \
         layout): {apart}."
    ))
}

/// The component / view / function name for the root: [`Options::component_name`] or the root
/// layer's name in PascalCase.
pub(crate) fn component_name(ir: &IrDocument, opts: &Options) -> String {
    let src = opts.component_name.as_deref().unwrap_or(&ir.root.name);
    let name = type_name(src, "Screen");
    // Never shadow a JS global or a primitive the generated code itself calls.
    if RESERVED.contains(&name.as_str()) { format!("{name}Screen") } else { name }
}

/// Names a generated component must not take: JS globals, React, and the SwiftUI / Compose
/// primitives emitters call (a composable named `Text` would call itself).
const RESERVED: &[&str] = &[
    "NaN",
    "Infinity",
    "Object",
    "Array",
    "String",
    "Number",
    "Boolean",
    "Symbol",
    "Map",
    "Set",
    "Promise",
    "Error",
    "Date",
    "Math",
    "JSON",
    "Function",
    "React",
    "Text",
    "Image",
    "Box",
    "Row",
    "Column",
    "Canvas",
    "Spacer",
    "FlowRow",
    "FlowColumn",
    "Color",
    "View",
    "Button",
    "Grid",
    "GridRow",
    "Path",
    "Shape",
    "Rectangle",
    "Ellipse",
    "Modifier",
    "Preview",
];

/// Emit every file of `target`.
pub fn emit_files(ir: &IrDocument, target: Target, opts: &Options) -> Vec<GeneratedFile> {
    let opts = &*crate::assets::for_target(target, opts);
    match target {
        Target::Html => html::emit(ir, opts),
        Target::Tailwind => tailwind::emit(ir, opts),
        Target::React => react::emit(ir, opts),
        Target::SwiftUi => swiftui::emit(ir, opts),
        Target::Compose => compose::emit(ir, opts),
        Target::Ir => {
            let mut contents = serde_json::to_string_pretty(ir).expect("the IR serializes");
            contents.push('\n');
            let stem = crate::names::kebab(&ir.root.name);
            let stem = if stem.is_empty() { "design".to_string() } else { stem };
            vec![GeneratedFile { path: format!("{stem}.ir.json"), contents }]
        }
    }
}

/// Emit `target` as one string. Multi-file targets (React: TSX + CSS module) are joined, each
/// file preceded by a `// file: <path>` (or `/* file: <path> */`) header.
pub fn emit(ir: &IrDocument, target: Target, opts: &Options) -> String {
    let files = emit_files(ir, target, opts);
    if files.len() == 1 {
        return files.into_iter().next().map(|f| f.contents).unwrap_or_default();
    }
    files
        .iter()
        .map(|f| {
            let header = if f.path.ends_with(".css") {
                format!("/* file: {} */\n", f.path)
            } else {
                format!("// file: {}\n", f.path)
            };
            header + &f.contents
        })
        .collect::<Vec<_>>()
        .join("\n")
}
