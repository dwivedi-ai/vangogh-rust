//! Identifiers, number / color formatting and string escaping for every target language.

use std::collections::BTreeSet;

use vangogh_schema::Color;

use crate::ir::IrCodeSyntax;

// ---------------------------------------------------------------------------------------------
// Identifiers
// ---------------------------------------------------------------------------------------------

use vangogh_tokens::Platform;
/// ASCII words of a layer or token name (`vangogh_tokens`' rule: splits on anything that is not a
/// letter or digit and on lower→upper camel-case boundaries; diacritics fold, other non-ASCII
/// characters drop), so code identifiers and token names split alike.
pub use vangogh_tokens::{camel, css_string, kebab, words};

fn capitalize(w: &str) -> String {
    let lower = w.to_ascii_lowercase();
    let mut c = lower.chars();
    match c.next() {
        Some(f) => f.to_ascii_uppercase().to_string() + c.as_str(),
        None => String::new(),
    }
}

/// `EmailField` (types, components).
pub fn pascal(s: &str) -> String {
    words(s).iter().map(|w| capitalize(w)).collect()
}

/// A type / component name: PascalCase, never empty, never starting with a digit.
pub fn type_name(s: &str, fallback: &str) -> String {
    let p = pascal(s);
    if p.is_empty() {
        fallback.to_string()
    } else if p.starts_with(|c: char| c.is_ascii_digit()) {
        format!("{fallback}{p}")
    } else {
        p
    }
}

/// The CSS custom property of a token (`--color-action-primary`).
pub fn css_var(name: &str, code: Option<&IrCodeSyntax>) -> String {
    Platform::Web.token_name(name, code.and_then(|c| c.web.as_deref()))
}

/// The SwiftUI member of a token (`colorActionPrimary` in `Color.colorActionPrimary`).
pub fn swift_member(name: &str, code: Option<&IrCodeSyntax>) -> String {
    Platform::Ios.token_name(name, code.and_then(|c| c.ios.as_deref()))
}

/// The Compose member of a token (`colorActionPrimary` in `VanGoghTheme.colors.colorActionPrimary`).
pub fn kotlin_member(name: &str, code: Option<&IrCodeSyntax>) -> String {
    Platform::Android.token_name(name, code.and_then(|c| c.android.as_deref()))
}

pub fn swift_ident(s: &str) -> String {
    Platform::Ios.parameter_name(s)
}

pub fn kotlin_ident(s: &str) -> String {
    Platform::Android.parameter_name(s)
}

pub fn jsx_prop(s: &str) -> String {
    Platform::Web.parameter_name(s)
}

/// Words a JS/TS binding can't be named in a module (strict mode): ECMAScript reserved words,
/// strict-mode and future reserved words, `await` (modules), `arguments` / `eval`, and the
/// literals.
const JS_KEYWORDS: &[&str] = &[
    "arguments",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "eval",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "function",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "interface",
    "let",
    "new",
    "null",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
];

/// Whether `s` can't name a JS/TS binding (a destructured prop, a local).
pub fn js_reserved(s: &str) -> bool {
    JS_KEYWORDS.contains(&s)
}

/// Hands out unique names: the second `field` becomes `field-2` (or `field2`).
#[derive(Debug, Default)]
pub struct Unique {
    used: BTreeSet<String>,
    sep: &'static str,
}

impl Unique {
    pub fn new(sep: &'static str) -> Self {
        Unique { used: BTreeSet::new(), sep }
    }

    /// Reserve `name` so it is never handed out.
    pub fn reserve(&mut self, name: &str) {
        self.used.insert(name.to_string());
    }

    /// Whether `name` is taken.
    pub fn contains(&self, name: &str) -> bool {
        self.used.contains(name)
    }

    pub fn get(&mut self, base: &str) -> String {
        if self.used.insert(base.to_string()) {
            return base.to_string();
        }
        (2..)
            .map(|i| format!("{base}{}{i}", self.sep))
            .find(|n| !self.used.contains(n))
            .inspect(|n| {
                self.used.insert(n.clone());
            })
            .expect("an unused name exists")
    }
}

// ---------------------------------------------------------------------------------------------
// Numbers and colors
// ---------------------------------------------------------------------------------------------

/// A number for code: at most 2 decimals, no trailing zeros, never `-0`.
pub fn num(v: f64) -> String {
    num_prec(v, 2)
}

/// A number with at most `prec` decimals, no trailing zeros, never `-0`; non-finite → 0.
pub fn num_prec(v: f64, prec: usize) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let s = format!("{v:.prec$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    if s == "-0" { "0".into() } else { s }
}

/// `24px`, or `0`.
pub fn px(v: f64) -> String {
    let n = num(v);
    if n == "0" { n } else { format!("{n}px") }
}

/// 8-bit channels of a color.
pub fn rgba8(c: Color) -> [u8; 4] {
    let ch = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [ch(c.r), ch(c.g), ch(c.b), ch(c.a)]
}

/// Alpha as a short decimal (`0.25`).
pub fn alpha(c: Color) -> String {
    num_prec(c.a.clamp(0.0, 1.0) as f64, 3)
}

/// CSS color: `#1473E6` when opaque, else `rgba(0, 0, 0, 0.25)`.
pub fn css_color(c: Color) -> String {
    let [r, g, b, a] = rgba8(c);
    if a == 255 { format!("#{r:02X}{g:02X}{b:02X}") } else { format!("rgba({r}, {g}, {b}, {})", alpha(c)) }
}

/// Multiply a color's alpha.
pub fn with_alpha(c: Color, a: f64) -> Color {
    Color { a: (c.a as f64 * a).clamp(0.0, 1.0) as f32, ..c }
}

// ---------------------------------------------------------------------------------------------
// Escaping
// ---------------------------------------------------------------------------------------------

/// HTML text content: `&`, `<`, `>`.
pub fn html_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c if c.is_control() && c != '\n' && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

/// HTML attribute value (double-quoted).
pub fn html_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// A double-quoted JS/TS string literal (JSON is valid JS).
pub fn js_string(s: &str) -> String {
    serde_json::to_string(s).expect("strings serialize")
}

/// Text safe inside a `/* … */` comment, on one line.
pub fn block_comment(s: &str) -> String {
    one_line(s).replace("*/", "* /")
}

/// Text safe inside a `//` comment.
pub fn line_comment(s: &str) -> String {
    one_line(s)
}

/// Text safe inside an HTML `<!-- … -->` comment.
pub fn html_comment(s: &str) -> String {
    one_line(s).replace("--", "- -")
}

fn one_line(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// A Swift string literal.
pub fn swift_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0' => out.push_str("\\0"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:X}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A Kotlin string literal (`$` escaped: no templates).
pub fn kotlin_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '$' => out.push_str("\\$"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers() {
        assert_eq!(words("Email field 2"), ["Email", "field", "2"]);
        assert_eq!(words("signInButton"), ["sign", "In", "Button"]);
        assert_eq!(words("HTMLParser"), ["HTMLParser"]);
        assert_eq!(kebab("Sign in — Button 🚀"), "sign-in-button");
        assert_eq!(kebab("Ünïcödé café"), "unicode-cafe");
        assert_eq!(pascal("login screen"), "LoginScreen");
        assert_eq!(camel("Email Field"), "emailField");
        assert_eq!(type_name("404 page", "Screen"), "Screen404Page");
        assert_eq!(type_name("🚀", "Screen"), "Screen");
        assert_eq!(css_var("color/action/primary", None), "--color-action-primary");
        assert_eq!(css_var("Brand.Primary 500", None), "--brand-primary-500");
        assert_eq!(kotlin_member("color/bg", None), "colorBg");
        assert_eq!(kotlin_member("in", None), "`in`");
        assert_eq!(swift_member("color/bg/surface", None), "colorBgSurface");
        // Code syntax wins on its platform only.
        let code =
            IrCodeSyntax { web: Some("var(--surface)".into()), ios: Some("Color.surface".into()), android: None };
        assert_eq!(css_var("color/bg/surface", Some(&code)), "--surface");
        assert_eq!(swift_member("color/bg/surface", Some(&code)), "surface");
        assert_eq!(kotlin_member("color/bg/surface", Some(&code)), "colorBgSurface");
        assert_eq!(swift_ident("default"), "`default`");
        assert_eq!(kotlin_ident("2xl"), "v2xl");
        assert_eq!(jsx_prop("Switch"), "switch");
        for w in ["switch", "default", "new", "delete", "class", "enum", "let", "static", "yield", "await", "eval"] {
            assert!(js_reserved(w), "{w}");
        }
        assert!(!js_reserved("label") && !js_reserved("type") && !js_reserved("of"));
        let mut u = Unique::new("-");
        assert_eq!((u.get("a"), u.get("a"), u.get("a")), ("a".into(), "a-2".into(), "a-3".into()));
        u.reserve("b");
        assert_eq!(u.get("b"), "b-2");
    }

    #[test]
    fn numbers_and_colors() {
        assert_eq!(num(24.0), "24");
        assert_eq!(num(0.126), "0.13");
        assert_eq!(num(-0.001), "0");
        assert_eq!(num(f64::NAN), "0");
        assert_eq!(px(0.0), "0");
        assert_eq!(px(12.5), "12.5px");
        assert_eq!(css_color(Color::from_hex("#1473E6").unwrap()), "#1473E6");
        assert_eq!(css_color(Color::rgba(0.0, 0.0, 0.0, 0.25)), "rgba(0, 0, 0, 0.25)");
    }

    #[test]
    fn escaping() {
        assert_eq!(html_text("a < b & \"c\""), "a &lt; b &amp; \"c\"");
        assert_eq!(html_attr("say \"hi\"\n"), "say &quot;hi&quot;&#10;");
        assert_eq!(js_string("a\"b\n</script>"), r#""a\"b\n</script>""#);
        assert_eq!(swift_string("\\(x) \"q\"\n"), r#""\\(x) \"q\"\n""#);
        assert_eq!(kotlin_string("$x \"q\""), r#""\$x \"q\"""#);
        assert_eq!(css_string("Geist \"Mono\""), r#""Geist \"Mono\"""#);
        assert_eq!(block_comment("a */ b\nc"), "a * / b c");
        assert_eq!(html_comment("a -- b"), "a - - b");
    }
}
