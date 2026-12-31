//! SwiftUI and Jetpack Compose exports: one theme per mode selection, aliases resolved.
//!
//! Exported kinds: colors, dimensions (px = points / dp; rem × [`REM_PX`](crate::REM_PX)) and
//! numbers. Other kinds have no single native value type and are left out. Member names are
//! [`swift_name`] / [`kotlin_name`] (code syntax first), matching vanGogh's codegen, whose Compose
//! output references `VanGoghTheme.colors.<member>`.

use std::collections::HashMap;

use crate::css::num;
use crate::model::*;
use crate::names::{kotlin_name, platform_view, swift_name};
use crate::{Error, Resolver};

/// `extension Color { static let … }` and `extension CGFloat { static let … }`.
pub fn to_swiftui(set: &TokenSet, modes: &ModeSelection) -> Result<String, Vec<Error>> {
    let values = resolved(set, modes, "SwiftUI", swift_name)?;
    let (mut colors, mut floats) = (Vec::new(), Vec::new());
    for (name, lit) in values {
        match lit {
            Literal::Color(c) => colors.push(format!(
                "    static let {name} = Color(.sRGB, red: {}, green: {}, blue: {}, opacity: {})",
                c.r, c.g, c.b, c.a
            )),
            Literal::Dimension(d) => floats.push(format!("    static let {name}: CGFloat = {}", num(d.to_px()))),
            Literal::Number(n) => floats.push(format!("    static let {name}: CGFloat = {}", num(n))),
            _ => {}
        }
    }
    let mut out = String::from("import SwiftUI\n");
    for (ty, members) in [("Color", colors), ("CGFloat", floats)] {
        if !members.is_empty() {
            out.push_str(&format!("\nextension {ty} {{\n{}\n}}\n", members.join("\n")));
        }
    }
    Ok(out)
}

/// `object <object> { object colors { val … } object dimens { … } object numbers { … } }`.
/// `object` is the theme name codegen references (`VanGoghTheme` by default there).
pub fn to_compose(set: &TokenSet, modes: &ModeSelection, object: &str) -> Result<String, Vec<Error>> {
    let values = resolved(set, modes, "Kotlin", kotlin_name)?;
    let (mut colors, mut dimens, mut numbers) = (Vec::new(), Vec::new(), Vec::new());
    for (name, lit) in values {
        match lit {
            Literal::Color(c) => {
                let [r, g, b, a] = c.to_bytes();
                colors.push(format!("        val {name} = Color(0x{a:02X}{r:02X}{g:02X}{b:02X})"));
            }
            Literal::Dimension(d) => dimens.push(format!("        val {name} = {}.dp", num(d.to_px()))),
            Literal::Number(n) => numbers.push(format!("        val {name} = {}f", num(n))),
            _ => {}
        }
    }
    let mut out = String::new();
    if !colors.is_empty() {
        out.push_str("import androidx.compose.ui.graphics.Color\n");
    }
    if !dimens.is_empty() {
        out.push_str("import androidx.compose.ui.unit.dp\n");
    }
    if !out.is_empty() {
        out.push('\n');
    }
    let groups: Vec<String> = [("colors", colors), ("dimens", dimens), ("numbers", numbers)]
        .into_iter()
        .filter(|(_, m)| !m.is_empty())
        .map(|(g, m)| format!("    object {g} {{\n{}\n    }}\n", m.join("\n")))
        .collect();
    out.push_str(&format!("object {object} {{\n{}}}\n", groups.join("\n")));
    Ok(out)
}

/// `(member, resolved literal)` of the exported variables, in file order, after validating the
/// set, the mode selection and member-name uniqueness.
fn resolved(
    set: &TokenSet,
    modes: &ModeSelection,
    platform: &'static str,
    member: fn(&Variable) -> String,
) -> Result<Vec<(String, Literal)>, Vec<Error>> {
    let set = &*platform_view(set);
    set.validate()?;
    let mut errs = Vec::new();
    for (cid, mid) in modes {
        match set.collections.iter().find(|c| c.id == *cid) {
            None => {
                errs.push(Error::Collection { collection: cid.clone(), message: "no collection has this id".into() })
            }
            Some(c) if c.mode(mid).is_none() => {
                errs.push(Error::Collection { collection: c.name.clone(), message: format!("no mode has id {mid:?}") })
            }
            Some(_) => {}
        }
    }
    if !errs.is_empty() {
        return Err(errs);
    }
    let r: Resolver = set.resolver();
    let mut seen: HashMap<String, &str> = HashMap::new();
    let mut out = Vec::new();
    for (_, v) in set.variables().filter(|(_, v)| matches!(v.kind, Kind::Color | Kind::Dimension | Kind::Number)) {
        let name = member(v);
        if let Some(first) = seen.insert(name.clone(), &v.name) {
            errs.push(Error::NameClash { platform, name: name.clone(), first: first.into(), second: v.name.clone() });
        }
        match r.resolve(&v.id, modes) {
            Ok(lit) => out.push((name, lit)),
            Err(e) => errs.push(e),
        }
    }
    if errs.is_empty() { Ok(out) } else { Err(errs) }
}
