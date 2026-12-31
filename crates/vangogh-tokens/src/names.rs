//! Shared naming rules for the exported theme and its references in generated code.

use std::borrow::Cow;
use std::collections::HashMap;

use crate::model::{Platform, TokenSet, Variable};

/// ASCII words of a token name: splits on anything that is not a letter or digit and on
/// lower→upper camel-case boundaries. Latin letters with diacritics fold to their base letter;
/// other non-ASCII characters are dropped.
pub fn words(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in s.chars().map(fold_latin) {
        if c.is_ascii_alphanumeric() {
            if c.is_ascii_uppercase() && prev_lower && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
            cur.push(c);
        } else {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn fold_latin(c: char) -> char {
    const FROM: &str = "àáâãäåāăąçćčďèéêëēėęěìíîïīįłñńňòóôõöøōőŕřśšşťùúûüūůűųýÿźżžÀÁÂÃÄÅĀĂĄÇĆČĎÈÉÊËĒĖĘĚÌÍÎÏĪĮŁÑŃŇÒÓÔÕÖØŌŐŔŘŚŠŞŤÙÚÛÜŪŮŰŲÝŸŹŻŽ";
    const TO: &str = "aaaaaaaaacccdeeeeeeeeiiiiiilnnnoooooooorrssstuuuuuuuuyyzzzAAAAAAAAACCCDEEEEEEEEIIIIIILNNNOOOOOOOORRSSSTUUUUUUUUYYZZZ";
    FROM.chars().position(|f| f == c).and_then(|i| TO.chars().nth(i)).unwrap_or(c)
}

/// `color-action-primary`.
pub fn kebab(s: &str) -> String {
    words(s).iter().map(|w| w.to_ascii_lowercase()).collect::<Vec<_>>().join("-")
}

/// `colorActionPrimary`.
pub fn camel(s: &str) -> String {
    let mut out = String::new();
    for (i, w) in words(s).iter().enumerate() {
        let lower = w.to_ascii_lowercase();
        if i == 0 {
            out.push_str(&lower);
        } else {
            let mut c = lower.chars();
            if let Some(f) = c.next() {
                out.push(f.to_ascii_uppercase());
                out.push_str(c.as_str());
            }
        }
    }
    out
}

/// The set as its platform names see it: a variable whose name another collection also uses
/// (Figma allows that; names are unique per collection) is named `Collection/name`, so its
/// derived CSS, Swift and Kotlin names stay apart. Only such a real clash qualifies a name: every
/// other variable keeps its plain derived name. (Code syntax, when set, still wins.) Generated
/// code names the tokens it uses through this view too (`vangogh-codegen`), so both agree.
pub fn platform_view(set: &TokenSet) -> Cow<'_, TokenSet> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for c in &set.collections {
        for name in c.variables.iter().map(|v| v.name.as_str()).collect::<std::collections::BTreeSet<_>>() {
            *seen.entry(name).or_default() += 1;
        }
    }
    if seen.values().all(|n| *n < 2) {
        return Cow::Borrowed(set);
    }
    let mut out = set.clone();
    for c in &mut out.collections {
        for v in &mut c.variables {
            if seen[v.name.as_str()] > 1 {
                v.name = format!("{}/{}", c.name, v.name);
            }
        }
    }
    Cow::Owned(out)
}

/// The CSS custom property of an exported variable.
pub fn css_name(v: &Variable) -> String {
    Platform::Web.variable_name(v)
}

/// The SwiftUI member of an exported variable.
pub fn swift_name(v: &Variable) -> String {
    Platform::Ios.variable_name(v)
}

/// The Compose member of an exported variable.
pub fn kotlin_name(v: &Variable) -> String {
    Platform::Android.variable_name(v)
}

impl Platform {
    fn variable_name(self, v: &Variable) -> String {
        self.token_name(&v.name, v.code_syntax.get(&self).map(String::as_str))
    }

    /// Derive a reference from a name and the optional code syntax for this platform.
    /// Codegen has only these two fields, so it needn't construct a whole `Variable`.
    pub fn token_name(self, name: &str, syntax: Option<&str>) -> String {
        match (self, syntax) {
            (Self::Web, Some(s)) => web_syntax(s).unwrap_or(s).into(),
            (Self::Web, None) => {
                let k = kebab(name);
                format!("--{}", if k.is_empty() { "token" } else { &k })
            }
            (_, Some(s)) => member_syntax(s).into(),
            (_, None) => self.identifier(name, "token", "t"),
        }
    }

    /// A lowerCamel parameter or JSX property, with reserved native words back-ticked.
    /// JSX permits reserved attributes. JS bindings are checked separately by codegen.
    pub fn parameter_name(self, name: &str) -> String {
        self.identifier(name, "value", "v")
    }

    fn identifier(self, name: &str, empty: &str, numeric_prefix: &str) -> String {
        let c = camel(name);
        let keywords: &[&str] = match self {
            Self::Web => &[],
            Self::Ios => SWIFT_KEYWORDS,
            Self::Android => KOTLIN_KEYWORDS,
        };
        if c.is_empty() {
            empty.into()
        } else if c.starts_with(|c: char| c.is_ascii_digit()) {
            format!("{numeric_prefix}{c}")
        } else if keywords.contains(&c.as_str()) {
            format!("`{c}`")
        } else {
            c
        }
    }
}

/// The custom property of Web code syntax `--x` or `var(--x)`, if it is one.
pub(crate) fn web_syntax(s: &str) -> Option<&str> {
    let s = s.strip_prefix("var(").and_then(|s| s.strip_suffix(')')).unwrap_or(s);
    let rest = s.strip_prefix("--")?;
    (!rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')).then_some(s)
}

/// The member of iOS / Android code syntax: its last `.` segment.
pub(crate) fn member_syntax(s: &str) -> &str {
    s.rsplit('.').next().unwrap_or(s)
}

/// Whether `s` is an ASCII identifier (Swift / Kotlin member).
pub(crate) fn is_identifier(s: &str) -> bool {
    let s = s.strip_prefix('`').and_then(|s| s.strip_suffix('`')).unwrap_or(s);
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

const KOTLIN_KEYWORDS: &[&str] = &[
    "as",
    "break",
    "class",
    "continue",
    "do",
    "else",
    "false",
    "for",
    "fun",
    "if",
    "in",
    "interface",
    "is",
    "null",
    "object",
    "package",
    "return",
    "super",
    "this",
    "throw",
    "true",
    "try",
    "typealias",
    "typeof",
    "val",
    "var",
    "when",
    "while",
];

const SWIFT_KEYWORDS: &[&str] = &[
    "associatedtype",
    "class",
    "deinit",
    "enum",
    "extension",
    "fileprivate",
    "func",
    "import",
    "init",
    "inout",
    "internal",
    "let",
    "open",
    "operator",
    "private",
    "protocol",
    "public",
    "rethrows",
    "static",
    "struct",
    "subscript",
    "typealias",
    "var",
    "break",
    "case",
    "continue",
    "default",
    "defer",
    "do",
    "else",
    "fallthrough",
    "for",
    "guard",
    "if",
    "in",
    "repeat",
    "return",
    "switch",
    "where",
    "while",
    "as",
    "catch",
    "false",
    "is",
    "nil",
    "super",
    "self",
    "Self",
    "throw",
    "throws",
    "true",
    "try",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;

    fn var(name: &str) -> Variable {
        Variable {
            id: name.into(),
            name: name.into(),
            kind: Kind::Color,
            values_by_mode: Default::default(),
            scopes: None,
            code_syntax: Default::default(),
            description: String::new(),
        }
    }

    #[test]
    fn derived_names_match_codegen() {
        // The same cases as vangogh-codegen's names tests.
        assert_eq!(css_name(&var("color/action/primary")), "--color-action-primary");
        assert_eq!(css_name(&var("Brand.Primary 500")), "--brand-primary-500");
        assert_eq!(css_name(&var("🚀")), "--token");
        assert_eq!(kebab("Ünïcödé café"), "unicode-cafe");
        assert_eq!(kotlin_name(&var("color/bg")), "colorBg");
        assert_eq!(kotlin_name(&var("in")), "`in`");
        assert_eq!(kotlin_name(&var("2xl")), "t2xl");
        assert_eq!(swift_name(&var("default")), "`default`");
        assert_eq!(swift_name(&var("color/HTMLParser")), "colorHtmlparser");
    }

    #[test]
    fn code_syntax_overrides() {
        let mut v = var("color/bg/surface");
        v.code_syntax.insert(Platform::Web, "var(--surface)".into());
        v.code_syntax.insert(Platform::Ios, "Color.bgSurface".into());
        v.code_syntax.insert(Platform::Android, "AppTheme.colors.surface".into());
        assert_eq!(css_name(&v), "--surface");
        assert_eq!(swift_name(&v), "bgSurface");
        assert_eq!(kotlin_name(&v), "surface");
        assert_eq!(web_syntax("--a_b-1"), Some("--a_b-1"));
        assert_eq!(web_syntax("--"), None);
        assert_eq!(web_syntax("color"), None);
        assert!(is_identifier("bgSurface") && is_identifier("`in`") && !is_identifier("2x") && !is_identifier(""));
    }
}
