//! The reference design system (`fixtures/ds/`, PLAN-P5-P6 5.B3, decision D34): its token files
//! load with this crate, validate, keep the Primitives ← Brand ← Theme layering, resolve in every
//! Brand × Theme combination, and meet the design-sense floor (text contrast, non-text contrast,
//! visible separators, type sizes, reading measure). `SPEC.md` names only tokens that exist, and
//! its screens use only components it defines and use every one of them.
//!
//! Run with `--nocapture` to see the contrast table.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde_json::Value as Json;
use vangogh_tokens::*;

const PRIMITIVES: &str = "Primitives";
const BRAND: &str = "Brand";
const THEME: &str = "Theme";
const STYLES: &str = "Styles";

/// `(collection, mode, file)` in mode order; a collection's first file is its default mode.
const FILES: [(&str, &str, &str); 6] = [
    (PRIMITIVES, "Value", "primitives.tokens.json"),
    (BRAND, "vanGogh", "brand.vangogh.tokens.json"),
    (BRAND, "Site", "brand.site.tokens.json"),
    (THEME, "Light", "theme.light.tokens.json"),
    (THEME, "Dark", "theme.dark.tokens.json"),
    (STYLES, "Value", "styles.tokens.json"),
];
const BRANDS: [&str; 2] = ["vanGogh", "Site"];
const THEMES: [&str; 2] = ["Light", "Dark"];

fn ds_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ds")
}

fn read(rel: &str) -> String {
    let p = ds_dir().join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn load() -> TokenSet {
    let texts: Vec<String> = FILES.iter().map(|(_, _, f)| read(&format!("tokens/{f}"))).collect();
    let files: Vec<DtcgFile> =
        FILES.iter().zip(&texts).map(|(&(collection, mode, _), json)| DtcgFile { collection, mode, json }).collect();
    let set = from_dtcg_files(&files).unwrap_or_else(|e| panic!("{}", join_errors(&e)));
    set.validate().unwrap_or_else(|e| panic!("{}", join_errors(&e)));
    set
}

fn collection<'a>(set: &'a TokenSet, name: &str) -> &'a Collection {
    set.collections.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("no collection {name}"))
}

fn modes(brand: &str, theme: &str) -> ModeSelection {
    [(BRAND.to_string(), brand.to_string()), (THEME.to_string(), theme.to_string())].into()
}

fn fail_if(problems: Vec<String>) {
    assert!(problems.is_empty(), "{} problem(s):\n{}", problems.len(), problems.join("\n"));
}

#[test]
fn collections_and_modes() {
    let set = load();
    let shape: Vec<(&str, Vec<&str>, &str)> = set
        .collections
        .iter()
        .map(|c| (c.name.as_str(), c.modes.iter().map(|m| m.name.as_str()).collect(), c.default_mode.as_str()))
        .collect();
    assert_eq!(
        shape,
        [
            (PRIMITIVES, vec!["Value"], "Value"),
            (BRAND, vec!["vanGogh", "Site"], "vanGogh"),
            (THEME, vec!["Light", "Dark"], "Light"),
            (STYLES, vec!["Value"], "Value"),
        ]
    );
    let counts: Vec<usize> = set.collections.iter().map(|c| c.variables.len()).collect();
    println!("variables per collection (Primitives, Brand, Theme, Styles): {counts:?}");
}

/// `from_dtcg_files` takes a variable's description and scopes from its first file, so the files
/// of one collection must agree on them (and on `$type`), or an edit to one file is silently lost.
#[test]
fn mode_files_agree_on_metadata() {
    fn tokens(j: &Json, path: &mut Vec<String>, out: &mut BTreeMap<String, Json>) {
        let Json::Object(o) = j else { return };
        for (k, v) in o {
            if k.starts_with('$') {
                continue;
            }
            path.push(k.clone());
            if v.get("$value").is_some() {
                let mut meta = v.clone();
                meta.as_object_mut().unwrap().remove("$value");
                out.insert(path.join("/"), meta);
            } else {
                tokens(v, path, out);
            }
            path.pop();
        }
    }
    let mut problems = Vec::new();
    for pair in [[1, 2], [3, 4]] {
        let [a, b] = pair.map(|i| {
            let mut out = BTreeMap::new();
            let j: Json = serde_json::from_str(&read(&format!("tokens/{}", FILES[i].2))).unwrap();
            tokens(&j, &mut Vec::new(), &mut out);
            out
        });
        for (name, meta) in &a {
            if b.get(name) != Some(meta) {
                problems.push(format!(
                    "{name}: $type/$description/$extensions differ between {} and {}",
                    FILES[pair[0]].2, FILES[pair[1]].2
                ));
            }
        }
    }
    fail_if(problems);
}

/// Primitives hold literals; Brand colours alias Primitives; Theme colours alias the Brand
/// colour of the same name under `light/` or `dark/`; Styles are composites whose fields alias.
#[test]
fn layering() {
    let set = load();
    let coll_of = |id: &str| set.variable(id).map(|(c, _)| c.name.as_str()).unwrap_or("?");
    let mut problems = Vec::new();
    for (c, v) in set.variables() {
        for (mode, value) in &v.values_by_mode {
            let at = format!("{} ({mode})", v.name);
            match (c.name.as_str(), value) {
                (PRIMITIVES, Value::Alias(_)) => problems.push(format!("{at}: a primitive must be a literal")),
                (BRAND, Value::Literal(_)) if v.kind == Kind::Color => {
                    problems.push(format!("{at}: a brand colour must alias a primitive"))
                }
                (BRAND, Value::Alias(t)) if coll_of(t) != PRIMITIVES => {
                    problems.push(format!("{at}: brand aliases must point into Primitives"))
                }
                (THEME, Value::Alias(t)) => {
                    let prefix = if mode == "Light" { "light/" } else { "dark/" };
                    let want = v.name.strip_prefix("color/").map(|rest| format!("{prefix}{rest}"));
                    let got = set.variable(t).map(|(_, t)| t.name.clone());
                    if got != want || coll_of(t) != BRAND {
                        problems.push(format!("{at}: expected an alias of Brand {want:?}, found {got:?}"));
                    }
                }
                (THEME, Value::Literal(_)) => problems.push(format!("{at}: a theme token must alias Brand")),
                (STYLES, Value::Literal(Literal::Typography(_) | Literal::Shadow(_))) => {}
                (STYLES, _) => problems.push(format!("{at}: styles are typography or shadow composites")),
                _ => {}
            }
        }
        if c.name == STYLES {
            let value = &v.values_by_mode[&c.default_mode];
            let fields: Vec<Value> = match value {
                Value::Literal(Literal::Typography(t)) => {
                    vec![
                        t.font_family.clone(),
                        t.font_size.clone(),
                        t.font_weight.clone(),
                        t.letter_spacing.clone(),
                        t.line_height.clone(),
                    ]
                }
                Value::Literal(Literal::Shadow(list)) => list.iter().map(|s| s.color.clone()).collect(),
                _ => Vec::new(),
            };
            if fields.iter().any(|f| matches!(f, Value::Literal(_))) {
                problems.push(format!("{}: text style fields and shadow colours must alias variables", v.name));
            }
        }
    }
    // Brand has a light and a dark colour for every Theme colour, and nothing else coloured.
    let theme: BTreeSet<String> =
        collection(&set, THEME).variables.iter().map(|v| v.name.trim_start_matches("color/").to_string()).collect();
    for prefix in ["light/", "dark/"] {
        let brand: BTreeSet<String> = collection(&set, BRAND)
            .variables
            .iter()
            .filter_map(|v| v.name.strip_prefix(prefix).map(String::from))
            .collect();
        if brand != theme {
            problems.push(format!(
                "Brand {prefix}* and Theme color/* differ: {:?}",
                brand.symmetric_difference(&theme).collect::<Vec<_>>()
            ));
        }
    }
    fail_if(problems);
}

/// Every variable resolves to a literal in every Brand × Theme combination.
#[test]
fn resolves_in_every_combination() {
    let set = load();
    let r = set.resolver();
    let mut problems = Vec::new();
    let mut n = 0;
    for brand in BRANDS {
        for theme in THEMES {
            let m = modes(brand, theme);
            for (_, v) in set.variables() {
                match r.resolve(&v.id, &m) {
                    Ok(lit) if lit.kind() == v.kind => n += 1,
                    Ok(lit) => problems.push(format!("{} ({brand}/{theme}): resolved to a {}", v.name, lit.kind())),
                    Err(e) => problems.push(format!("{} ({brand}/{theme}): {e}", v.name)),
                }
            }
        }
    }
    fail_if(problems);
    println!("{n} resolutions");
}

/// Figma's variable scopes (REST `VariableScope`) and which types take which.
const FLOAT_SCOPES: [&str; 15] = [
    "ALL_SCOPES",
    "TEXT_CONTENT",
    "CORNER_RADIUS",
    "WIDTH_HEIGHT",
    "GAP",
    "STROKE_FLOAT",
    "OPACITY",
    "COLOR_OPACITY",
    "EFFECT_FLOAT",
    "FONT_WEIGHT",
    "FONT_SIZE",
    "LINE_HEIGHT",
    "LETTER_SPACING",
    "PARAGRAPH_SPACING",
    "PARAGRAPH_INDENT",
];
const STRING_SCOPES: [&str; 5] = ["ALL_SCOPES", "TEXT_CONTENT", "FONT_FAMILY", "FONT_STYLE", "FONT_VARIATIONS"];
const COLOR_SCOPES: [&str; 7] =
    ["ALL_SCOPES", "ALL_FILLS", "FRAME_FILL", "SHAPE_FILL", "TEXT_FILL", "STROKE_COLOR", "EFFECT_COLOR"];

/// Scopes are Figma's names, valid for the type, exclusive where Figma says so; tokens people
/// bind have scopes, and plumbing (primitives, Brand colours, composites) has none, so pickers
/// only offer semantic tokens.
#[test]
fn scopes() {
    let set = load();
    let mut problems = Vec::new();
    for (c, v) in set.variables() {
        let valid: &[&str] = match v.kind {
            Kind::Color => &COLOR_SCOPES,
            Kind::Dimension | Kind::Number | Kind::FontWeight => &FLOAT_SCOPES,
            Kind::String | Kind::FontFamily => &STRING_SCOPES,
            _ => &[],
        };
        let scopes = v.scopes.as_deref().unwrap_or_default();
        for s in scopes {
            if !valid.contains(&s.as_str()) {
                problems.push(format!("{}: scope {s} is not valid for a {} variable", v.name, v.kind));
            }
        }
        for excl in ["ALL_SCOPES", "ALL_FILLS"] {
            if scopes.iter().any(|s| s == excl) && scopes.len() > 1 {
                problems.push(format!("{}: {excl} excludes other scopes", v.name));
            }
        }
        let plumbing = c.name == PRIMITIVES || c.name == STYLES || (c.name == BRAND && v.kind == Kind::Color);
        // Plumbing says so: `scopes: []` (unsaid scopes would mean every scope).
        match (plumbing, scopes.is_empty()) {
            (true, _) if v.scopes.is_none() => {
                problems.push(format!("{}: {} variables need `scopes: []` (unsaid = every scope)", v.name, c.name))
            }
            (true, false) => {
                problems.push(format!("{}: {} variables are not bound directly; no scopes", v.name, c.name))
            }
            (false, true) => problems.push(format!("{}: a bindable token needs scopes", v.name)),
            _ => {}
        }
        if !plumbing && v.description.is_empty() && c.name == THEME {
            problems.push(format!("{}: semantic tokens need a description (it is what the AI reads)", v.name));
        }
    }
    fail_if(problems);
}

// ---------------------------------------------------------------------------------------------
// Contrast
// ---------------------------------------------------------------------------------------------

fn rgba(set: &TokenSet, name: &str, m: &ModeSelection) -> [f64; 4] {
    let (_, v) = set.by_name(name).unwrap_or_else(|| panic!("contrast-pairs.json names unknown token {name}"));
    match set.resolver().resolve(&v.id, m).unwrap() {
        Literal::Color(c) => [c.r, c.g, c.b, c.a].map(f64::from),
        other => panic!("{name} is a {}", other.kind()),
    }
}

fn over(top: [f64; 4], base: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| top[i] * top[3] + base[i] * (1.0 - top[3]))
}

/// WCAG 2.x relative luminance and contrast ratio.
fn contrast(a: [f64; 3], b: [f64; 3]) -> f64 {
    let lum = |c: [f64; 3]| {
        let l = c.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
        0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2]
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

#[test]
fn contrast_pairs() {
    let set = load();
    let doc: Json = serde_json::from_str(&read("contrast-pairs.json")).unwrap();
    let mins = doc["minimums"].as_object().unwrap();
    let pairs = doc["pairs"].as_array().unwrap();
    let backdrops: Vec<&str> = doc["backdrops"].as_object().unwrap().keys().map(String::as_str).collect();
    let mut problems = Vec::new();
    let mut lowest: BTreeMap<(String, String, String), (f64, String)> = BTreeMap::new();
    for brand in BRANDS {
        for theme in THEMES {
            let m = modes(brand, theme);
            for b in &backdrops {
                assert_eq!(rgba(&set, b, &m)[3], 1.0, "{brand}/{theme}: backdrop {b} must be opaque");
            }
            for p in pairs {
                let s = |k: &str| p[k].as_str().map(String::from);
                let (kind, fg, bg) = (s("kind").unwrap(), s("fg").unwrap(), s("bg").unwrap());
                assert!(p.get("over").is_none(), "{fg} on {bg}: washes are checked over every backdrop, not one");
                let min = mins[&kind].as_f64().unwrap_or_else(|| panic!("unknown kind {kind}"));
                // A wash shows what it is placed on: check it over every backdrop the system has.
                let bgc = rgba(&set, &bg, &m);
                let bases: Vec<(Option<&str>, [f64; 3])> = if bgc[3] < 1.0 {
                    backdrops.iter().map(|b| (Some(*b), over(rgba(&set, b, &m), [1.0; 3]))).collect()
                } else {
                    vec![(None, [1.0; 3])]
                };
                for (on, base) in bases {
                    let back = over(bgc, base);
                    let ratio = contrast(over(rgba(&set, &fg, &m), back), back);
                    let label = format!("{fg} on {bg}{}", on.map(|o| format!(" over {o}")).unwrap_or_default());
                    if ratio < min {
                        problems.push(format!("{brand}/{theme} {kind}: {label} = {ratio:.2}:1 < {min}:1"));
                    }
                    let key = (brand.to_string(), theme.to_string(), kind.clone());
                    if lowest.get(&key).is_none_or(|(r, _)| ratio < *r) {
                        lowest.insert(key, (ratio, label));
                    }
                }
            }
        }
    }
    for ((brand, theme, kind), (ratio, label)) in &lowest {
        println!("{brand:>4} {theme:<5} {kind:<9} lowest {ratio:>5.2}:1  {label}");
    }
    println!("{} pairs × {} combinations", pairs.len(), BRANDS.len() * THEMES.len());
    fail_if(problems);

    // Coverage: every text, border and icon colour is checked somewhere, and every background
    // that text sits on is too (disabled text is exempt, WCAG 1.4.3; the scrim carries no text).
    let fgs: BTreeSet<&str> = pairs.iter().filter_map(|p| p["fg"].as_str()).collect();
    let bgs: BTreeSet<&str> = pairs.iter().filter_map(|p| p["bg"].as_str()).collect();
    let mut missing = Vec::new();
    for v in &collection(&set, THEME).variables {
        let n = v.name.as_str();
        let as_fg = ["color/text/", "color/border/", "color/icon/"].iter().any(|p| n.starts_with(p));
        let exempt = ["color/text/disabled", "color/bg/scrim", "color/shadow/key"].contains(&n);
        if exempt {
            continue;
        }
        if as_fg && !fgs.contains(n) {
            missing.push(format!("{n} is never checked as a foreground"));
        }
        if n.starts_with("color/bg/") && !bgs.contains(n) && !fgs.contains(n) {
            missing.push(format!("{n} is never checked as a background"));
        }
    }
    fail_if(missing);
}

// ---------------------------------------------------------------------------------------------
// Type
// ---------------------------------------------------------------------------------------------

fn px_of(l: &Literal) -> f64 {
    match l {
        Literal::Dimension(d) => d.to_px(),
        other => panic!("expected a dimension, found {other:?}"),
    }
}

fn lit_of(v: &Value) -> &Literal {
    match v {
        Value::Literal(l) => l,
        Value::Alias(a) => panic!("unresolved alias {a}"),
    }
}

/// Average advance of running English text, in em, per family. Merriweather is measured: the
/// site's 688 px column at 17 px holds ≈ 82 characters (design-skill-and-research-mode.md §A5),
/// 688 / 17 / 82 = 0.4935. Geist's is an estimate (a grotesque of normal width).
const AVG_ADVANCE_EM: [(&str, f64); 2] = [("Merriweather", 0.4935), ("Geist", 0.5)];

/// The design-sense floor for type: nothing under 12 px, reading text at least 16 px with a line
/// height of 1.4–1.8, and the reading column at 45–75 characters per line.
#[test]
fn type_floor_and_measure() {
    let set = load();
    let r = set.resolver();
    let mut problems = Vec::new();
    for brand in BRANDS {
        let m = modes(brand, "Light");
        for v in collection(&set, STYLES).variables.iter().filter(|v| v.kind == Kind::Typography) {
            let Literal::Typography(t) = r.resolve(&v.id, &m).unwrap() else { unreachable!() };
            let size = px_of(lit_of(&t.font_size));
            let Literal::Number(lh) = *lit_of(&t.line_height) else { panic!("line height") };
            if size < 12.0 {
                problems.push(format!("{} ({brand}): {size} px is under the 12 px floor", v.name));
            }
            if v.name.starts_with("text/body") {
                if size < (if v.name == "text/body" { 16.0 } else { 14.0 }) {
                    problems.push(format!("{} ({brand}): reading text at {size} px", v.name));
                }
                if !(1.4..=1.8).contains(&lh) {
                    problems.push(format!("{} ({brand}): line height {lh} outside 1.4–1.8", v.name));
                }
            }
        }
        let Literal::Typography(body) = r.resolve(&set.by_name("text/body").unwrap().1.id, &m).unwrap() else {
            unreachable!()
        };
        let Literal::FontFamily(fam) = lit_of(&body.font_family) else { panic!() };
        let advance = AVG_ADVANCE_EM.iter().find(|(f, _)| *f == fam[0]).map(|a| a.1).expect("advance for family");
        let measure = px_of(&r.resolve(&set.by_name("size/measure").unwrap().1.id, &m).unwrap());
        let cpl = measure / (px_of(lit_of(&body.font_size)) * advance);
        println!("{brand}: size/measure {measure} px at text/body {} ≈ {cpl:.0} characters per line", fam[0]);
        if !(45.0..=75.0).contains(&cpl) {
            problems.push(format!("{brand}: measure ≈ {cpl:.0} characters per line, outside 45–75"));
        }
    }
    fail_if(problems);
}

/// The set exports to CSS and DTCG.
#[test]
fn exports() {
    let set = load();
    to_css(&set).unwrap_or_else(|e| panic!("{}", join_errors(&e)));
    to_dtcg(&set).unwrap_or_else(|e| panic!("{}", join_errors(&e)));
}

// ---------------------------------------------------------------------------------------------
// SPEC.md
// ---------------------------------------------------------------------------------------------

/// `### C07 · Name` / `### S03 · Title` headings: (id, name).
fn headings(spec: &str, prefix: char) -> Vec<(String, String)> {
    spec.lines()
        .filter_map(|l| l.strip_prefix("### "))
        .filter_map(|h| h.split_once(" · "))
        .filter(|(id, _)| id.starts_with(prefix) && id[1..].chars().all(|c| c.is_ascii_digit()))
        .map(|(id, name)| (id.to_string(), name.trim().to_string()))
        .collect()
}

#[test]
fn spec_names_real_tokens() {
    let set = load();
    let spec = read("SPEC.md");
    const PREFIXES: [&str; 9] =
        ["color/", "space/", "size/", "radius/", "stroke/", "type/", "font/", "text/", "effect/"];
    let mut problems = Vec::new();
    let mut n = 0;
    for (i, code) in spec.split('`').enumerate() {
        let is_name = code.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '/' || c == '-');
        if i % 2 == 1 && is_name && PREFIXES.iter().any(|p| code.starts_with(p)) {
            n += 1;
            if set.by_name(code).is_none() {
                problems.push(format!("SPEC.md names `{code}`, which is not a token"));
            }
        }
    }
    fail_if(problems);
    assert!(n > 100, "SPEC.md should bind tokens by name ({n} found)");
}

#[test]
fn spec_components_and_screens() {
    let spec = read("SPEC.md");
    let components = headings(&spec, 'C');
    let screens = headings(&spec, 'S');
    assert!((28..=36).contains(&components.len()), "≈30 components, found {}", components.len());
    assert_eq!(screens.len(), 20, "20 screens");
    for t in ["BOOLEAN", "TEXT", "INSTANCE_SWAP", "VARIANT", "SLOT"] {
        assert!(spec.contains(t), "no component property of type {t}");
    }
    let names: BTreeSet<&str> = components.iter().map(|(_, n)| n.as_str()).collect();
    assert_eq!(names.len(), components.len(), "component names are unique");
    let mut used = BTreeSet::new();
    let mut problems = Vec::new();
    for (id, title) in &screens {
        let section = spec.split(&format!("### {id} · ")).nth(1).unwrap();
        let line = section
            .lines()
            .find_map(|l| l.strip_prefix("**Components:** "))
            .unwrap_or_else(|| panic!("{id} {title}: no **Components:** line"));
        for c in line.trim_end_matches('.').split(", ") {
            if names.contains(c) {
                used.insert(c);
            } else {
                problems.push(format!("{id} {title}: uses unknown component {c:?}"));
            }
        }
    }
    // A component the screens can't honestly show says why (`**On no screen:** Name — why`).
    for l in spec.lines().filter_map(|l| l.strip_prefix("**On no screen:** ")) {
        let (name, why) = l.split_once(" — ").unwrap_or((l, ""));
        assert!(names.contains(name) && !why.trim().is_empty(), "{l}: a component and why");
        assert!(used.insert(name), "{name} is on a screen and on the no-screen list");
    }
    for n in &names {
        if !used.contains(n) {
            problems.push(format!("component {n} is on no screen"));
        }
    }
    fail_if(problems);
}
