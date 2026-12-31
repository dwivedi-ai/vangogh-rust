//! What the rules need that the document can't hold, supplied by the caller.
//!
//! Everything about the design itself — auto layout, variables and bindings, styles, semantics,
//! components and instances, content direction — the rules read from the document (see
//! [`crate::ds`]). What remains outside it is the machine's fonts: `reading/measure` estimates
//! characters per line from the average advance of the real font when the caller can measure it.
//! `&()` supplies nothing (a measured table of common families stands in).

/// Evidence from the glyphs emitted for one text layer. Bounds are in
/// layer coordinates. A host without shaping support supplies no evidence.
#[derive(Clone, Default)]
pub struct RenderedText {
    pub bounds: Option<vangogh_geometry::Rect>,
    pub families: Vec<String>,
    pub missing: Vec<String>,
}

/// What one end cap (an arrowhead or marker) shows in the composed image,
/// in pixels at the sampled scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CapSample {
    /// Pixels the head alone covers, apart from its shaft.
    pub footprint: u32,
    /// Footprint pixels whose final colour changes clearly without it:
    /// noticeably in every renderer.
    pub visible: u32,
    /// Footprint pixels whose change is noticeable in some renderers only.
    pub faint: u32,
}

/// Information the rules need beyond the document. Every method defaults to "none".
pub trait Provider {
    /// Page-space extent of a painted layer with its filters and children.
    /// Without it, an intervening effect prevents a positive visibility check.
    fn painted_bounds(&self, _doc: &vangogh_doc::Doc, _node: &vangogh_schema::Node) -> Option<vangogh_geometry::Rect> {
        None
    }

    /// For each end cap (layer, authored vertex), in order: what it shows in
    /// its export at `scale` device pixels per unit. `None` for an end the
    /// host cannot judge (not drawn, or pixels it cannot render).
    fn caps(
        &self,
        _doc: &vangogh_doc::Doc,
        ends: &[(vangogh_schema::NodeId, usize)],
        _scale: f32,
    ) -> Vec<Option<CapSample>> {
        vec![None; ends.len()]
    }

    fn rendered_text(&self, _node: &std::sync::Arc<vangogh_schema::Node>) -> Option<RenderedText> {
        None
    }

    /// The family this run can render, retaining an installed alias. None when
    /// the host cannot check fonts. Individual glyphs may use other families.
    fn resolved_family(&self, _family: &str, _weight: u16, _italic: bool) -> Option<String> {
        None
    }

    /// The average advance per character of running text set in `family` (em; e.g. 0.47 for
    /// Inter), measured from the real font. `None` = use [`crate::fonts::builtin_advance`].
    fn average_advance(&self, family: &str, weight: u16, italic: bool) -> Option<f64> {
        let _ = (family, weight, italic);
        None
    }
}

impl Provider for () {}
