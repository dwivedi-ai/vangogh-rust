//! The built-in rules. Each file holds one rule; the order here is the order findings of the
//! same layer are listed in.

mod arrowhead;
mod contrast;
mod default_names;
mod detached_instance;
mod duplicate_component;
mod empty_hidden;
mod measure;
mod missing_alt;
mod missing_font;
mod missing_glyphs;
mod missing_semantics;
mod off_pixel;
mod primary;
mod rtl_alignment;
mod separator;
mod spacing;
mod tap_target;
mod text_overflow;
mod type_scale;
mod unbound_color;
mod unbound_spacing;

use crate::engine::Rule;

pub(crate) use arrowhead::ID as HIDDEN_ARROWHEAD;
pub use arrowhead::{HiddenArrowhead, page_connectors};
pub use contrast::TextContrast;
pub use default_names::DefaultNames;
pub use detached_instance::DetachedInstance;
pub(crate) use detached_instance::detached_from;
pub use duplicate_component::DuplicateComponent;
pub use empty_hidden::EmptyOrHidden;
pub use measure::Measure;
pub use missing_alt::MissingAlt;
pub use missing_font::MissingFont;
pub use missing_glyphs::MissingGlyphs;
pub use missing_semantics::MissingSemantics;
pub use off_pixel::OffPixel;
pub use primary::PrimaryCount;
pub use rtl_alignment::RtlAlignment;
pub use separator::InvisibleSeparator;
pub use spacing::OffScaleSpacing;
pub use tap_target::TapTarget;
pub use text_overflow::TextOverflow;
pub use type_scale::TypeScale;
pub use unbound_color::UnboundColor;
pub use unbound_spacing::UnboundSpacing;

/// Ids of the built-in rules, in registration order.
pub const RULE_IDS: &[&str] = &[
    contrast::ID,
    tap_target::ID,
    missing_semantics::ID,
    missing_alt::ID,
    missing_font::ID,
    missing_glyphs::ID,
    spacing::ID,
    type_scale::ID,
    unbound_color::ID,
    unbound_spacing::ID,
    detached_instance::ID,
    duplicate_component::ID,
    text_overflow::ID,
    arrowhead::ID,
    rtl_alignment::ID,
    off_pixel::ID,
    empty_hidden::ID,
    default_names::ID,
    measure::ID,
    separator::ID,
    primary::ID,
];

/// Fresh instances of every built-in rule.
pub fn standard() -> Vec<Box<dyn Rule>> {
    vec![
        Box::new(TextContrast),
        Box::new(TapTarget),
        Box::new(MissingSemantics),
        Box::new(MissingAlt),
        Box::new(MissingFont),
        Box::new(MissingGlyphs),
        Box::new(OffScaleSpacing),
        Box::new(TypeScale),
        Box::new(UnboundColor),
        Box::new(UnboundSpacing),
        Box::new(DetachedInstance),
        Box::new(DuplicateComponent),
        Box::new(TextOverflow),
        Box::new(HiddenArrowhead),
        Box::new(RtlAlignment),
        Box::new(OffPixel),
        Box::new(EmptyOrHidden),
        Box::new(DefaultNames),
        Box::new(Measure),
        Box::new(InvisibleSeparator),
        Box::new(PrimaryCount),
    ]
}

/// Format a px value the way designers read it: `13`, `12.5`, `0.25`.
pub(crate) fn px(v: f64) -> String {
    let r = (v * 100.0).round() / 100.0;
    if r == r.trunc() { format!("{}", r as i64) } else { format!("{r}") }
}

/// `“name”` for messages (long names shortened).
pub(crate) fn quoted(name: &str) -> String {
    let n: String = name.chars().take(48).collect();
    if n.len() < name.len() { format!("“{}…”", n.trim_end()) } else { format!("“{n}”") }
}

/// Two decimals for JSON data.
pub(crate) fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}
