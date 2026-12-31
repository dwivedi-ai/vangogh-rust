//! The design system in code, from documents made through commands: components become their
//! own React components (props from component properties, a branch per variant) and instances
//! their usages; bound variables become token references named by `vangogh_tokens` (code syntax
//! first) with the value in the layer's modes as the fallback; semantics become roles and alt
//! text; a right-to-left layer gets `dir="rtl"` and mirrored boxes.

use crate::common;

use common::exec;
use serde_json::json;
use vangogh_codegen::{
    DocProvider, IrKind, IrPaint, IrPropKind, IrPropValue, Options, StyleValue, Target, emit, emit_files, lower,
};
use vangogh_doc::Doc;
use vangogh_schema::{Color, NodeId, NodeKind, Paint, StrokeStyle, VariableValue};

/// The contents of the emitted file at `path`.
fn file<'a>(files: &'a [(String, String)], path: &str) -> &'a str {
    let names: Vec<&String> = files.iter().map(|f| &f.0).collect();
    &files.iter().find(|f| f.0 == path).unwrap_or_else(|| panic!("no {path}: {names:?}")).1
}

#[test]
fn each_use_of_a_component_has_its_own_svg_ids() {
    // Two Buttons on a page would share the first one's dash mask: an SVG id is the page's.
    let mut f = common::components();
    for n in f.doc.nodes.values_mut() {
        if n.kind == NodeKind::Component {
            let n = std::sync::Arc::make_mut(n);
            n.strokes = vec![Paint::solid(Color::from_hex("#111827").unwrap())];
            n.stroke_weight = 2.0;
            n.stroke_style = Some(StrokeStyle { dashes: vec![4.0, 2.0], ..StrokeStyle::default() });
        }
    }
    let ir = lower(&f.doc, f.root, &f.provider).unwrap();
    for target in [Target::React, Target::Tailwind] {
        let files: Vec<(String, String)> =
            emit_files(&ir, target, &Options::default()).into_iter().map(|f| (f.path, f.contents)).collect();
        let button = file(&files, "Button.tsx");
        assert!(button.contains("import { useId } from \"react\";"), "{button}");
        assert!(button.contains("  const uid = useId();\n"), "{button}");
        assert!(button.contains("id={`${uid}sd-") && button.contains("={`url(#${uid}sd-"), "{button}");
        assert!(!button.contains("id=\"sd-") && !button.contains("url(#sd-"), "{button}");
        // A screen's own layers are on the page once: their ids stay as they are.
        let screen = file(&files, "Checkout.tsx");
        assert!(!screen.contains("useId"), "{screen}");
    }
}

#[test]
fn components_become_react_components_and_instances_their_usages() {
    let f = common::components();
    let ir = lower(&f.doc, f.root, &f.provider).unwrap();
    // One definition (the set), its two variants, default first; three properties.
    assert_eq!(ir.components.len(), 1);
    let def = &ir.components[0];
    assert_eq!(def.name, "Button");
    assert_eq!(def.variants.iter().map(|v| v.values["Variant"].as_str()).collect::<Vec<_>>(), ["primary", "secondary"]);
    let props: Vec<(&str, IrPropKind)> = def.props.iter().map(|p| (p.name.as_str(), p.kind)).collect();
    assert_eq!(
        props,
        [("Label", IrPropKind::Text), ("Show icon", IrPropKind::Boolean), ("Variant", IrPropKind::Variant)]
    );
    // The icon a boolean shows is in the definition though the main hides it.
    let icon = def.variants[0].root.children.iter().find(|c| c.name == "Icon").unwrap();
    assert_eq!(icon.bind.as_ref().unwrap().visible.as_deref(), Some("Show icon"));
    // Instances: two references, the overridden one expanded.
    let refs: Vec<_> = ir.root.children.iter().map(|c| (c.kind, c.component.as_ref().and_then(|x| x.source))).collect();
    assert_eq!(refs[0], (IrKind::ComponentRef, Some(def.source)));
    assert_eq!(refs[1], (IrKind::ComponentRef, Some(def.source)));
    assert_eq!(refs[2], (IrKind::ComponentRef, None));
    assert_eq!(
        ir.root.children[1].component.as_ref().unwrap().props["Variant"],
        IrPropValue::Variant { value: "secondary".into() }
    );

    let react: Vec<(String, String)> =
        emit_files(&ir, Target::React, &Options::default()).into_iter().map(|f| (f.path, f.contents)).collect();
    let screen = file(&react, "Checkout.tsx");
    assert!(screen.contains("import { Button } from \"./Button\";"), "{screen}");
    assert!(
        screen.contains("<Button className={styles.button} label=\"Pay now\" showIcon variant=\"primary\" />"),
        "{screen}"
    );
    assert!(screen.contains("label=\"Cancel\" variant=\"secondary\" />"), "{screen}");
    // The override (a red fill) can't be said with props: that instance is written out.
    assert!(screen.contains("data-component=\"Button\""), "{screen}");
    let button = file(&react, "Button.tsx");
    assert!(button.contains("/** The one button: primary for the main action. */"), "{button}");
    assert!(button.contains("export type ButtonProps = {\n  label?: string;\n  showIcon?: boolean;\n  variant?: \"primary\" | \"secondary\";\n  className?: string;\n};"), "{button}");
    assert!(
        button.contains("export function Button({ label = \"Button\", showIcon = false, variant = \"primary\", className }: ButtonProps) {"),
        "{button}"
    );
    assert!(button.contains("  if (variant === \"secondary\") {\n    return ("), "{button}");
    assert!(button.contains("{showIcon && ("), "{button}");
    assert!(button.contains(">{label}</p>"), "{button}");
    assert!(button.contains("className={[styles.variantPrimary, className].filter(Boolean).join(\" \")}"), "{button}");
    // The definition's roots have no specificity: the placement a usage passes wins.
    let css = file(&react, "Button.module.css");
    assert!(css.contains(":where(.variantPrimary) {") && css.contains(":where(.variantSecondary) {"), "{css}");
    // Tailwind: the same component, and the usage's placement made important.
    let tw: Vec<(String, String)> =
        emit_files(&ir, Target::Tailwind, &Options::default()).into_iter().map(|f| (f.path, f.contents)).collect();
    assert!(file(&tw, "Checkout.tsx").contains("<Button className=\"!"), "{}", file(&tw, "Checkout.tsx"));
    assert!(file(&tw, "Button.tsx").contains("export function Button("));
    // Targets that can't define components write the instances out.
    let html = emit(&ir, Target::Html, &Options::default());
    assert!(html.contains("Pay now") && html.contains("Cancel") && !html.contains("<Button"), "{html}");
    let swift = emit(&ir, Target::SwiftUi, &Options::default());
    assert!(swift.contains("Pay now") && !swift.contains("Button(label"), "{swift}");
}

#[test]
fn bound_variables_are_tokens_named_like_the_token_export() {
    let mut doc = Doc::new_with_page("Page 1");
    let page = doc.pages()[0];
    let col = exec(&mut doc, "variable.createCollection", json!({ "name": "Theme", "modes": ["Light", "Dark"] }))[0];
    let modes: Vec<NodeId> =
        doc.get(col).unwrap().variable_collection.as_ref().unwrap().modes.iter().map(|m| m.mode_id).collect();
    let surface = exec(
        &mut doc,
        "variable.create",
        json!({ "collection": col, "name": "color/bg/surface", "type": "color", "value": "#FFFFFF", "scopes": ["frameFill"] }),
    )[0];
    exec(&mut doc, "variable.setValue", json!({ "id": surface, "mode": modes[1], "value": "#18181B" }));
    exec(&mut doc, "variable.setCodeSyntax", json!({ "id": surface, "web": "var(--surface)", "ios": "Color.surface" }));
    let gap = exec(
        &mut doc,
        "variable.create",
        json!({ "collection": col, "name": "space/stack", "type": "float", "value": 12 }),
    )[0];
    let card = exec(
        &mut doc,
        "frame.create",
        json!({ "parent": page, "name": "Card", "x": 0, "y": 0, "w": 200, "h": 100, "fill": "#FFFFFF" }),
    )[0];
    exec(&mut doc, "autoLayout.add", json!({ "ids": [card], "mode": "vertical" }));
    exec(&mut doc, "variable.bind", json!({ "ids": [card], "path": "fills.0.color", "variable": surface }));
    exec(&mut doc, "variable.bind", json!({ "ids": [card], "path": "autoLayout.gap", "variable": gap }));
    exec(&mut doc, "node.setMode", json!({ "ids": [card], "collection": col, "mode": modes[1] }));

    let ir = lower(doc.document(), card, &DocProvider).unwrap();
    // The fallback is the value in the layer's modes (Dark), what the document's resolver gives.
    let IrPaint::Solid { color: StyleValue::Token { name, fallback, code_syntax, .. } } = &ir.root.style.fills[0]
    else {
        panic!("{:?}", ir.root.style.fills)
    };
    assert_eq!(name, "color/bg/surface");
    assert_eq!(Some(VariableValue::Color(*fallback)), doc.resolve_variable(surface, card));
    assert_eq!(code_syntax.as_ref().unwrap().web.as_deref(), Some("var(--surface)"));
    let o = Options::default();
    let css = emit(&ir, Target::Html, &o);
    assert!(css.contains("background-color: var(--surface, #18181B);"), "{css}");
    assert!(css.contains("gap: calc(var(--space-stack, 12)*1px);"), "{css}");
    let swift = emit(&ir, Target::SwiftUi, &o);
    assert!(swift.contains("Color.surface") && swift.contains("12 /* space/stack */"), "{swift}");
    let kt = emit(&ir, Target::Compose, &o);
    assert!(kt.contains("VanGoghTheme.colors.colorBgSurface"), "{kt}");
}

#[test]
fn declared_dimensions_follow_modes_without_overriding_flexible_sizing() {
    use vangogh_codegen::IrSizing;
    let (mut doc, control, col, compact) = common::density_control();
    let opts = Options::default();
    for h in [32, 24] {
        if h == 24 {
            exec(&mut doc, "node.setMode", json!({"ids":[control],"collection":col,"mode":compact}));
        }
        let mut ir = lower(doc.document(), control, &DocProvider).unwrap();
        assert_eq!(ir.root.layout.bounds.height, f64::from(h));
        let rule = format!("height: var(--size-control, {h}px);");
        for target in [Target::Html, Target::React] {
            let css = emit_files(&ir, target, &opts).into_iter().map(|f| f.contents).collect::<String>();
            assert!(css.contains(&rule) && css.contains("width: calc(var(--measure, 84)*1px);"), "{css}");
        }
        let tw = emit(&ir, Target::Tailwind, &opts);
        assert!(tw.contains("var(--size-control)") && tw.contains("var(--measure)"), "{tw}");
        let swift = emit(&ir, Target::SwiftUi, &opts);
        assert!(swift.contains(&format!("{h} /* size/control */")), "{swift}");
        let kt = emit(&ir, Target::Compose, &opts);
        assert!(kt.contains(&format!("{h}.dp /* size/control */")), "{kt}");
        assert!(swift.contains("Size tokens use") && kt.contains("Size tokens use"));
        ir.root.layout.sizing.x = IrSizing::Fill;
        ir.root.layout.sizing.y = IrSizing::Hug;
        let fluid = emit(&ir, Target::Html, &opts);
        assert!(!fluid.contains("--measure") && !fluid.contains("--size-control"), "{fluid}");
    }
}

/// Review 4 #4: a variable whose name another collection shares is named as the token export
/// names it (`Brand/color/bg` → `--brand-color-bg`, `brandColorBg`), so the generated code
/// references what the exported theme defines.
#[test]
fn tokens_shared_by_two_collections_are_named_like_the_export() {
    use vangogh_commands::token_export::{TokenFormat, write};
    let mut doc = Doc::new_with_page("Page 1");
    let page = doc.pages()[0];
    let mut bg = vec![];
    for (name, value) in [("Brand", "#FF0000"), ("Product", "#00FF00")] {
        let col = exec(&mut doc, "variable.createCollection", json!({ "name": name }))[0];
        bg.push(
            exec(
                &mut doc,
                "variable.create",
                json!({ "collection": col, "name": "color/bg", "type": "color", "value": value }),
            )[0],
        );
    }
    let card = exec(
        &mut doc,
        "frame.create",
        json!({ "parent": page, "name": "Card", "x": 0, "y": 0, "w": 200, "h": 100, "fill": "#FFFFFF" }),
    )[0];
    exec(&mut doc, "variable.bind", json!({ "ids": [card], "path": "fills.0.color", "variable": bg[0] }));
    let ir = lower(doc.document(), card, &DocProvider).unwrap();
    let IrPaint::Solid { color: StyleValue::Token { name, .. } } = &ir.root.style.fills[0] else {
        panic!("{:?}", ir.root.style.fills)
    };
    assert_eq!(name, "Brand/color/bg");
    let o = Options::default();
    let modes = Default::default();
    let theme = |f| write(&doc, f, &modes).unwrap().0;
    assert!(emit(&ir, Target::Html, &o).contains("var(--brand-color-bg,"));
    assert!(theme(TokenFormat::Css).contains("--brand-color-bg:"));
    assert!(emit(&ir, Target::SwiftUi, &o).contains("Color.brandColorBg"));
    assert!(theme(TokenFormat::Swift).contains("static let brandColorBg"));
    assert!(emit(&ir, Target::Compose, &o).contains("VanGoghTheme.colors.brandColorBg"));
    assert!(theme(TokenFormat::Compose).contains("val brandColorBg"));
}

#[test]
fn semantics_and_right_to_left_layers() {
    let mut doc = Doc::new_with_page("Page 1");
    let page = doc.pages()[0];
    let screen =
        exec(&mut doc, "frame.create", json!({ "parent": page, "name": "Inbox", "x": 0, "y": 0, "w": 300, "h": 100 }))
            [0];
    let row =
        exec(&mut doc, "frame.create", json!({ "parent": screen, "name": "Row", "x": 0, "y": 0, "w": 300, "h": 40 }))
            [0];
    let a = exec(
        &mut doc,
        "shape.createRectangle",
        json!({ "parent": row, "name": "Photo", "x": 0, "y": 0, "w": 40, "h": 40 }),
    )[0];
    exec(&mut doc, "shape.createRectangle", json!({ "parent": row, "name": "B", "x": 50, "y": 0, "w": 60, "h": 40 }));
    exec(&mut doc, "autoLayout.add", json!({ "ids": [row], "mode": "horizontal", "gap": 10 }));
    exec(&mut doc, "node.setProperties", json!({ "ids": [row], "properties": { "layoutDirection": "rtl" } }));
    let alt = json!({ "semantics": { "role": "image", "alt": "Ada's photo" } });
    exec(&mut doc, "node.setProperties", json!({ "ids": [a], "properties": alt }));

    let ir = lower(doc.document(), screen, &DocProvider).unwrap();
    let row_ir = &ir.root.children[0];
    assert_eq!(row_ir.layout.direction, Some(vangogh_codegen::IrDirection::Rtl));
    // Mirrored like vanGogh's layout pass placed them: the first child right of the second.
    let placed: Vec<f64> = doc.children(row).iter().map(|c| doc.get(*c).unwrap().transform.e).collect();
    let lowered: Vec<f64> = row_ir.children.iter().map(|c| c.layout.bounds.x).collect();
    assert_eq!(lowered, placed);
    assert!(lowered[0] > lowered[1], "{lowered:?}");
    let photo = &row_ir.children[0];
    assert_eq!(photo.semantics.as_ref().unwrap().label.as_deref(), Some("Ada's photo"));
    let html = emit(&ir, Target::Html, &Options::default());
    assert!(html.contains("dir=\"rtl\""), "{html}");
    assert!(html.contains("role=\"img\"") && html.contains("aria-label=\"Ada's photo\""), "{html}");
    let swift = emit(&ir, Target::SwiftUi, &Options::default());
    assert!(swift.contains(".environment(\\.layoutDirection, .rightToLeft)"), "{swift}");
    // A root inside a right-to-left frame is right to left itself.
    let ir = lower(doc.document(), a, &DocProvider).unwrap();
    assert_eq!(ir.root.layout.direction, Some(vangogh_codegen::IrDirection::Rtl));
}

#[test]
fn instances_with_slot_content_are_written_out() {
    let mut doc = Doc::new_with_page("Page 1");
    let page = doc.pages()[0];
    let card =
        exec(&mut doc, "frame.create", json!({ "parent": page, "name": "Card", "x": 500, "y": 0, "w": 200, "h": 120 }))
            [0];
    let body =
        exec(&mut doc, "frame.create", json!({ "parent": card, "name": "Body", "x": 0, "y": 40, "w": 200, "h": 80 }))
            [0];
    let main = exec(&mut doc, "component.create", json!({ "ids": [card] }))[0];
    exec(&mut doc, "component.convertToSlot", json!({ "ids": [body], "name": "Content" }));
    let screen =
        exec(&mut doc, "frame.create", json!({ "parent": page, "name": "Screen", "x": 0, "y": 0, "w": 400, "h": 400 }))
            [0];
    let plain = exec(&mut doc, "instance.create", json!({ "component": main, "parent": screen, "x": 0, "y": 0 }))[0];
    let filled = exec(&mut doc, "instance.create", json!({ "component": main, "parent": screen, "x": 0, "y": 200 }))[0];
    let slot = doc.find(filled, |n| n.name == "Body")[0];
    exec(&mut doc, "text.create", json!({ "parent": slot, "characters": "Hello", "name": "Greeting" }));

    let ir = lower(doc.document(), screen, &DocProvider).unwrap();
    let source = |id: NodeId| {
        let n = ir.root.children.iter().find(|c| c.source == id).unwrap();
        n.component.as_ref().unwrap().source
    };
    assert_eq!(source(plain), Some(main), "an empty slot: referenced");
    assert_eq!(source(filled), None, "slot content can't ride on a reference: written out");
    let react = emit(&ir, Target::React, &Options::default());
    assert!(react.contains("<Card className={styles.card} />") && react.contains(">Hello</p>"), "{react}");
}

/// A usage of `component` in `screen`: the `<Component …/>` line.
fn usage<'a>(screen: &'a str, component: &str) -> &'a str {
    let open = format!("<{component} ");
    screen.lines().find(|l| l.trim_start().starts_with(&open)).unwrap_or_else(|| panic!("no {open}: {screen}"))
}

#[test]
fn reserved_and_colliding_names_stay_valid_code() {
    let f = common::names();
    let ir = lower(&f.doc, f.root, &f.provider).unwrap();
    for t in [Target::React, Target::Tailwind] {
        let files: Vec<(String, String)> =
            emit_files(&ir, t, &Options::default()).into_iter().map(|f| (f.path, f.contents)).collect();
        let row = file(&files, "ListRow.tsx");
        // Reserved words are attributes (`<ListRow switch />`) bound to locals in the definition.
        assert!(
            row.contains("export function ListRow({ className2 = \"\", default: default_ = \"Row\", showIcon = false, styles: styles_ = true, switch: switch_ = false, showIcon2 = false, className }: ListRowProps) {"),
            "{t:?} {row}"
        );
        assert!(row.contains("  default?: string;\n") && row.contains("  switch?: boolean;\n"), "{t:?} {row}");
        assert!(
            row.contains("{switch_ && (") && row.contains(">{default_}</p>") && row.contains("{styles_ && ("),
            "{t:?} {row}"
        );
        assert!(!row.contains("{switch &&") && !row.contains("{default}"), "{t:?} {row}");
        // Usages pass the props by the definition's names: no duplicate attribute, and the
        // "Class name" property doesn't clash with the placement className.
        let screen = file(&files, "Card.tsx");
        let list_row = usage(screen, "ListRow");
        for a in [
            " switch",
            " default=\"Wi-Fi\"",
            " className2=\"wide\"",
            " styles={false}",
            " showIcon ",
            " showIcon2={false}",
        ] {
            assert!(list_row.contains(a), "{t:?} {a} {list_row}");
        }
        assert_eq!(list_row.matches("className=").count(), 1, "{t:?} {list_row}");
        // Code-linked components keep their exported names, aliased where the root or another
        // component has the name; generated ones never take a linked name.
        assert!(screen.contains("import { Card as LinkedCard } from \"@/ui/card\";"), "{t:?} {screen}");
        assert!(screen.contains("import { Icon } from \"@/ui/icon\";"), "{t:?} {screen}");
        assert!(screen.contains("import { Icon2 } from \"./Icon2\";"), "{t:?} {screen}");
        assert!(
            screen.contains("<LinkedCard ") && screen.contains("<Icon ") && screen.contains("<Icon2 "),
            "{t:?} {screen}"
        );
    }
}

/// The modifier chain of the view / call that starts at `head` (up to the next blank-indented
/// sibling head `next`).
fn chunk<'a>(code: &'a str, head: &str, next: &str) -> &'a str {
    let start = code.find(head).unwrap_or_else(|| panic!("no {head}: {code}"));
    let rest = &code[start + head.len()..];
    &rest[..rest.find(next).unwrap_or(rest.len())]
}

#[test]
fn right_to_left_text_alignment_padding_and_positions_stay_physical() {
    let mut doc = Doc::new_with_page("Page 1");
    let page = doc.pages()[0];
    let screen =
        exec(&mut doc, "frame.create", json!({ "parent": page, "name": "Inbox", "x": 0, "y": 0, "w": 300, "h": 300 }))
            [0];
    let card =
        exec(&mut doc, "frame.create", json!({ "parent": screen, "name": "Card", "x": 0, "y": 0, "w": 300, "h": 120 }))
            [0];
    let text = |doc: &mut Doc, s: &str| {
        exec(doc, "text.create", json!({ "parent": card, "characters": s, "name": s, "x": 0, "y": 0 }))[0]
    };
    let right = text(&mut doc, "Right");
    exec(&mut doc, "text.setStyle", json!({ "ids": [right], "align": "right" }));
    text(&mut doc, "Left"); // left: the default
    // Padding left 24, right 8.
    exec(&mut doc, "autoLayout.add", json!({ "ids": [card], "mode": "vertical", "padding": [8, 8, 8, 24] }));
    let badges = exec(
        &mut doc,
        "frame.create",
        json!({ "parent": screen, "name": "Badges", "x": 0, "y": 150, "w": 100, "h": 40 }),
    )[0];
    exec(
        &mut doc,
        "shape.createRectangle",
        json!({ "parent": badges, "name": "Dot", "x": 10, "y": 4, "w": 8, "h": 8, "fill": "#DC2626" }),
    );
    let rtl = json!({ "layoutDirection": "rtl" });
    exec(&mut doc, "node.setProperties", json!({ "ids": [card, badges], "properties": rtl }));
    let ir = lower(doc.document(), screen, &DocProvider).unwrap();

    // SwiftUI: under `.rightToLeft`, leading is the right side.
    let swift = emit(&ir, Target::SwiftUi, &Options::default());
    assert!(swift.contains(".padding(EdgeInsets(top: 8, leading: 8, bottom: 8, trailing: 24))"), "{swift}");
    let right = chunk(&swift, "Text(verbatim: \"Right\")", "Text(");
    assert!(!right.contains("multilineTextAlignment"), "right is leading: {right}");
    let left = chunk(&swift, "Text(verbatim: \"Left\")", "}");
    assert!(left.contains(".multilineTextAlignment(.trailing)"), "left is trailing: {left}");

    // Compose: the physical sides, said outright.
    let kt = emit(&ir, Target::Compose, &Options::default());
    assert!(kt.contains("absolutePadding(left = 24.dp, top = 8.dp, right = 8.dp, bottom = 8.dp)"), "{kt}");
    assert!(chunk(&kt, "text = \"Right\"", "Text(").contains("textAlign = TextAlign.Right"), "{kt}");
    assert!(chunk(&kt, "text = \"Left\"", ")\n").contains("textAlign = TextAlign.Left"), "{kt}");
    assert!(
        kt.contains(".align(AbsoluteAlignment.TopLeft)") && kt.contains(".absoluteOffset(x = 10.dp, y = 4.dp)"),
        "{kt}"
    );
    assert!(kt.contains("import androidx.compose.ui.AbsoluteAlignment"), "{kt}");
    assert!(!kt.contains("TextAlign.End") && !kt.contains("padding(start"), "{kt}");
}

#[test]
fn widget_roles_reach_every_target() {
    let f = common::names();
    let ir = lower(&f.doc, f.root, &f.provider).unwrap();
    let html = emit(&ir, Target::Html, &Options::default());
    for (role, extra) in [
        ("switch", "aria-checked=\"false\" tabindex=\"0\""),
        ("checkbox", "aria-checked=\"false\" tabindex=\"0\""),
        ("radio", "aria-checked=\"false\" tabindex=\"0\""),
        ("tab", "aria-selected=\"false\" tabindex=\"0\""),
        ("menuitem", "tabindex=\"-1\""),
        ("slider", "aria-valuenow=\"0\" tabindex=\"0\""),
    ] {
        assert!(html.contains(&format!("role=\"{role}\" {extra}")), "{role}: {html}");
    }
    assert!(html.contains("role=\"dialog\" aria-label=\"A dialog\""), "{html}");
    // Decorative: hidden, and unnamed.
    assert!(html.contains("aria-hidden=\"true\"") && !html.contains("A presentation"), "{html}");
    // React types these as numbers.
    let react: Vec<(String, String)> =
        emit_files(&ir, Target::React, &Options::default()).into_iter().map(|f| (f.path, f.contents)).collect();
    let card = file(&react, "Card.tsx");
    assert!(
        card.contains("tabIndex={0}") && card.contains("aria-valuenow={0}") && !card.contains("tabindex"),
        "{card}"
    );

    let swift = emit(&ir, Target::SwiftUi, &Options::default());
    let toggle = chunk(&swift, ".accessibilityElement(children: .combine)\n", "Rectangle()");
    assert!(
        toggle.contains(".accessibilityLabel(\"A switch\")\n") && toggle.contains(".accessibilityAddTraits(.isToggle)"),
        "{toggle}"
    );
    assert!(swift.contains(".accessibilityAdjustableAction { _ in }"), "{swift}");
    assert!(swift.contains(".accessibilityAddTraits(.isModal)"), "{swift}");
    assert!(swift.contains(".accessibilityHidden(true)") && !swift.contains("A presentation"), "{swift}");

    let kt = emit(&ir, Target::Compose, &Options::default());
    for r in ["Switch", "Checkbox", "RadioButton", "Tab"] {
        assert!(
            kt.contains(&format!("semantics(mergeDescendants = true) {{ role = Role.{r}; contentDescription")),
            "{r}: {kt}"
        );
    }
    assert!(kt.contains("progressBarRangeInfo = ProgressBarRangeInfo(0f, 0f..1f)"), "{kt}");
    assert!(kt.contains("semantics { dialog(); contentDescription = \"A dialog\" }"), "{kt}");
    assert!(kt.contains("clearAndSetSemantics {}") && !kt.contains("A presentation"), "{kt}");
}
