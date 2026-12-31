//! Rich-text editing rules shared with the web mirror (`apps/web/src/editor/doc/richText.ts`):
//! both run `tests/fixtures/rich-text.json`. `BLESS=1` rewrites the expected results.

use proptest::prelude::*;
use serde::{Deserialize, Serialize};
use vangogh_schema::{ListKind, TextData, TextStyle, text::len16};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "op", rename_all = "camelCase")]
enum EditOp {
    Replace {
        start: usize,
        end: usize,
        insert: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        style: Option<TextStyle>,
    },
    Style {
        start: usize,
        end: usize,
        style: TextStyle,
    },
    List {
        start: usize,
        end: usize,
        list: Option<ListKind>,
        #[serde(default)]
        indent: u8,
    },
    SetCharacters {
        characters: String,
    },
    ClearFields {
        fields: TextStyle,
    },
}

#[derive(Serialize, Deserialize)]
struct Case {
    name: String,
    text: TextData,
    ops: Vec<EditOp>,
    expect: TextData,
    /// Resolved lengths of single characters of the result (units: px or % of each run's size).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    resolved: Vec<Resolved>,
}

/// What the renderers see at character `at`: letter spacing in px, line height in px (`None` = Auto).
#[derive(Serialize, Deserialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Resolved {
    at: usize,
    letter_spacing: f64,
    line_height: Option<f64>,
}

fn resolved_at(t: &TextData, at: usize) -> Resolved {
    let r = t.resolve(t.run_at(at));
    Resolved { at, letter_spacing: r.letter_spacing, line_height: t.line_height_px(r.font_size) }
}

fn apply(t: &mut TextData, op: &EditOp) -> Result<(), String> {
    match op {
        EditOp::Replace { start, end, insert, style } => t.replace(*start, *end, insert, style.as_ref()),
        EditOp::Style { start, end, style } => t.set_range_style(*start, *end, style),
        EditOp::List { start, end, list, indent } => t.set_paragraphs(*start, *end, |p| {
            p.list = *list;
            p.indent = *indent;
        }),
        EditOp::SetCharacters { characters } => {
            t.set_characters(characters);
            Ok(())
        }
        EditOp::ClearFields { fields } => {
            t.clear_run_fields(fields);
            Ok(())
        }
    }
}

#[test]
fn shared_fixtures() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/rich-text.json");
    let mut cases: Vec<Case> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let bless = std::env::var("BLESS").is_ok();
    for c in &mut cases {
        let mut t = c.text.clone();
        for op in &c.ops {
            apply(&mut t, op).unwrap_or_else(|e| panic!("{}: {e}", c.name));
        }
        t.validate().unwrap_or_else(|e| panic!("{}: invalid result: {e}", c.name));
        let resolved: Vec<Resolved> = c.resolved.iter().map(|r| resolved_at(&t, r.at)).collect();
        if bless {
            c.expect = t;
            c.resolved = resolved;
        } else {
            assert_eq!(t, c.expect, "{}", c.name);
            assert_eq!(resolved, c.resolved, "{}: resolved lengths", c.name);
        }
    }
    if bless {
        std::fs::write(path, serde_json::to_string_pretty(&cases).unwrap() + "\n").unwrap();
    }
}

fn style_strategy() -> impl Strategy<Value = TextStyle> {
    (prop::option::of(prop::sample::select(vec![300u16, 400, 700])), prop::option::of(any::<bool>()))
        .prop_map(|(w, i)| TextStyle { font_weight: w, italic: i, ..Default::default() })
}

fn op_strategy() -> impl Strategy<Value = (u8, f64, f64, String, TextStyle)> {
    (0u8..4, 0.0..1.0f64, 0.0..1.0f64, "[ab\n😀é]{0,4}", style_strategy())
}

proptest! {
    /// Any sequence of edits keeps the text valid and normalized.
    #[test]
    fn edits_keep_text_valid(ops in prop::collection::vec(op_strategy(), 1..24)) {
        let mut t = TextData { characters: "Hello\nworld 😀".into(), ..Default::default() };
        for (kind, a, b, s, style) in ops {
            let len = len16(&t.characters);
            let (mut x, mut y) = ((a * len as f64) as usize, (b * len as f64) as usize);
            if x > y { std::mem::swap(&mut x, &mut y); }
            let r = match kind {
                0 => t.replace(x, y, &s, None),
                1 => t.set_range_style(x, y, &style),
                2 => t.set_paragraphs(x, y, |p| p.list = Some(ListKind::Bullet)),
                _ => { t.set_characters(&s); Ok(()) }
            };
            // Ranges inside a surrogate pair are rejected; everything else succeeds.
            if let Err(e) = r { prop_assert!(e.contains("splits"), "{e}"); }
            prop_assert!(t.validate().is_ok(), "{:?}", t.validate());
            let mut n = t.clone();
            n.normalize();
            prop_assert_eq!(&n, &t);
        }
    }
}
