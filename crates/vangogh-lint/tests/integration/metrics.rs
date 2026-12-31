//! `ds_metrics`: the design-system measures the Phase 5 exit and an AI draft's verification
//! record use (component and library share, bound colors, detached instances), on documents
//! built through commands.

use crate::common;

use common::*;
use serde_json::json;
use vangogh_lint::ds_metrics;
use vangogh_schema::{NodeKind, Paint, TextRun, TextStyle};

#[test]
fn component_and_library_share_count_leaf_layers() {
    let mut b = B::new();
    let s = b.screen("Screen", 390.0, 844.0, vangogh_schema::Device::Phone);
    let p = b.page();
    // Card: a frame with a head (title) and a body text: two leaves.
    let card = b.frame(p, "Card", 500.0, 0.0, 200.0, 100.0);
    let head = b.frame(card, "Head", 0.0, 0.0, 200.0, 40.0);
    b.text(head, "Title", 8.0, 8.0, 100.0, 20.0, 16.0, "#111111");
    b.text(card, "Body", 8.0, 50.0, 100.0, 20.0, 14.0, "#111111");
    // Chip, to come from a library: a label and an icon.
    let chip = b.frame(p, "Chip", 800.0, 0.0, 80.0, 32.0);
    b.text(chip, "Tag", 8.0, 8.0, 40.0, 16.0, 12.0, "#111111");
    b.rect(chip, "Dot", 60.0, 12.0, 8.0, 8.0, "#111111");
    // Hand-drawn on the screen: a rectangle, a boolean icon (one shape), a hidden layer, an
    // empty layout frame holding the instances.
    b.rect(s, "Banner", 0.0, 0.0, 390.0, 40.0, "#EEEEEE");
    let union = b.add(s, NodeKind::BooleanOp, "Icon", 0.0, 60.0, 24.0, 24.0);
    b.rect(union, "A", 0.0, 0.0, 12.0, 12.0, "#111111");
    b.rect(union, "B", 6.0, 6.0, 12.0, 12.0, "#111111");
    let hidden = b.rect(s, "Old", 0.0, 100.0, 10.0, 10.0, "#111111");
    b.n(hidden).visible = false;
    let list = b.frame(s, "List", 0.0, 200.0, 390.0, 400.0);
    let mut doc = b.build();

    let card_main = exec(&mut doc, "component.create", json!({ "ids": [card] }))[0];
    let chip_main = exec(&mut doc, "component.create", json!({ "ids": [chip] }))[0];
    let lib = json!({ "fileKey": "ds", "key": "chip", "version": "1" });
    exec(&mut doc, "node.setProperties", json!({ "ids": [chip_main], "properties": { "library": lib } }));
    for (main, y) in [(card_main, 0), (card_main, 120), (chip_main, 240)] {
        exec(&mut doc, "instance.create", json!({ "component": main, "parent": list, "x": 0, "y": y }));
    }

    let m = ds_metrics(&doc, Some(&[s]));
    // Banner + the boolean icon by hand; 2 + 2 Card leaves; 2 Chip leaves from the library.
    assert_eq!((m.layers, m.component_layers, m.library_layers), (8, 6, 2), "{m:#?}");
    assert_eq!(m.component_share(), 0.75);
    assert_eq!(m.library_share(), 0.25);
    assert_eq!((m.detached, m.detached_layers.len()), (0, 0));
    // The mains on the page aren't in the screen's scope; the whole file counts them as hand-made.
    let all = ds_metrics(&doc, None);
    assert_eq!((all.layers, all.component_layers), (12, 6), "{all:#?}");
    // An empty scope measures nothing (shares are 1).
    let none = ds_metrics(&doc, Some(&[]));
    assert_eq!((none.layers, none.component_share(), none.bound_color_share()), (0, 1.0, 1.0));
}

#[test]
fn a_leaf_instance_contributes_to_component_and_library_share() {
    let mut b = B::new();
    let screen = b.screen("Checkout", 390.0, 844.0, vangogh_schema::Device::Phone);
    b.text(screen, "Pay $48", 8.0, 8.0, 120.0, 20.0, 16.0, "#FFFFFF");
    let page = b.page();
    let action = b.frame(page, "Payment action", 500.0, 0.0, 144.0, 48.0);
    let mut doc = b.build();
    let main = exec(&mut doc, "component.create", json!({ "ids": [action] }))[0];
    let lib = json!({ "fileKey": "ds", "key": "action", "version": "1" });
    exec(&mut doc, "node.setProperties", json!({ "ids": [main], "properties": { "library": lib } }));
    let instance = exec(&mut doc, "instance.create", json!({ "component": main, "parent": screen }))[0];
    let m = ds_metrics(&doc, Some(&[screen]));
    assert_eq!((m.layers, m.component_layers, m.library_layers), (2, 1, 1));
    exec(&mut doc, "instance.detach", json!({ "ids": [instance] }));
    let detached = ds_metrics(&doc, Some(&[screen]));
    assert_eq!((detached.layers, detached.component_layers, detached.library_layers), (2, 0, 0));
}

#[test]
fn bound_colors_count_variables_and_styles_but_never_text_ranges() {
    let mut b = B::new();
    let s = b.screen("Screen", 390.0, 844.0, vangogh_schema::Device::Phone);
    let by_var = b.rect(s, "By variable", 0.0, 0.0, 10.0, 10.0, "#2563EB");
    let by_style = b.rect(s, "By style", 0.0, 20.0, 10.0, 10.0, "#2563EB");
    let raw = b.rect(s, "Raw", 0.0, 40.0, 10.0, 10.0, "#2563EB");
    b.n(raw).strokes = vec![Paint::solid(hex("#111111"))];
    b.n(raw).stroke_weight = 1.0;
    // A stroke of weight 0 isn't drawn; a hidden paint neither.
    let thin = b.rect(s, "No stroke", 0.0, 60.0, 10.0, 10.0, "#2563EB");
    b.n(thin).strokes = vec![Paint::solid(hex("#111111"))];
    b.n(thin).fills[0] = Paint::Solid { color: hex("#2563EB"), opacity: 1.0, visible: false };
    let t = b.text(s, "Hello world", 0.0, 80.0, 100.0, 20.0, 16.0, "#111111");
    let style = TextStyle { fills: Some(vec![Paint::solid(hex("#2563EB"))]), ..TextStyle::default() };
    b.n(t).text.as_mut().unwrap().runs = vec![TextRun { start: 6, end: 11, style }];
    let mut doc = b.build();
    let (col, _) = collection(&mut doc, "Theme", &["Light"]);
    let brand = variable(&mut doc, col, "color/brand", json!("#2563EB"), &[]);
    let ink = variable(&mut doc, col, "color/ink", json!("#111111"), &[]);
    let paper = variable(&mut doc, col, "color/paper", json!("#FFFFFF"), &[]);
    bind(&mut doc, &[by_var], "fills.0.color", brand);
    bind(&mut doc, &[t], "fills.0.color", ink);
    bind(&mut doc, &[s], "fills.0.color", paper);
    exec(&mut doc, "style.create", json!({ "type": "fill", "name": "Brand", "from": by_style }));

    let m = ds_metrics(&doc, Some(&[s]));
    // Screen, by variable, by style, text: bound. Raw fill, raw stroke, the range color: not.
    assert_eq!((m.solid_paints, m.bound_paints), (7, 4), "{m:#?}");
    let unbound: Vec<(vangogh_schema::NodeId, &str)> =
        m.unbound_paints.iter().map(|u| (u.node_id, u.property.as_str())).collect();
    assert_eq!(unbound, [(raw, "fills.0.color"), (raw, "strokes.0.color"), (t, "text.runs.0.style.fills.0.color")]);
    let _ = thin;
}

#[test]
fn a_component_sets_outline_is_not_a_paint_of_the_design() {
    // combineAsVariants draws the set's purple dashed outline (Figma's set chrome): it is not one
    // of the file's colors, so it is neither bound nor unbound.
    let mut b = B::new();
    let p = b.page();
    let a = b.frame(p, "Kind=a", 0.0, 0.0, 40.0, 20.0);
    let c = b.frame(p, "Kind=b", 60.0, 0.0, 40.0, 20.0);
    let mut doc = b.build();
    let mains = exec(&mut doc, "component.createMultiple", json!({ "ids": [a, c] }));
    let set = exec(&mut doc, "componentSet.combineAsVariants", json!({ "ids": mains }))[0];
    assert!(!doc.get(set).unwrap().strokes.is_empty(), "the set has its outline");
    let m = ds_metrics(&doc, None);
    assert_eq!((m.solid_paints, m.bound_paints), (0, 0), "{m:#?}");
    assert_eq!(m.bound_color_share(), 1.0);
}

#[test]
fn text_in_a_system_style_with_a_bound_colour_is_on_the_system() {
    // Paragraphs and headings are text layers: a text style linked and the colour bound is the
    // system's look (library share); a type field set over the style, a raw colour or a run
    // colour isn't. A bold word is emphasis and keeps it on the system.
    let mut b = B::new();
    let s = b.screen("Screen", 390.0, 844.0, vangogh_schema::Device::Phone);
    let mut texts = vec![];
    for (k, name) in ["On system", "Bold word", "Raw colour", "Run colour", "No style", "Detached"].iter().enumerate() {
        texts.push(b.text(s, name, 0.0, 30.0 * k as f64, 200.0, 20.0, 16.0, "#111111"));
    }
    let bold = TextStyle { font_weight: Some(700), ..TextStyle::default() };
    b.n(texts[1]).text.as_mut().unwrap().runs = vec![TextRun { start: 0, end: 4, style: bold }];
    let red = TextStyle { fills: Some(vec![Paint::solid(hex("#CC0000"))]), ..TextStyle::default() };
    b.n(texts[3]).text.as_mut().unwrap().runs = vec![TextRun { start: 0, end: 3, style: red }];
    let mut doc = b.build();
    let (col, _) = collection(&mut doc, "Theme", &["Light"]);
    let ink = variable(&mut doc, col, "color/ink", json!("#111111"), &[]);
    let body = exec(&mut doc, "style.create", json!({ "type": "text", "name": "Body", "from": texts[0] }))[0];
    let styled = [texts[0], texts[1], texts[2], texts[3], texts[5]];
    exec(&mut doc, "style.apply", json!({ "ids": styled, "style": body }));
    let bound: Vec<_> = texts.iter().copied().filter(|t| *t != texts[2]).collect();
    bind(&mut doc, &bound, "fills.0.color", ink);
    // A size typed over the style detaches it.
    exec(&mut doc, "text.setStyle", json!({ "ids": [texts[5]], "fontSize": 30 }));
    let m = ds_metrics(&doc, Some(&[s]));
    assert_eq!((m.layers, m.library_layers, m.system_text_layers, m.component_layers), (6, 2, 2, 0), "{m:#?}");
}
