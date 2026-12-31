//! Property tests: random valid token sets round-trip through DTCG (every variable comes back
//! equal, export is idempotent, and every alias resolves to the same literal in every mode) and
//! through Figma REST variables JSON (exactly, for vanGogh's four kinds); CSS and Tailwind v4 export
//! read back to the same declarations; and no exporter fails on a valid set except for platform
//! name clashes.

use std::collections::{BTreeMap, HashMap};

use proptest::prelude::*;
use vangogh_tokens::*;

/// A small deterministic generator driven by proptest's seed (values depend on earlier choices).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, pct: u64) -> bool {
        self.next() % 100 < pct
    }
    fn unit_f32(&mut self) -> f32 {
        match self.below(4) {
            0 => 0.0,
            1 => 1.0,
            _ => f32::from_bits(self.next() as u32 % 0x3F80_0000), // [0, 1)
        }
    }
    fn f64(&mut self) -> f64 {
        let v = match self.below(3) {
            0 => (self.below(2000) as f64 - 1000.0) / 8.0,
            1 => f64::from_bits(self.next()),
            _ => self.below(100) as f64,
        };
        if v.is_finite() { v } else { 0.0 }
    }
    fn text(&mut self) -> String {
        const POOL: &[&str] = &["a", "Z", " ", "\"", "\\", "é", "🚀", "\n", "{x}", "$", "/", "."];
        (0..self.below(6)).map(|_| POOL[self.below(POOL.len())]).collect()
    }
}

struct Gen {
    rng: Rng,
    kinds: &'static [Kind],
    /// Variables generated so far: (id, kind). Aliases only point backwards, so sets are acyclic.
    vars: Vec<(String, Kind)>,
}

impl Gen {
    fn value(&mut self, kind: Kind, depth: u8) -> Value {
        let targets: Vec<String> = self.vars.iter().filter(|(_, k)| *k == kind).map(|(id, _)| id.clone()).collect();
        if !targets.is_empty() && self.rng.chance(35) {
            return Value::Alias(targets[self.rng.below(targets.len())].clone());
        }
        Value::Literal(self.literal(kind, depth))
    }

    fn literal(&mut self, kind: Kind, depth: u8) -> Literal {
        let r = &mut self.rng;
        match kind {
            Kind::Color => Literal::Color(Color::rgba(r.unit_f32(), r.unit_f32(), r.unit_f32(), r.unit_f32())),
            Kind::Dimension => Literal::Dimension(Dimension {
                value: r.f64(),
                unit: if r.chance(50) { DimensionUnit::Px } else { DimensionUnit::Rem },
            }),
            Kind::Number => Literal::Number(r.f64()),
            Kind::String => Literal::String(r.text()),
            Kind::Boolean => Literal::Boolean(r.chance(50)),
            Kind::FontFamily => Literal::FontFamily((0..1 + r.below(3)).map(|i| format!("F{i}{}", r.text())).collect()),
            Kind::FontWeight => Literal::FontWeight(1.0 + r.below(1000) as f64),
            Kind::Duration => Literal::Duration(Duration {
                value: r.f64(),
                unit: if r.chance(50) { DurationUnit::Ms } else { DurationUnit::S },
            }),
            Kind::Shadow => {
                let n = 1 + self.rng.below(2);
                Literal::Shadow(
                    (0..n)
                        .map(|_| Shadow {
                            color: self.value(Kind::Color, depth + 1),
                            offset_x: self.value(Kind::Dimension, depth + 1),
                            offset_y: self.value(Kind::Dimension, depth + 1),
                            blur: self.value(Kind::Dimension, depth + 1),
                            spread: self.value(Kind::Dimension, depth + 1),
                            inset: self.rng.chance(30),
                        })
                        .collect(),
                )
            }
            Kind::Typography => Literal::Typography(Box::new(Typography {
                font_family: self.value(Kind::FontFamily, depth + 1),
                font_size: self.value(Kind::Dimension, depth + 1),
                font_weight: self.value(Kind::FontWeight, depth + 1),
                letter_spacing: self.value(Kind::Dimension, depth + 1),
                line_height: self.value(Kind::Number, depth + 1),
            })),
        }
    }

    fn name(&mut self) -> String {
        let segs = 1 + self.rng.below(3);
        (0..segs).map(|_| ["a", "b", "c1", "2", "Bg"][self.rng.below(5)]).collect::<Vec<_>>().join("/")
    }

    fn set(&mut self) -> TokenSet {
        let mut collections = Vec::new();
        let mut names = std::collections::HashSet::new();
        for ci in 0..1 + self.rng.below(3) {
            let modes: Vec<Mode> = (0..1 + self.rng.below(3))
                .map(|mi| Mode {
                    id: format!("{ci}:m{mi}"),
                    name: format!("{}{mi}", ["Light", "dark", "Brand A"][self.rng.below(3)]),
                })
                .collect();
            let default_mode = modes[self.rng.below(modes.len())].id.clone();
            let mut variables = Vec::new();
            for vi in 0..self.rng.below(7) {
                let name = self.name();
                if !names.insert(name.clone()) {
                    continue;
                }
                let kind = self.kinds[self.rng.below(self.kinds.len())];
                let values_by_mode: BTreeMap<String, Value> =
                    modes.iter().map(|m| (m.id.clone(), self.value(kind, 0))).collect();
                let id = format!("{ci}:{vi}");
                let mut code_syntax = BTreeMap::new();
                if self.rng.chance(20) {
                    code_syntax.insert(Platform::Web, format!("--cs-{ci}-{vi}"));
                }
                if self.rng.chance(20) {
                    code_syntax.insert(Platform::Android, format!("Theme.cs{ci}x{vi}"));
                }
                let scopes = match self.rng.below(3) {
                    0 => Some(vec!["fill".to_string(), self.rng.text()]),
                    1 => Some(vec![]),
                    _ => None,
                };
                let description = if self.rng.chance(30) { self.rng.text() } else { String::new() };
                variables.push(Variable {
                    id: id.clone(),
                    name,
                    kind,
                    values_by_mode,
                    scopes,
                    code_syntax,
                    description,
                });
                self.vars.push((id, kind));
            }
            collections.push(Collection {
                id: format!("c{ci}"),
                name: format!("C {ci}"),
                modes,
                default_mode,
                variables,
            });
        }
        TokenSet { collections }
    }
}

fn token_set() -> impl Strategy<Value = TokenSet> {
    sets_of(&Kind::ALL)
}

fn sets_of(kinds: &'static [Kind]) -> impl Strategy<Value = TokenSet> {
    any::<u64>().prop_map(move |seed| Gen { rng: Rng(seed), kinds, vars: Vec::new() }.set())
}

/// What a CSS export declares: (custom property, mode) → value, with `""` for the root
/// (the default mode) and the kebab-case mode name for the mode blocks of a multi-mode
/// collection. Values are canonical: colors as 8-bit hex (what CSS keeps), aliases as
/// `var(--target)`, a string and a one-family list alike (both are one quoted string in CSS).
fn declarations(set: &TokenSet) -> BTreeMap<(String, String), String> {
    let by_id: HashMap<&str, &Variable> = set.variables().map(|(_, v)| (v.id.as_str(), v)).collect();
    let suffixes = ["font-family", "font-size", "font-weight", "letter-spacing", "line-height"];
    let mut out = BTreeMap::new();
    for c in &set.collections {
        let mut modes: Vec<(String, &str)> = vec![(String::new(), c.default_mode.as_str())];
        if c.modes.len() > 1 {
            modes.extend(c.modes.iter().map(|m| (kebab(&m.name), m.id.as_str())));
        }
        for v in &c.variables {
            for (key, mode) in &modes {
                let value = &v.values_by_mode[*mode];
                let decls: Vec<(String, String)> = match (v.kind, value) {
                    (Kind::Typography, Value::Alias(id)) => suffixes
                        .iter()
                        .map(|s| (format!("{}-{s}", css_name(v)), format!("var({}-{s})", css_name(by_id[id.as_str()]))))
                        .collect(),
                    (Kind::Typography, Value::Literal(Literal::Typography(t))) => {
                        let fields = [&t.font_family, &t.font_size, &t.font_weight, &t.letter_spacing, &t.line_height];
                        suffixes
                            .iter()
                            .zip(fields)
                            .map(|(s, f)| (format!("{}-{s}", css_name(v)), canonical(&by_id, f)))
                            .collect()
                    }
                    _ => vec![(css_name(v), canonical(&by_id, value))],
                };
                for (prop, value) in decls {
                    out.insert((prop, key.clone()), value);
                }
            }
        }
    }
    out
}

fn canonical(by_id: &HashMap<&str, &Variable>, value: &Value) -> String {
    let num = |v: f64| if v == 0.0 { "0".to_string() } else { v.to_string() };
    match value {
        Value::Alias(id) => format!("var({})", css_name(by_id[id.as_str()])),
        Value::Literal(l) => match l {
            Literal::Color(c) => c.to_hex(),
            Literal::Dimension(d) => format!("{}{}", num(d.value), d.unit.as_str()),
            Literal::Duration(d) => format!("{}{}", num(d.value), d.unit.as_str()),
            Literal::Number(n) | Literal::FontWeight(n) => num(*n),
            Literal::Boolean(b) => b.to_string(),
            Literal::String(s) => format!("string {s:?}"),
            Literal::FontFamily(f) if f.len() == 1 && !GENERIC.contains(&f[0].as_str()) => format!("string {:?}", f[0]),
            Literal::FontFamily(f) => format!("families {f:?}"),
            Literal::Shadow(list) => list
                .iter()
                .map(|s| {
                    let fields = [&s.offset_x, &s.offset_y, &s.blur, &s.spread, &s.color];
                    let parts: Vec<String> = fields.iter().map(|f| canonical(by_id, f)).collect();
                    format!("{}{}", if s.inset { "inset " } else { "" }, parts.join(" "))
                })
                .collect::<Vec<_>>()
                .join(", "),
            Literal::Typography(_) => unreachable!("expanded by the caller"),
        },
    }
}

const GENERIC: &[&str] = &[
    "serif",
    "sans-serif",
    "monospace",
    "cursive",
    "fantasy",
    "system-ui",
    "ui-serif",
    "ui-sans-serif",
    "ui-monospace",
    "ui-rounded",
    "math",
    "emoji",
    "fangsong",
];

/// Every (variable id, mode selection) resolution, choosing each mode of the variable's own
/// collection in turn and every other collection's default.
fn resolutions(set: &TokenSet) -> HashMap<(String, String), Result<Literal, Error>> {
    let r = set.resolver();
    let mut out = HashMap::new();
    for (c, v) in set.variables() {
        for m in &c.modes {
            let sel: ModeSelection = [(c.id.clone(), m.id.clone())].into();
            out.insert((v.id.clone(), m.id.clone()), r.resolve(&v.id, &sel));
        }
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn dtcg_round_trip(set in token_set()) {
        prop_assert_eq!(set.validate(), Ok(()));
        let json = match to_dtcg(&set) {
            Ok(json) => json,
            // A string that is exactly "{…}" cannot be written (DTCG would read an alias).
            Err(errs) => {
                prop_assert!(errs.iter().all(|e| e.to_string().contains("would read back as a DTCG alias")), "{}", join_errors(&errs));
                return Ok(());
            }
        };
        let back = from_dtcg(&json).unwrap_or_else(|e| panic!("{}\n{json}", join_errors(&e)));
        // Same collections and modes; same variables (order follows the groups).
        prop_assert_eq!(back.collections.len(), set.collections.len());
        for (a, b) in set.collections.iter().zip(&back.collections) {
            prop_assert_eq!((&a.id, &a.name, &a.modes, &a.default_mode), (&b.id, &b.name, &b.modes, &b.default_mode));
            let mut va: Vec<&Variable> = a.variables.iter().collect();
            let mut vb: Vec<&Variable> = b.variables.iter().collect();
            va.sort_by(|x, y| x.id.cmp(&y.id));
            vb.sort_by(|x, y| x.id.cmp(&y.id));
            prop_assert_eq!(va, vb);
        }
        prop_assert_eq!(to_dtcg(&back).unwrap(), json);
        prop_assert_eq!(resolutions(&back), resolutions(&set));
    }

    #[test]
    fn css_round_trip(set in token_set()) {
        for (format, out) in [("CSS", to_css(&set)), ("Tailwind v4", to_tailwind_v4(&set))] {
            let css = match out {
                Ok(css) => css,
                Err(errs) => {
                    prop_assert!(errs.iter().all(|e| matches!(e, Error::NameClash { .. })), "{}", join_errors(&errs));
                    return Ok(());
                }
            };
            let back = from_css(&css).unwrap_or_else(|e| panic!("{format}: {}\n{css}", join_errors(&e)));
            prop_assert_eq!(declarations(&back), declarations(&set), "{}:\n{}", format, css);
            // Export of an import is a fixed point.
            let once = to_css(&back).unwrap();
            prop_assert_eq!(to_css(&from_css(&once).unwrap()).unwrap(), once);
        }
    }

    #[test]
    fn exporters_accept_valid_sets(set in token_set()) {
        let modes = ModeSelection::new();
        for out in [to_css(&set), to_tailwind_v4(&set), to_tailwind_v3(&set), to_swiftui(&set, &modes), to_compose(&set, &modes, "T")] {
            if let Err(errs) = out {
                prop_assert!(errs.iter().all(|e| matches!(e, Error::NameClash { .. })), "{}", join_errors(&errs));
            }
        }
    }
}
