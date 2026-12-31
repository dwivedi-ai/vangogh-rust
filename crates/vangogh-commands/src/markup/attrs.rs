//! Allowed attributes and typed readers shared by creation and patching.
use super::*;

/// Only layout attributes with a closed set of alternatives to a numeric
/// value accept bare words. Text, bindings and layer IDs keep their grammar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Keyword {
    Sizing,
    Gap,
    Limit,
}

impl Keyword {
    pub(super) fn of(name: &str) -> Option<Self> {
        match name {
            "w" | "h" | "sizingH" | "sizingV" => Some(Self::Sizing),
            "gap" => Some(Self::Gap),
            "minW" | "maxW" | "minH" | "maxH" => Some(Self::Limit),
            _ => None,
        }
    }

    pub(super) fn accepts(self, word: &str) -> bool {
        match self {
            Self::Sizing => lm::parse_sizing("size", word).is_ok(),
            Self::Gap => word == "auto",
            Self::Limit => word == "none",
        }
    }

    pub(super) fn expected(self, name: &str) -> &'static str {
        match self {
            Self::Sizing if matches!(name, "w" | "h") => "a number, fixed, hug or fill",
            Self::Sizing => "fixed, hug or fill",
            Self::Gap => "a number or auto",
            Self::Limit => "a number or none",
        }
    }
}

pub(super) struct Attrs<'a> {
    pub(super) el: &'a Element,
}

impl Attrs<'_> {
    pub(super) fn get(&self, name: &str) -> Option<&(String, Value, Pos)> {
        self.el.attrs.iter().find(|(n, _, _)| n == name)
    }
    pub(super) fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }
    pub(super) fn num(&self, name: &str) -> Result<Option<f64>, CommandError> {
        match self.get(name) {
            None => Ok(None),
            Some((_, Value::Num(v), _)) if v.is_finite() => Ok(Some(*v)),
            // Models (and people) quote numbers like HTML: x="24", w="24px".
            Some((_, Value::Str(s), _)) if quoted_num(s).is_some() => Ok(quoted_num(s)),
            Some((_, _, pos)) => Err(err(*pos, format!("{name} needs a number, e.g. {name}=24"))),
        }
    }
    /// `lineHeight` / `letterSpacing`: px (`24`, `"24px"`) or a percentage of the font size
    /// (`"150%"`); with `auto`, the word `auto` gives `Some(None)`.
    pub(super) fn length(&self, name: &str, auto: bool) -> Result<Option<Option<TextLength>>, CommandError> {
        let bad = |pos: Pos| {
            err(
                pos,
                format!(
                    "{name} needs px ({name}=24) or a percentage of the font size ({name}=\"150%\"){}",
                    if auto { ", or \"auto\"" } else { "" }
                ),
            )
        };
        match self.get(name) {
            None => Ok(None),
            Some((_, Value::Num(v), _)) if v.is_finite() => Ok(Some(Some(TextLength::Px(*v)))),
            Some((_, Value::Str(s), _)) if auto && s.trim().eq_ignore_ascii_case("auto") => Ok(Some(None)),
            Some((_, Value::Str(s), pos)) => s.parse().map(|l| Some(Some(l))).map_err(|_| bad(*pos)),
            Some((_, _, pos)) => Err(bad(*pos)),
        }
    }
    pub(super) fn str(&self, name: &str) -> Result<Option<String>, CommandError> {
        match self.get(name) {
            None => Ok(None),
            Some((_, Value::Str(s), _)) => Ok(Some(s.clone())),
            Some((_, Value::Num(v), _)) => Ok(Some(v.to_string())),
            Some((_, Value::Flag, pos)) => Err(err(*pos, format!("{name} needs a value, e.g. {name}=\"…\""))),
        }
    }
    /// `w` / `h`: a number (px), or a sizing word (fill | hug | fixed).
    pub(super) fn dim(&self, name: &str) -> Result<(Option<f64>, Option<Sizing>), CommandError> {
        let bad = |pos| err(pos, format!("{name} is a number of px, or \"fill\" / \"hug\" (auto layout sizing)"));
        match self.get(name) {
            None => Ok((None, None)),
            Some((_, Value::Num(v), _)) if v.is_finite() => Ok((Some(*v), None)),
            Some((_, Value::Str(s), pos)) => match quoted_num(s) {
                Some(v) => Ok((Some(v), None)),
                None => lm::parse_sizing(name, s).map(|size| (None, Some(size))).map_err(|_| bad(*pos)),
            },
            Some((_, _, pos)) => Err(bad(*pos)),
        }
    }
    /// A number, or "none" (= clear).
    pub(super) fn num_or_none(&self, name: &str) -> Result<Option<Option<f64>>, CommandError> {
        match self.get(name) {
            Some((_, Value::Str(s), _)) if Keyword::Limit.accepts(s) => Ok(Some(None)),
            _ => self.num(name).map(|v| v.map(Some)),
        }
    }
    pub(super) fn pos_of(&self, name: &str) -> Pos {
        self.get(name).map(|g| g.2).unwrap_or(self.el.pos)
    }
    /// Parse a named value and attach its location to any error.
    pub(super) fn parsed<T>(
        &self,
        name: &str,
        parse: impl FnOnce(&str) -> Result<T, String>,
    ) -> Result<Option<T>, CommandError> {
        self.str(name)?.as_deref().map(parse).transpose().map_err(|e| err(self.pos_of(name), e))
    }
    pub(super) fn keyword<T: serde::de::DeserializeOwned>(
        &self,
        name: &str,
        choices: &str,
    ) -> Result<Option<T>, CommandError> {
        self.parsed(name, |v| {
            T::deserialize(serde_json::Value::String(v.to_owned()))
                .map_err(|_| format!("{name} is {choices} (not {v:?})"))
        })
    }
    pub(super) fn flag(&self, name: &str) -> Result<Option<bool>, CommandError> {
        match self.get(name) {
            None => Ok(None),
            Some((_, Value::Flag, _)) => Ok(Some(true)),
            Some((_, Value::Str(s), _)) if s == "false" => Ok(Some(false)),
            Some((_, Value::Str(s), _)) if s == "true" => Ok(Some(true)),
            Some((_, _, pos)) => Err(err(*pos, format!("{name} is true or false"))),
        }
    }
}

/// `v` for a position or size that is `current` now: the outline writes them to 0.01 px, so a value
/// that reads back the same keeps the exact one (an echoed outline changes nothing, H1 R14; text
/// widths are exact to 1/64 px).
pub(super) fn echoed(v: f64, current: f64) -> f64 {
    if v == lm::rounded(current) { current } else { v }
}

pub(super) fn quoted_num(s: &str) -> Option<f64> {
    let t = s.trim();
    t.strip_suffix("px").unwrap_or(t).trim().parse::<f64>().ok().filter(|v| v.is_finite())
}

pub(super) const COMMON: &[&str] = &[
    "id",
    "name",
    "x",
    "y",
    "w",
    "h",
    "rotation",
    "fill",
    "stroke",
    "strokeWeight",
    "radius",
    "opacity",
    "blend",
    "strokeAlign",
    "strokeWeights",
    "dash",
    "join",
    "cap",
    "shadow",
    "innerShadow",
    "blur",
    "bgBlur",
    "hidden",
    "locked",
    "mask",
];

fn allowed(tag: &str) -> Option<(NodeKind, &'static [&'static str])> {
    Some(match tag {
        "Screen" => (NodeKind::Frame, &["clip", "device", "preset", "smoothing", "layoutGrid"]),
        "Frame" => (NodeKind::Frame, &["clip", "smoothing", "layoutGrid", "slot"]),
        "Component" => (NodeKind::Component, &["clip", "smoothing", "layoutGrid"]),
        "ComponentSet" => (NodeKind::ComponentSet, &["clip", "smoothing", "layoutGrid"]),
        "Instance" => (NodeKind::Instance, &["clip", "smoothing", "layoutGrid", "component"]),
        "Section" => (NodeKind::Section, &[]),
        "Slice" => (NodeKind::Slice, &[]),
        "Group" => (NodeKind::Group, &[]),
        "Rect" | "Rectangle" => (NodeKind::Rectangle, &["smoothing"]),
        "Ellipse" => (NodeKind::Ellipse, &["start", "sweep", "ratio"]),
        "Polygon" => (NodeKind::Polygon, &["points"]),
        "Star" => (NodeKind::Star, &["points", "inner"]),
        "Text" => (
            NodeKind::Text,
            &[
                "font",
                "size",
                "weight",
                "italic",
                "lineHeight",
                "letterSpacing",
                "align",
                "alignV",
                "decoration",
                "case",
                "paragraphSpacing",
                "paragraphIndent",
                "truncate",
                "maxLines",
                "features",
                "decorationStyle",
                "decorationOffset",
                "decorationThickness",
                "variations",
                "verticalTrim",
                "resize",
            ],
        ),
        "Line" => (NodeKind::Line, &["x1", "y1", "x2", "y2", "arrow", "startCap", "endCap"]),
        "Vector" => (NodeKind::Vector, &["d", "fillRule", "vertices", "segments", "startCap", "endCap"]),
        "Boolean" => (NodeKind::BooleanOp, &["op"]),
        _ => return None,
    })
}

fn known(kind: NodeKind, extra: &[&str], name: &str) -> bool {
    (COMMON.contains(&name) && !(kind == NodeKind::Line && matches!(name, "x" | "y" | "w" | "h")))
        || extra.contains(&name)
        || lm::ITEM_ATTRS.contains(&name)
        || (kind.is_frame_like() && lm::FRAME_ATTRS.contains(&name))
        || name == "parent"
}

/// Whether `<tag>` takes the attribute `name`.
pub fn takes(tag: &str, name: &str) -> bool {
    allowed(tag).is_some_and(|(kind, extra)| known(kind, extra, name))
}

impl Builder<'_, '_> {
    pub(super) fn check_attrs(&self, el: &Element) -> Result<NodeKind, CommandError> {
        let (kind, extra) = allowed(&el.tag).ok_or_else(|| {
            // A component's name written as a tag (models reach for JSX components).
            if crate::ds_names::find_component(self.ctx.doc, &el.tag).is_ok() {
                return err(
                    el.pos,
                    format!(
                        "<{0}> is a component, not a tag: place it as <Instance component=\"{0}\" …/> with the same \
                         attributes",
                        el.tag
                    ),
                );
            }
            err(
                el.pos,
                format!(
                    "unknown tag <{}>; use Screen, Frame, Group, Rect, Ellipse, Polygon, Star, Text, Line, Vector, Boolean, \
                     Instance or Component",
                    el.tag
                ),
            )
        })?;
        for (name, _, pos) in &el.attrs {
            if !known(kind, extra, name) {
                let mut list: Vec<&str> = COMMON.iter().copied().chain(extra.iter().copied()).collect();
                if kind.is_frame_like() {
                    list.extend(lm::FRAME_ATTRS);
                }
                list.extend(lm::ITEM_ATTRS);
                if kind == NodeKind::Line {
                    list.retain(|a| !matches!(*a, "x" | "y" | "w" | "h"));
                }
                return Err(err(*pos, format!("<{}> has no attribute {name:?}; it takes {}", el.tag, list.join(", "))));
            }
        }
        if el.tag != "Text" && el.text.is_some() {
            return Err(err(el.pos, "only <Text> holds text"));
        }
        if !kind.is_container() && !el.children.is_empty() {
            return Err(err(el.children[0].pos, format!("<{}> can't contain other layers", el.tag)));
        }
        Ok(kind)
    }
}
