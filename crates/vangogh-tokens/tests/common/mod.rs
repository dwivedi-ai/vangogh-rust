//! A token set covering every kind, alias form and mode setup docs/08 lists: primitives →
//! semantic tokens (light/dark), a density collection, composites with aliased fields, a name
//! that is also a group (`color/bg` + `color/bg/hover`), code syntax, scopes and descriptions.
#![allow(dead_code)]

use std::collections::BTreeMap;

use vangogh_tokens::*;

pub fn lit(l: Literal) -> Value {
    Value::Literal(l)
}

pub fn alias(id: &str) -> Value {
    Value::Alias(id.into())
}

pub fn hex(s: &str) -> Value {
    lit(Literal::Color(Color::from_hex(s).unwrap()))
}

pub fn px(v: f64) -> Value {
    lit(Literal::Dimension(Dimension::px(v)))
}

pub fn var(id: &str, name: &str, kind: Kind, values: &[(&str, Value)]) -> Variable {
    Variable {
        id: id.into(),
        name: name.into(),
        kind,
        values_by_mode: values.iter().map(|(m, v)| (m.to_string(), v.clone())).collect(),
        scopes: None,
        code_syntax: BTreeMap::new(),
        description: String::new(),
    }
}

pub fn collection(id: &str, name: &str, modes: &[(&str, &str)], variables: Vec<Variable>) -> Collection {
    Collection {
        id: id.into(),
        name: name.into(),
        modes: modes.iter().map(|(id, name)| Mode { id: id.to_string(), name: name.to_string() }).collect(),
        default_mode: modes[0].0.into(),
        variables,
    }
}

pub fn fixture() -> TokenSet {
    let p = |v: Value| [("1:0", v)];
    let mut blue = var("1:1", "color/blue/500", Kind::Color, &p(hex("#1473E6")));
    blue.description = "Brand blue. \"Primary\" in marketing.".into();
    let mut space = var("1:6", "spacing/4", Kind::Dimension, &p(px(16.0)));
    space.scopes = Some(vec!["gap".into(), "padding".into()]);
    let primitives = collection(
        "c:prim",
        "Primitives",
        &[("1:0", "Value")],
        vec![
            blue,
            var("1:2", "color/blue/300", Kind::Color, &p(hex("#6AA6F0"))),
            var("1:3", "color/gray/900", Kind::Color, &p(hex("#1E1E1E"))),
            var("1:4", "color/white", Kind::Color, &p(hex("#FFFFFF"))),
            var("1:5", "color/black/a50", Kind::Color, &p(hex("#00000080"))),
            space,
            var("1:7", "spacing/2", Kind::Dimension, &p(px(8.0))),
            var(
                "1:8",
                "radius/md",
                Kind::Dimension,
                &p(lit(Literal::Dimension(Dimension { value: 0.375, unit: DimensionUnit::Rem }))),
            ),
            var(
                "1:9",
                "font/sans",
                Kind::FontFamily,
                &p(lit(Literal::FontFamily(vec!["Geist".into(), "Inter Variable".into(), "sans-serif".into()]))),
            ),
            var("1:10", "font-weight/bold", Kind::FontWeight, &p(lit(Literal::FontWeight(700.0)))),
            var("1:11", "text/body", Kind::Dimension, &p(px(14.0))),
            var(
                "1:12",
                "duration/fast",
                Kind::Duration,
                &p(lit(Literal::Duration(Duration { value: 150.0, unit: DurationUnit::Ms }))),
            ),
            var("1:13", "opacity/disabled", Kind::Number, &p(lit(Literal::Number(0.4)))),
            var(
                "1:14",
                "shadow/md",
                Kind::Shadow,
                &p(lit(Literal::Shadow(vec![
                    Shadow {
                        color: alias("1:5"),
                        offset_x: px(0.0),
                        offset_y: px(2.0),
                        blur: px(8.0),
                        spread: px(0.0),
                        inset: false,
                    },
                    Shadow {
                        color: hex("#0000001A"),
                        offset_x: px(0.0),
                        offset_y: px(1.0),
                        blur: px(1.0),
                        spread: px(-1.0),
                        inset: true,
                    },
                ]))),
            ),
            var(
                "1:15",
                "type/body",
                Kind::Typography,
                &p(lit(Literal::Typography(Box::new(Typography {
                    font_family: alias("1:9"),
                    font_size: alias("1:11"),
                    font_weight: lit(Literal::FontWeight(400.0)),
                    letter_spacing: px(-0.1),
                    line_height: lit(Literal::Number(1.5)),
                })))),
            ),
        ],
    );

    let lm = |light: Value, dark: Value| [("2:0", light), ("2:1", dark)];
    let mut primary = var("2:2", "color/action/primary", Kind::Color, &lm(alias("1:1"), alias("1:2")));
    primary.scopes = Some(vec!["fill".into()]);
    primary.code_syntax.insert(Platform::Web, "--brand-primary".into());
    primary.code_syntax.insert(Platform::Ios, "Color.brandPrimary".into());
    primary.code_syntax.insert(Platform::Android, "brandPrimary".into());
    let theme = collection(
        "c:theme",
        "Theme",
        &[("2:0", "Light"), ("2:1", "Dark")],
        vec![
            var("2:3", "color/bg", Kind::Color, &lm(alias("1:4"), alias("1:3"))),
            var("2:4", "color/bg/hover", Kind::Color, &lm(hex("#F5F5F5"), hex("#2C2C2C"))),
            primary,
            var("2:5", "color/text", Kind::Color, &lm(alias("1:3"), alias("1:4"))),
            var(
                "2:6",
                "shadow/card",
                Kind::Shadow,
                &lm(
                    alias("1:14"),
                    lit(Literal::Shadow(vec![Shadow {
                        color: hex("#000000"),
                        offset_x: px(0.0),
                        offset_y: px(0.0),
                        blur: px(0.0),
                        spread: px(1.0),
                        inset: false,
                    }])),
                ),
            ),
            var("2:7", "type/heading", Kind::Typography, &lm(alias("1:15"), alias("1:15"))),
        ],
    );

    let dm = |compact: Value, comfortable: Value| [("3:0", compact), ("3:1", comfortable)];
    let density = collection(
        "c:density",
        "Density",
        &[("3:0", "Compact"), ("3:1", "Comfortable")],
        vec![
            var("3:2", "spacing/gap", Kind::Dimension, &dm(alias("1:7"), alias("1:6"))),
            var(
                "3:3",
                "label/greeting",
                Kind::String,
                &dm(lit(Literal::String("Hi".into())), lit(Literal::String("Hello, \"friend\"".into()))),
            ),
            var(
                "3:4",
                "feature/show-avatars",
                Kind::Boolean,
                &dm(lit(Literal::Boolean(false)), lit(Literal::Boolean(true))),
            ),
            var("3:5", "leading/tight", Kind::Number, &dm(lit(Literal::Number(1.2)), lit(Literal::Number(1.4)))),
        ],
    );
    TokenSet { collections: vec![primitives, theme, density] }
}
