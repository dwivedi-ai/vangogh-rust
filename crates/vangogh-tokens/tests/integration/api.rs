//! Import of foreign DTCG files, file-per-mode import, validation messages and resolution.

use crate::common;

use common::*;
use vangogh_tokens::*;

fn import(json: &str) -> TokenSet {
    from_dtcg(json).unwrap_or_else(|e| panic!("{}", join_errors(&e)))
}

fn errors(json: &str) -> Vec<String> {
    from_dtcg(json).expect_err("expected errors").iter().map(|e| e.to_string()).collect()
}

fn literal(set: &TokenSet, name: &str, modes: &ModeSelection) -> Literal {
    let id = &set.by_name(name).unwrap_or_else(|| panic!("no {name}")).1.id;
    set.resolver().resolve(id, modes).unwrap()
}

#[test]
fn foreign_file_with_mode_extension_legacy_values_and_inferred_types() {
    let set = import(
        r##"{
          "color": {
            "$type": "color",
            "$description": "group descriptions are ignored",
            "blue": { "$value": "#1473e6" },
            "bg": {
              "$value": "#ffffff",
              "$extensions": { "mode": { "light": "#ffffff", "dark": "{color.blue}" }, "org.example": { "x": 1 } }
            },
            "glass": { "$value": "#ffffff80", "$deprecated": true }
          },
          "link": { "$value": "{color.blue}" },
          "space": { "$type": "dimension", "sm": { "$value": "8px" }, "lg": { "$value": "1.5rem" } },
          "weight": { "$type": "fontWeight", "bold": { "$value": "bold" } },
          "motion": { "$type": "duration", "fast": { "$value": "200ms" }, "slow": { "$value": "0.5s" } },
          "font": { "$type": "fontFamily", "mono": { "$value": "Geist Mono" } },
          "card": { "$type": "shadow", "$value": [{ "color": "{color.glass}", "offsetX": "0px", "offsetY": "1px", "blur": "2px", "spread": "0px" }] }
        }"##,
    );
    assert_eq!(set.collections.len(), 1);
    let c = &set.collections[0];
    assert_eq!((c.id.as_str(), c.name.as_str(), c.default_mode.as_str()), ("Tokens", "Tokens", "light"));
    assert_eq!(c.modes.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["light", "dark"]);
    let names: Vec<&str> = c.variables.iter().map(|v| v.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "color/blue",
            "color/bg",
            "color/glass",
            "link",
            "space/sm",
            "space/lg",
            "weight/bold",
            "motion/fast",
            "motion/slow",
            "font/mono",
            "card"
        ]
    );
    // Ids default to names; an untyped alias takes its target's type.
    let (_, link) = set.by_name("link").unwrap();
    assert_eq!((link.id.as_str(), link.kind), ("link", Kind::Color));
    let dark: ModeSelection = [("Tokens".to_string(), "dark".to_string())].into();
    let light = ModeSelection::new();
    let blue = Literal::Color(Color::from_hex("#1473E6").unwrap());
    assert_eq!(literal(&set, "color/bg", &dark), blue);
    assert_eq!(literal(&set, "color/bg", &light), Literal::Color(Color::from_hex("#FFFFFF").unwrap()));
    // A token without a mode entry uses $value in every mode.
    assert_eq!(literal(&set, "color/blue", &dark), blue);
    assert_eq!(
        literal(&set, "space/lg", &light),
        Literal::Dimension(Dimension { value: 1.5, unit: DimensionUnit::Rem })
    );
    assert_eq!(literal(&set, "weight/bold", &light), Literal::FontWeight(700.0));
    assert_eq!(
        literal(&set, "motion/fast", &light),
        Literal::Duration(Duration { value: 200.0, unit: DurationUnit::Ms })
    );
    assert_eq!(literal(&set, "motion/slow", &light), Literal::Duration(Duration { value: 0.5, unit: DurationUnit::S }));
    assert_eq!(literal(&set, "font/mono", &light), Literal::FontFamily(vec!["Geist Mono".into()]));
    let Literal::Shadow(card) = literal(&set, "card", &light) else { panic!() };
    assert_eq!(card[0].color, lit(Literal::Color(Color::from_hex("#FFFFFF80").unwrap())));
    // And it exports in the 2025.10 forms, then re-imports unchanged.
    let out = to_dtcg(&set).unwrap();
    assert!(out.contains("\"unit\": \"rem\"") && out.contains("\"alpha\": 0.5019608"));
    assert_eq!(import(&out), set);
}

#[test]
fn root_tokens_and_their_aliases() {
    let set = import(
        r##"{ "color": { "$type": "color",
              "accent": { "$root": { "$value": "#ff0000" }, "hover": { "$value": "{color.accent.$root}" } },
              "link": { "$value": "{color.accent}" } } }"##,
    );
    let names: Vec<&str> = set.variables().map(|(_, v)| v.name.as_str()).collect();
    assert_eq!(names, ["color/accent", "color/accent/hover", "color/link"]);
    let red = Literal::Color(Color::rgba(1.0, 0.0, 0.0, 1.0));
    assert_eq!(literal(&set, "color/accent/hover", &ModeSelection::new()), red);
    assert_eq!(literal(&set, "color/link", &ModeSelection::new()), red);
    let out = to_dtcg(&set).unwrap();
    assert!(out.contains("\"$value\": \"{color.accent.$root}\""), "{out}");
}

#[test]
fn file_per_mode_import() {
    let primitives =
        r##"{ "blue": { "$type": "color", "500": { "$value": "#1473E6" }, "300": { "$value": "#6AA6F0" } } }"##;
    let light = r#"{ "action": { "$type": "color", "primary": { "$value": "{blue.500}" } }, "radius": { "$type": "number", "$value": 4 } }"#;
    let dark = r#"{ "action": { "$type": "color", "primary": { "$value": "{blue.300}" } }, "radius": { "$type": "number", "$value": 6 } }"#;
    let set = from_dtcg_files(&[
        DtcgFile { collection: "Primitives", mode: "Value", json: primitives },
        DtcgFile { collection: "Theme", mode: "Light", json: light },
        DtcgFile { collection: "Theme", mode: "Dark", json: dark },
    ])
    .unwrap_or_else(|e| panic!("{}", join_errors(&e)));
    let theme = &set.collections[1];
    assert_eq!((theme.id.as_str(), theme.default_mode.as_str()), ("Theme", "Light"));
    assert_eq!(theme.modes.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["Light", "Dark"]);
    let dark_sel: ModeSelection = [("Theme".to_string(), "Dark".to_string())].into();
    assert_eq!(literal(&set, "action/primary", &dark_sel), Literal::Color(Color::from_hex("#6AA6F0").unwrap()));
    assert_eq!(literal(&set, "radius", &dark_sel), Literal::Number(6.0));
    assert_eq!(literal(&set, "radius", &ModeSelection::new()), Literal::Number(4.0));

    // A token missing from one mode's file, a type that differs between files, two files for one mode.
    let partial = r#"{ "action": { "$type": "color", "primary": { "$value": "{blue.300}" } } }"#;
    let retyped = r#"{ "action": { "$type": "color", "primary": { "$value": "{blue.300}" } }, "radius": { "$type": "dimension", "$value": "6px" } }"#;
    let msgs =
        |files: &[DtcgFile]| from_dtcg_files(files).unwrap_err().iter().map(|e| e.to_string()).collect::<Vec<_>>();
    let p = DtcgFile { collection: "Primitives", mode: "Value", json: primitives };
    let l = DtcgFile { collection: "Theme", mode: "Light", json: light };
    assert_eq!(
        msgs(&[p, l, DtcgFile { collection: "Theme", mode: "Dark", json: partial }]),
        ["radius: no value for mode \"Dark\""]
    );
    assert_eq!(
        msgs(&[p, l, DtcgFile { collection: "Theme", mode: "Dark", json: retyped }]),
        ["Theme (Dark) radius: expected number, found dimension"]
    );
    assert_eq!(msgs(&[p, l, l]), ["collection \"Theme\": two files for mode \"Light\""]);
}

#[test]
fn malformed_input_is_reported_precisely() {
    assert_eq!(errors("[1]"), ["(root): expected an object, found an array"]);
    assert!(errors("{").first().unwrap().starts_with("(root): invalid JSON: EOF"));
    assert_eq!(
        errors(r##"{ "a": { "$type": "cubicBezier", "$value": [0, 0, 1, 1] }, "b": { "$value": 1 } }"##),
        [
            "a.$type: unsupported $type \"cubicBezier\" (supported: color, dimension, number, string, boolean, fontFamily, fontWeight, duration, shadow, typography)",
            "b: no $type (on the token or a parent group), and $value is not an alias of a typed token",
        ]
    );
    assert_eq!(
        errors(
            r##"{ "c": { "$type": "color", "a.b": { "$value": "#fff" }, "x/y": { "$value": "#fff" }, "$extends": "{z}" } }"##
        ),
        [
            "c.a.b: invalid name \"a.b\": \"a.b\" contains '.'",
            "c.x/y: invalid name \"x/y\": it contains '/', vanGogh's group separator",
            "c.$extends: unsupported group property $extends",
        ]
    );
    let bad_values = r##"{
      "c": { "$type": "color", "$value": { "colorSpace": "display-p3", "components": [1, 0, 0] } },
      "d": { "$type": "dimension", "$value": "12pt" },
      "w": { "$type": "fontWeight", "$value": "chunky" },
      "t": { "$type": "typography", "$value": { "fontFamily": "Geist", "fontSize": "{nope}" } },
      "r": { "$type": "color", "$value": { "$ref": "#/c/$value" } },
      "s": { "$type": "string", "$value": 3 }
    }"##;
    assert_eq!(
        errors(bad_values),
        [
            "c.$value: unsupported colorSpace \"display-p3\" (only \"srgb\")",
            "d.$value: expected {\"value\", \"unit\": \"px\"|\"rem\"} for a dimension token, found \"12pt\"",
            "w.$value: unknown font weight \"chunky\" (use 1–1000 or a DTCG weight name like \"bold\")",
            "t.$value.fontSize: alias to unknown variable \"{nope}\"",
            "r.$value: $ref (JSON Pointer) aliases are not supported; use \"{group.token}\"",
            "s.$value: expected a string for a string token, found 3",
        ]
    );
}

#[test]
fn validation_errors() {
    // Type mismatches through aliases and composite fields, cycles, missing and unknown modes,
    // bad names and code syntax, value ranges.
    let modes = [("m:l", "Light"), ("m:d", "Dark")];
    let two = |a: Value, b: Value| [("m:l", a), ("m:d", b)];
    let mut bad_syntax = var("v:8", "color/ok", Kind::Color, &two(hex("#000"), hex("#000")));
    bad_syntax.code_syntax.insert(Platform::Web, "color-ok".into());
    bad_syntax.code_syntax.insert(Platform::Ios, "Color.9lives".into());
    let set = TokenSet {
        collections: vec![collection(
            "c",
            "Theme",
            &modes,
            vec![
                var("v:1", "space/md", Kind::Dimension, &two(px(8.0), px(12.0))),
                var("v:2", "color/a", Kind::Color, &two(alias("v:1"), hex("#fff"))),
                var("v:3", "color/b", Kind::Color, &two(alias("v:4"), hex("#fff"))),
                var("v:4", "color/c", Kind::Color, &two(alias("v:3"), alias("v:3"))),
                var("v:5", "color/d", Kind::Color, &[("m:l", hex("#fff"))]),
                var(
                    "v:6",
                    "color/.e",
                    Kind::Color,
                    &two(lit(Literal::Color(Color::rgba(1.5, 0.0, 0.0, 1.0))), alias("v:99")),
                ),
                var(
                    "v:7",
                    "type/x",
                    Kind::Typography,
                    &two(
                        lit(Literal::Typography(Box::new(Typography {
                            font_family: lit(Literal::FontFamily(vec![])),
                            font_size: alias("v:2"),
                            font_weight: lit(Literal::FontWeight(0.0)),
                            letter_spacing: px(0.0),
                            line_height: lit(Literal::Number(f64::NAN)),
                        }))),
                        lit(Literal::Number(1.0)),
                    ),
                ),
                bad_syntax,
                var("v:2", "color/a", Kind::Color, &[("m:l", hex("#fff")), ("m:d", hex("#fff")), ("m:x", hex("#fff"))]),
            ],
        )],
    };
    let msgs: Vec<String> = set.validate().unwrap_err().iter().map(|e| e.to_string()).collect();
    assert_eq!(
        msgs,
        [
            "color/a (Light): expected color, found an alias of space/md (dimension)",
            "color/d: no value for mode \"Dark\"",
            "invalid name \"color/.e\": \".e\" contains '.'",
            "color/.e (Light): color channel r = 1.5 is outside 0–1",
            "color/.e (Dark): alias to unknown variable \"v:99\"",
            "type/x (Light) fontFamily: font family list is empty",
            "type/x (Light) fontSize: expected dimension, found an alias of color/a (color)",
            "type/x (Light) fontWeight: font weight 0 is outside 1–1000",
            "type/x (Light) lineHeight: number NaN is not finite",
            "type/x (Dark): expected typography, found number",
            "color/ok: invalid web code syntax \"color-ok\": expected a custom property like --color-bg",
            "color/ok: invalid ios code syntax \"Color.9lives\": its last '.' segment must be an identifier",
            "duplicate variable id \"v:2\"",
            "duplicate variable name \"color/a\"",
            "color/a: value for unknown mode id \"m:x\"",
            "alias cycle: color/b (Light) → color/c (Light) → color/b (Light)",
        ]
    );
}

#[test]
fn cycles_follow_mode_context() {
    // Within a collection, a(Light) → b and b(Dark) → a never loop: aliases keep the mode.
    let two = |a: Value, b: Value| [("l", a), ("d", b)];
    let ok = TokenSet {
        collections: vec![collection(
            "c",
            "C",
            &[("l", "Light"), ("d", "Dark")],
            vec![
                var("a", "a", Kind::Color, &two(alias("b"), hex("#000"))),
                var("b", "b", Kind::Color, &two(hex("#fff"), alias("a"))),
            ],
        )],
    };
    assert_eq!(ok.validate(), Ok(()));
    // Across collections the target's mode is independent, so the same shape is a cycle when
    // Light and Dark are picked together.
    let cross = TokenSet {
        collections: vec![
            collection(
                "c1",
                "C1",
                &[("l", "Light"), ("d", "Dark")],
                vec![var("a", "a", Kind::Color, &two(alias("b"), hex("#000")))],
            ),
            collection(
                "c2",
                "C2",
                &[("l", "Light"), ("d", "Dark")],
                vec![var("b", "b", Kind::Color, &two(hex("#fff"), alias("a")))],
            ),
        ],
    };
    let msgs: Vec<String> = cross.validate().unwrap_err().iter().map(|e| e.to_string()).collect();
    assert_eq!(msgs, ["alias cycle: a (Light) → b (Dark) → a (Light)"]);
}

#[test]
fn resolution_uses_the_target_collections_mode() {
    let set = fixture();
    let sel = |pairs: &[(&str, &str)]| -> ModeSelection {
        pairs.iter().map(|(c, m)| (c.to_string(), m.to_string())).collect()
    };
    let gap = |modes: &ModeSelection| literal(&set, "spacing/gap", modes);
    assert_eq!(gap(&sel(&[])), Literal::Dimension(Dimension::px(8.0)));
    assert_eq!(gap(&sel(&[("c:density", "3:1")])), Literal::Dimension(Dimension::px(16.0)));
    // Composite fields resolve too.
    let Literal::Typography(t) = literal(&set, "type/heading", &sel(&[("c:theme", "2:1")])) else { panic!() };
    assert_eq!(t.font_size, px(14.0));
    assert_eq!(
        t.font_family,
        lit(Literal::FontFamily(vec!["Geist".into(), "Inter Variable".into(), "sans-serif".into()]))
    );
    // Unknown selections are errors in native exports.
    let msgs: Vec<String> =
        to_swiftui(&set, &sel(&[("c:theme", "nope"), ("x", "y")])).unwrap_err().iter().map(|e| e.to_string()).collect();
    assert_eq!(msgs, ["collection \"Theme\": no mode has id \"nope\"", "collection \"x\": no collection has this id"]);
}

#[test]
fn platform_name_clashes_are_errors() {
    let one = |v: Value| [("m", v)];
    let set = TokenSet {
        collections: vec![collection(
            "c",
            "C",
            &[("m", "Mode")],
            vec![
                var("1", "color/bg", Kind::Color, &one(hex("#000"))),
                var("2", "color-bg", Kind::Color, &one(hex("#fff"))),
            ],
        )],
    };
    assert_eq!(to_dtcg(&set).map(|_| ()), Ok(()), "valid DTCG names");
    let err = |r: Result<String, Vec<Error>>| r.unwrap_err()[0].to_string();
    assert_eq!(err(to_css(&set)), "CSS name --color-bg is used by both color/bg and color-bg");
    assert_eq!(
        err(to_compose(&set, &ModeSelection::new(), "T")),
        "Kotlin name colorBg is used by both color/bg and color-bg"
    );
    let modes = TokenSet {
        collections: vec![collection(
            "c",
            "C",
            &[("a", "Dark mode"), ("b", "dark-mode")],
            vec![var("1", "x", Kind::Number, &[("a", lit(Literal::Number(1.0))), ("b", lit(Literal::Number(2.0)))])],
        )],
    };
    assert_eq!(err(to_tailwind_v4(&modes)), "CSS mode name dark-mode is used by both Dark mode and dark-mode");
}

#[test]
fn hex_rule() {
    // 6 digits when the alpha byte is 255, else 8; parse reads bytes / 255.
    assert_eq!(Color::rgba(0.0, 0.0, 0.0, 0.999).to_hex(), "#000000");
    assert_eq!(Color::rgba(0.0, 0.0, 0.0, 0.99).to_hex(), "#000000FC");
    assert_eq!(Color::rgba(1.2, -0.1, 0.5, 1.0).to_hex(), "#FF0080");
    assert_eq!(Color::from_hex("#1473e6"), Some(Color::rgba(20.0 / 255.0, 115.0 / 255.0, 230.0 / 255.0, 1.0)));
    assert_eq!(Color::from_hex("#f008").unwrap().to_hex(), "#FF000088");
    assert_eq!(Color::from_hex("1473E6"), None);
    assert_eq!(Color::from_hex("#12345"), None);
    assert_eq!(Color::from_hex("#+1+2+3"), None);
}

#[test]
fn unsaid_scopes_differ_from_empty_scopes() {
    // Unsaid = every scope (Figma's default); `[]` = offered nowhere. Both survive DTCG and Figma
    // REST round trips, and the DTCG reader tells them apart.
    let mut every = var("1:1", "color/every", Kind::Color, &[("1:0", hex("#1473E6"))]);
    every.scopes = None;
    let mut none = var("1:2", "color/none", Kind::Color, &[("1:0", hex("#FFFFFF"))]);
    none.scopes = Some(vec![]);
    let set = TokenSet { collections: vec![collection("c:1", "Colors", &[("1:0", "Value")], vec![every, none])] };
    let names = ("color/every", "color/none");
    let back = from_dtcg(&to_dtcg(&set).unwrap()).unwrap();
    assert_eq!(back.by_name(names.0).unwrap().1.scopes, None);
    assert_eq!(back.by_name(names.1).unwrap().1.scopes, Some(vec![]));
    let json =
        |ext: &str| format!(r#"{{"a": {{"$type": "number", "$value": 1, "$extensions": {{"vangogh": {{{ext}}}}}}}}}"#);
    assert_eq!(import(&json("")).by_name("a").unwrap().1.scopes, None);
    assert_eq!(import(&json(r#""scopes": []"#)).by_name("a").unwrap().1.scopes, Some(vec![]));
    assert_eq!(import(&json(r#""scopes": ["GAP"]"#)).by_name("a").unwrap().1.scopes, Some(vec!["GAP".into()]));
}
