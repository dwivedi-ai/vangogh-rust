//! CSS / Tailwind v4 and Figma REST variables import: the fixtures in `tests/fixtures/`, the
//! rules for modes, names and kinds, and the error messages (one line each, naming the property
//! and line or the JSON location, so a person or a model can fix the input).

use crate::common;

use std::path::PathBuf;

use common::*;
use vangogh_tokens::*;

fn fixture(file: &str) -> String {
    std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(file)).unwrap()
}

fn ok<T>(r: Result<T, Vec<Error>>) -> T {
    r.unwrap_or_else(|e| panic!("{}", join_errors(&e)))
}

fn errors<T: std::fmt::Debug>(r: Result<T, Vec<Error>>) -> String {
    join_errors(&r.unwrap_err())
}

fn hex_of(set: &TokenSet, name: &str, mode: &str) -> String {
    match set.by_name(name).unwrap().1.values_by_mode[mode] {
        Value::Literal(Literal::Color(c)) => c.to_hex(),
        ref other => panic!("{other:?}"),
    }
}

/// The user's site (ankit-site `src/styles/global.css`): its theme is a plain `:root` block
/// (Tailwind v4 is imported, but the site defines no `@theme`), inside 600 lines of rules,
/// `@import url(…;…)`, `@source '…/*.{…}'`, `@keyframes` and `@media`.
#[test]
fn ankit_site_theme() {
    let set = ok(from_css(&fixture("ankit-site.css")));
    assert_eq!(set.collections.len(), 1);
    let c = &set.collections[0];
    assert_eq!((c.name.as_str(), c.modes.len(), c.variables.len()), ("Tokens", 1, 19));
    let count = |k: Kind| c.variables.iter().filter(|v| v.kind == k).count();
    assert_eq!((count(Kind::Color), count(Kind::FontFamily)), (15, 4));
    let names: Vec<&str> = c.variables.iter().map(|v| v.name.as_str()).take(6).collect();
    assert_eq!(names, ["font/serif", "font/sans", "font/body", "font/mono", "paper", "dust"]);
    assert_eq!(hex_of(&set, "paper", "Default"), "#FFFFFE");
    assert_eq!(hex_of(&set, "link-rule", "Default"), "#2B2C3452");
    assert_eq!(set.by_name("paper").unwrap().1.description, "background — page base");
    assert_eq!(
        set.by_name("font/mono").unwrap().1.values_by_mode["Default"],
        lit(Literal::FontFamily(
            ["JetBrains Mono", "ui-monospace", "SFMono-Regular", "SF Mono", "Menlo", "Consolas", "monospace"]
                .map(String::from)
                .to_vec()
        ))
    );
    // Names give the site's properties back, so exports write the same variables.
    let css = ok(to_css(&set));
    assert!(css.contains("  --font-serif: \"Instrument Serif\", \"Tiro Devanagari Hindi\", \"Georgia\""));
    assert!(css.contains("  --rule-strong: #EDEDF6;\n"));
    let tw = ok(to_tailwind_v4(&set));
    assert!(tw.starts_with("@theme {\n  --font-serif:"), "{tw}");
}

/// Tailwind v4 `@theme`, `@layer`, a `.dark` class, `[data-theme~=…]`, prefers-color-scheme, and
/// rules that are not tokens.
#[test]
fn modes_from_classes_attributes_and_media() {
    let set = ok(from_css(&fixture("theme-modes.css")));
    let summary: Vec<(String, Vec<String>, String, usize)> = set
        .collections
        .iter()
        .map(|c| {
            (
                c.name.clone(),
                c.modes.iter().map(|m| m.name.clone()).collect(),
                c.default_mode.clone(),
                c.variables.len(),
            )
        })
        .collect();
    let s = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(
        summary,
        [
            ("Tokens".into(), s(&["Default"]), "Default".into(), 11),
            ("Theme".into(), s(&["Default", "dark"]), "Default".into(), 3),
            ("Theme 2".into(), s(&["Default", "compact"]), "Default".into(), 1),
        ]
    );
    // `--color-*: initial`, `.card` and the keyframes are not tokens.
    assert!(set.by_name("card-pad").is_none() && set.by_name("color/*").is_none());
    let kind = |n: &str| set.by_name(n).unwrap_or_else(|| panic!("{n}")).1.kind;
    assert_eq!(kind("color/blue-500"), Kind::Color);
    assert_eq!(kind("font/sans"), Kind::FontFamily);
    assert_eq!(kind("font-weight/semibold"), Kind::FontWeight);
    assert_eq!(kind("text/sm"), Kind::Dimension);
    assert_eq!(kind("shadow/sm"), Kind::Shadow);
    assert_eq!(kind("ease-out-ms"), Kind::Duration);
    assert_eq!(kind("primary"), Kind::Color);
    let bg = set.by_name("background").unwrap().1;
    assert_eq!(bg.values_by_mode["Default"], alias("color/white"));
    assert_eq!(bg.values_by_mode["dark"], alias("color/zinc-900"));
    assert_eq!(bg.description, "page");
    // The dark ring comes from `@media (prefers-color-scheme: dark)`.
    assert_eq!(hex_of(&set, "ring", "dark"), "#3C83F6CC");
}

/// Spacing inside quotes is part of a text, so it tells two modes apart. Elsewhere it is only layout.
#[test]
fn the_default_mode_is_the_one_with_exactly_the_root_text() {
    for (root, first, second) in [("\"Hi\"", "\"Hi \"", "\"Hi\""), ("0 1px  #000", "0 2px #000", "0 1px #000")] {
        let css = format!(
            ":root {{ --a: {root} }}\n[data-theme=first] {{ --a: {first} }}\n[data-theme=second] {{ --a: {second} }}"
        );
        let set = from_css(&css).unwrap();
        let (c, _) = set.by_name("a").unwrap();
        assert_eq!(c.modes.iter().find(|m| m.id == c.default_mode).unwrap().name, "second", "{css}");
    }
}

/// Import reads [`to_css`]'s own default-mode form (`:root, [data-theme~="light"]`), and every
/// exported declaration comes back.
#[test]
fn reads_its_own_css_export() {
    let css = ok(to_css(&fixture_set()));
    let set = ok(from_css(&css));
    let modes: Vec<(Vec<&str>, &str)> = set
        .collections
        .iter()
        .map(|c| (c.modes.iter().map(|m| m.name.as_str()).collect(), c.default_mode.as_str()))
        .collect();
    assert_eq!(
        modes,
        [(vec!["Default"], "Default"), (vec!["light", "dark"], "light"), (vec!["compact", "comfortable"], "compact")]
    );
    assert_eq!(ok(to_css(&set)), css);
    // Tailwind v4 output (`@theme`, then `:root`, then the mode blocks) reads back to the same
    // declarations; variables come back in `@theme`-first order, so the text is the same once
    // sorted, and identical from the second round on.
    let tw = ok(to_tailwind_v4(&fixture_set()));
    let once = ok(to_tailwind_v4(&ok(from_css(&tw))));
    let sorted = |s: &str| {
        let mut lines: Vec<&str> = s.lines().collect();
        lines.sort();
        lines.join("\n")
    };
    assert_eq!(sorted(&once), sorted(&tw));
    assert_eq!(ok(to_tailwind_v4(&ok(from_css(&once)))), once);
}

fn fixture_set() -> TokenSet {
    common::fixture()
}

#[test]
fn a_default_mode_is_added_when_no_mode_matches_the_root() {
    let set = ok(from_css(":root { --bg: #fff; --fg: #000 }\n.light { --bg: #fff }\n.dark { --bg: #000; --fg: #fff }"));
    let c = &set.collections[0];
    // --bg is the root's value in .light, so light is its default; --fg has none, so Default.
    assert_eq!(c.modes.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["light", "dark"]);
    assert_eq!(c.variables.len(), 1);
    let c = &set.collections[1];
    assert_eq!(c.modes.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Default", "dark"]);
    assert_eq!(c.variables[0].name, "fg");
}

#[test]
fn names_that_kebab_differently_keep_their_property_as_code_syntax() {
    let set = ok(from_css(":root { --Brand_X: #fff; --text-xl--line-height: 1.4; --color-a: var(--Brand_X) }"));
    let v = set.by_name("Brand_X").unwrap().1;
    assert_eq!(v.code_syntax.get(&Platform::Web).map(String::as_str), Some("--Brand_X"));
    assert_eq!(set.by_name("color/a").unwrap().1.values_by_mode["Default"], alias("Brand_X"));
    let css = ok(to_css(&set));
    assert_eq!(
        css,
        ":root {\n  --Brand_X: #FFFFFF;\n  --text-xl--line-height: 1.4;\n  --color-a: var(--Brand_X);\n}\n"
    );
}

#[test]
fn single_strings_next_to_font_lists_are_font_families() {
    let set = ok(from_css(":root { --a: \"Inter\"; --b: var(--a) }\n.x { --b: \"Geist\", sans-serif }"));
    assert_eq!(set.by_name("a").unwrap().1.kind, Kind::FontFamily);
    assert_eq!(set.by_name("b").unwrap().1.kind, Kind::FontFamily);
}

#[test]
fn css_errors_are_one_line_each_and_name_the_property() {
    let cases: &[(&str, &str)] = &[
        (
            ":root {\n  --a: 2em;\n}",
            "--a (line 2): unsupported unit \"em\" in \"2em\" (lengths are px or rem, durations ms or s, numbers unitless)",
        ),
        (
            ":root {\n  --a: calc(1px + 2px);\n}",
            "--a (line 2): unsupported value \"calc(1px + 2px)\": expected a color (#hex, rgb(), hsl(), oklch()), a \
             length (px, rem), a duration (ms, s), a number, true or false, a quoted string, a font family list, a \
             box-shadow, or var(--name)",
        ),
        (":root { --a: var(--missing) }", "--a (line 1): alias to unknown variable \"--missing\""),
        (
            ":root { --a: var(--b, red) }",
            "--a (line 1): var() fallbacks are not supported in \"var(--b, red)\"; use var(--name)",
        ),
        (
            ":root { --a: 1px }\n[data-theme=dark] {\n  --b: 2px;\n}",
            "--b (line 3): set for mode \"dark\" but not on :root or in @theme; a token needs a value outside every mode too",
        ),
        (
            ":root { --a: 1px }\n[data-theme=dark] { --a: #000 }",
            "--a (line 2, mode dark): expected dimension, found color (\"#000\")",
        ),
        (
            "@media (min-width: 640px) {\n  :root { --a: 1px }\n}",
            "line 2: theme variables inside \"@media (min-width: 640px)\" are not imported (only @theme, @layer and \
             @media (prefers-color-scheme) are); move them out or remove them",
        ),
        (
            ":root, .card p { --a: 1px }",
            "line 1: the selector \":root, .card p\" mixes theme selectors (:root, [data-theme=…], a mode class) with \
             others; give the tokens a rule of their own",
        ),
        (
            ":root { --a: var(--b); --b: var(--a) }",
            "--a (line 1): its var() chain never reaches a value (an alias cycle?)\n--b (line 1): its var() chain never reaches a value (an alias cycle?)",
        ),
        (":root {\n --a: 1px;", "line 1: this block is never closed (missing '}')"),
        (
            "@theme { --spacing-0.5: 2px }",
            "invalid name \"spacing/0.5\": \"0.5\" contains '.'\nspacing/0.5: invalid web code syntax \"--spacing-0.5\": \
             expected a custom property like --color-bg",
        ),
    ];
    for (css, expected) in cases {
        assert_eq!(errors(from_css(css)), *expected, "for {css:?}");
    }
}

#[test]
fn figma_fixture_imports() {
    let set = ok(from_figma_variables(&fixture("figma-variables.json")));
    let prim = &set.collections[0];
    assert_eq!(
        (prim.id.as_str(), prim.name.as_str(), prim.default_mode.as_str()),
        ("VariableCollectionId:1:2", "Primitives", "1:0")
    );
    // `variableIds` order, not the order of the `variables` object.
    assert_eq!(
        prim.variables.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(),
        ["color/white", "color/gray/900", "space/4"]
    );
    let (_, space) = set.by_name("space/4").unwrap();
    assert_eq!(space.kind, Kind::Number);
    assert_eq!(space.scopes.as_deref(), Some(&["GAP".to_string(), "WIDTH_HEIGHT".to_string()][..]));
    assert_eq!(space.code_syntax[&Platform::Web], "var(--space-4)");
    let (_, white) = set.by_name("color/white").unwrap();
    assert_eq!(white.scopes, None, "ALL_SCOPES reads as unsaid: no restriction");
    let (theme, bg) = set.by_name("bg/surface").unwrap();
    assert_eq!(theme.modes.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["Light", "Dark"]);
    assert_eq!(bg.values_by_mode["2:1"], alias("VariableID:1:3"));
    assert_eq!(bg.code_syntax[&Platform::Ios], "Color.bgSurface");
    assert_eq!(hex_of(&set, "overlay", "2:1"), "#000000B3");
    let dark: ModeSelection = [(theme.id.clone(), "2:1".to_string())].into();
    assert_eq!(set.resolver().resolve(&bg.id, &dark).unwrap(), Literal::Color(Color::from_hex("#1E1E1E").unwrap()));
    // The meta object alone imports too.
    let json = fixture("figma-variables.json");
    let meta = &json[json.find("\"meta\"").unwrap() + 7..json.rfind('}').unwrap()];
    assert_eq!(ok(from_figma_variables(meta.trim_start_matches([':', ' ']))), set);
}

#[test]
fn figma_import_reports_invalid_sets() {
    let text = r#"{"variableCollections": {"C": {"id": "C", "name": "C", "modes": [{"modeId": "m", "name": "M"}], "defaultModeId": "m"}},
        "variables": {"V": {"id": "V", "name": "a.b", "variableCollectionId": "C", "resolvedType": "COLOR",
        "valuesByMode": {"m": {"type": "VARIABLE_ALIAS", "id": "VariableID:remote"}}}}}"#;
    assert_eq!(
        errors(from_figma_variables(text)),
        "invalid name \"a.b\": \"a.b\" contains '.'\na.b: alias to unknown variable \"VariableID:remote\""
    );
}

#[test]
fn a_unitless_zero_is_a_length_beside_lengths() {
    let set = ok(from_css(":root { --gap: 0; --ratio: 0 }\n.dark { --gap: 2rem; --ratio: 1.5 }"));
    let (_, gap) = set.by_name("gap").unwrap();
    assert_eq!(gap.kind, Kind::Dimension);
    let rem = |value| Value::Literal(Literal::Dimension(Dimension { value, unit: DimensionUnit::Rem }));
    let modes: Vec<&Value> = gap.values_by_mode.values().collect();
    assert!(modes.contains(&&rem(0.0)) && modes.contains(&&rem(2.0)), "{modes:?}");
    // Beside numbers, 0 stays a number.
    assert_eq!(set.by_name("ratio").unwrap().1.kind, Kind::Number);
}

#[test]
fn a_name_two_collections_share_is_two_variables() {
    // Figma allows the same variable name in different collections (a Light and a Dark "bg"
    // collection, a library's next to the file's own); names are unique per collection only.
    let a = var("1:1", "color/bg", Kind::Color, &[("1:0", hex("#FFFFFF"))]);
    let b = var("2:1", "color/bg", Kind::Color, &[("2:0", hex("#111111"))]);
    let only = var("2:2", "color/ink", Kind::Color, &[("2:0", hex("#222222"))]);
    let set = TokenSet {
        collections: vec![
            collection("c1", "Site", &[("1:0", "Value")], vec![a]),
            collection("c2", "App", &[("2:0", "Value")], vec![b, only]),
        ],
    };
    assert_eq!(set.validate(), Ok(()));
    // Platform names take the collection only where the name is shared.
    let css = ok(to_css(&set));
    assert!(css.contains("--site-color-bg: #FFFFFF") && css.contains("--app-color-bg: #111111"), "{css}");
    assert!(css.contains("--color-ink: #222222"), "{css}");
    let swift = ok(to_swiftui(&set, &ModeSelection::new()));
    assert!(swift.contains("siteColorBg") && swift.contains("appColorBg") && swift.contains("colorInk"), "{swift}");
    let kotlin = ok(to_compose(&set, &ModeSelection::new(), "T"));
    assert!(kotlin.contains("siteColorBg") && kotlin.contains("appColorBg"), "{kotlin}");
    // One DTCG file has one place per path: it says so instead of merging them.
    assert!(errors(to_dtcg(&set)).contains("color/bg (Site, App)"), "{}", errors(to_dtcg(&set)));
    // Within one collection a name is still unique.
    let mut dup = set.clone();
    dup.collections[1].variables[1].name = "color/bg".into();
    assert!(errors(dup.validate()).contains("duplicate variable name \"color/bg\""));
}
