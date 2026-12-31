//! Token export (P5.7.2, PLAN 5.10): the reference design system (`fixtures/ds/tokens`) imported
//! through `variable.import` and exported again is the token files — the same collections, modes,
//! token kinds, values, aliases, scopes and descriptions, and its typography and shadow styles
//! (font families keep their first family: a string variable holds one, as in Figma) —
//! and every writer `vangogh-tokens` has accepts it. A vanGogh-made set round-trips through DTCG.

use serde_json::json;
use std::collections::BTreeMap;
use vangogh_commands::Registry;
use vangogh_commands::token_export::{STYLES_COLLECTION, export_token_set};
use vangogh_doc::{Actor, Doc, IdGen};
use vangogh_tokens as tk;

const FILES: [(&str, &str, &str); 6] = [
    ("Primitives", "Value", "primitives.tokens.json"),
    ("Brand", "vanGogh", "brand.vangogh.tokens.json"),
    ("Brand", "Site", "brand.site.tokens.json"),
    ("Theme", "Light", "theme.light.tokens.json"),
    ("Theme", "Dark", "theme.dark.tokens.json"),
    ("Styles", "Value", "styles.tokens.json"),
];

fn read(f: &str) -> String {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ds/tokens").join(f);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// A set with its ids replaced by names (collection, mode and variable names), so two sets made
/// with different ids compare by meaning.
/// Collection name → (mode names, default mode name, variable name → kind, values and settings).
type ByNames = BTreeMap<String, (Vec<String>, String, BTreeMap<String, String>)>;

fn by_names(set: &tk::TokenSet) -> ByNames {
    let var_name: BTreeMap<&str, &str> = set.variables().map(|(_, v)| (v.id.as_str(), v.name.as_str())).collect();
    let rename = |v: &tk::Value| -> String {
        match v {
            tk::Value::Alias(id) => format!("{{{}}}", var_name[id.as_str()]),
            tk::Value::Literal(l) => literal(l, &var_name),
        }
    };
    set.collections
        .iter()
        .map(|c| {
            let mode_name: BTreeMap<&str, &str> = c.modes.iter().map(|m| (m.id.as_str(), m.name.as_str())).collect();
            let vars = c
                .variables
                .iter()
                .map(|v| {
                    let values: Vec<String> = c.modes.iter().map(|m| rename(&v.values_by_mode[&m.id])).collect();
                    let detail = format!(
                        "{} {:?} scopes={:?} code={:?} desc={:?}",
                        v.kind, values, v.scopes, v.code_syntax, v.description
                    );
                    (v.name.clone(), detail)
                })
                .collect();
            (
                c.name.clone(),
                (
                    c.modes.iter().map(|m| m.name.clone()).collect(),
                    mode_name[c.default_mode.as_str()].to_string(),
                    vars,
                ),
            )
        })
        .collect()
}

/// A literal with dimensions in px, font families by their first family and composite fields'
/// aliases by name.
fn literal(l: &tk::Literal, names: &BTreeMap<&str, &str>) -> String {
    let field = |v: &tk::Value| match v {
        tk::Value::Alias(id) => format!("{{{}}}", names[id.as_str()]),
        tk::Value::Literal(l) => literal(l, names),
    };
    match l {
        tk::Literal::Dimension(d) => format!("{}px", d.to_px()),
        tk::Literal::Color(c) => c.to_hex(),
        // A string variable holds one family (Figma's model; the import keeps the first).
        tk::Literal::FontFamily(f) => f[0].clone(),
        tk::Literal::Typography(t) => {
            [&t.font_family, &t.font_size, &t.font_weight, &t.letter_spacing, &t.line_height].map(field).join(" ")
        }
        tk::Literal::Shadow(list) => list
            .iter()
            .map(|s| {
                format!("{} {}", [&s.color, &s.offset_x, &s.offset_y, &s.blur, &s.spread].map(field).join(" "), s.inset)
            })
            .collect::<Vec<_>>()
            .join(" | "),
        other => format!("{other:?}"),
    }
}

fn import_reference_ds() -> (Doc, tk::TokenSet) {
    let texts: Vec<String> = FILES.iter().map(|(_, _, f)| read(f)).collect();
    let files: Vec<tk::DtcgFile> = FILES
        .iter()
        .zip(&texts)
        .map(|(&(collection, mode, _), json)| tk::DtcgFile { collection, mode, json })
        .collect();
    let set = tk::from_dtcg_files(&files).unwrap_or_else(|e| panic!("{}", tk::join_errors(&e)));
    let reg = Registry::standard();
    let mut doc = Doc::new_with_page("Page 1");
    let mut ids = IdGen::for_session(1, &doc);
    let args = json!({"format": "dtcg", "files": FILES.iter().zip(&texts).map(|(&(c, m, _), j)| json!({"collection": c, "mode": m, "json": j})).collect::<Vec<_>>()});
    reg.exec(&mut doc, &mut ids, Actor::System, "variable.import", args).unwrap();
    (doc, set)
}

/// The built design system file (`fixtures/ds/reference-ds.vangogh`, made by its script) exports as
/// the token files it was built from: nothing the file's other commands did (bindings, styles,
/// components) changed a token, and `scopes: []` plumbing stayed plumbing.
#[test]
fn the_built_reference_ds_file_exports_as_its_token_files() {
    let (_, files) = import_reference_ds();
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ds/reference-ds.vangogh");
    let doc = vangogh_io::load(&path).unwrap();
    let out = export_token_set(doc.document());
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    let (want, got) = (by_names(&files), by_names(&out.set));
    assert_eq!(want, got);
    let dtcg = tk::to_dtcg(&out.set).unwrap();
    assert_eq!(by_names(&tk::from_dtcg(&dtcg).unwrap()), want, "DTCG round trip");
}

#[test]
fn the_reference_ds_exports_as_its_token_files() {
    let (doc, files) = import_reference_ds();
    let out = export_token_set(doc.document());
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    out.set.validate().unwrap_or_else(|e| panic!("{}", tk::join_errors(&e)));
    let (want, got) = (by_names(&files), by_names(&out.set));
    assert_eq!(want.keys().collect::<Vec<_>>(), got.keys().collect::<Vec<_>>());
    for (name, (modes, default, vars)) in &want {
        let (gm, gd, gv) = &got[name];
        assert_eq!((modes, default), (gm, gd), "{name}: modes");
        assert_eq!(vars.len(), gv.len(), "{name}: variable count");
        for (v, detail) in vars {
            assert_eq!(Some(detail), gv.get(v), "{name} / {v}");
        }
    }
    assert!(got.contains_key(STYLES_COLLECTION));

    // Every writer takes it.
    let dtcg = tk::to_dtcg(&out.set).unwrap();
    assert_eq!(by_names(&tk::from_dtcg(&dtcg).unwrap()), got, "DTCG round trip");
    for (what, text) in [
        ("css", tk::to_css(&out.set)),
        ("tailwind4", tk::to_tailwind_v4(&out.set)),
        ("tailwind3", tk::to_tailwind_v3(&out.set)),
        ("swift", tk::to_swiftui(&out.set, &Default::default())),
        ("compose", tk::to_compose(&out.set, &Default::default(), "Tokens")),
    ] {
        let text = text.unwrap_or_else(|e| panic!("{what}: {}", tk::join_errors(&e)));
        assert!(!text.trim().is_empty(), "{what}");
    }
    // Spacing is a length in CSS (a dimension), not a bare number.
    assert!(tk::to_css(&out.set).unwrap().contains("px;"));
}

#[test]
fn an_export_imports_as_the_same_document() {
    let (doc, _) = import_reference_ds();
    let first = export_token_set(doc.document()).set;
    let dtcg = tk::to_dtcg(&first).unwrap();
    let reg = Registry::standard();
    let mut again = Doc::new_with_page("Page 1");
    let mut ids = IdGen::for_session(1, &again);
    reg.exec(&mut again, &mut ids, Actor::System, "variable.import", json!({"format": "dtcg", "text": dtcg})).unwrap();
    assert_eq!(by_names(&export_token_set(again.document()).set), by_names(&first));
}

#[test]
fn kinds_follow_scopes_and_aliases_and_plain_variables_stay_plain() {
    let reg = Registry::standard();
    let mut doc = Doc::new_with_page("Page 1");
    let mut ids = IdGen::for_session(1, &doc);
    let mut run = |doc: &mut Doc, name: &str, args: serde_json::Value| {
        reg.exec(doc, &mut ids, Actor::System, name, args).unwrap_or_else(|e| panic!("{name}: {e}")).1.unwrap()
    };
    let col = run(&mut doc, "variable.createCollection", json!({"name": "Sizes"}))[0].to_string();
    let mut var = |doc: &mut Doc, name: &str, value: serde_json::Value| {
        run(doc, "variable.create", json!({"collection": col, "name": name, "type": "float", "value": value}))[0]
    };
    let base = var(&mut doc, "base/4", json!(4));
    let gap = var(&mut doc, "gap/sm", json!({"type": "variableAlias", "id": base.to_string()}));
    var(&mut doc, "ratio", json!(1.5));
    let run = |doc: &mut Doc, name: &str, args: serde_json::Value| {
        reg.exec(doc, &mut IdGen::for_session(2, doc), Actor::System, name, args)
            .unwrap_or_else(|e| panic!("{name}: {e}"))
    };
    run(&mut doc, "variable.setScopes", json!({"ids": [gap.to_string()], "scopes": ["gap"]}));
    let set = export_token_set(doc.document()).set;
    let kind = |name: &str| set.by_name(name).unwrap().1.kind;
    assert_eq!(kind("gap/sm"), tk::Kind::Dimension);
    assert_eq!(kind("base/4"), tk::Kind::Dimension, "an aliased primitive takes its users' kind");
    assert_eq!(kind("ratio"), tk::Kind::Number);
    assert_eq!(set.by_name("gap/sm").unwrap().1.scopes, Some(vec!["GAP".to_string()]));
    assert_eq!(set.by_name("ratio").unwrap().1.scopes, None, "all scopes = unsaid");
}
