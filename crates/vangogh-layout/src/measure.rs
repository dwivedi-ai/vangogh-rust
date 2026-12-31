//! Intrinsic sizes of leaves (text, images with a natural size, …).

use std::fmt;
use std::sync::Arc;

use crate::style::Size;

/// What a measure function is asked: the definite border-box size on each axis when it is
/// already decided (a Fixed axis, or a size imposed by the parent such as Fill), `None` when the
/// node is free to choose (Hug).
///
/// A text node with auto width gets `width: None` (lay out on one line per paragraph, i.e.
/// max-content); with auto height it gets `width: Some(w)` (wrap at `w`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MeasureInput {
    /// Definite width, if decided.
    pub width: Option<f64>,
    /// Definite height, if decided.
    pub height: Option<f64>,
}

/// A measured leaf: its natural size and baselines.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Measured {
    /// Natural size. On axes that were given in [`MeasureInput`] the engine uses the given value
    /// instead.
    pub size: Size,
    /// Distance from the top edge to the first baseline, if the content has one.
    pub first_baseline: Option<f64>,
    /// Distance from the top edge to the last baseline, if the content has one.
    pub last_baseline: Option<f64>,
}

impl Measured {
    /// A measurement without baselines.
    pub fn size(width: f64, height: f64) -> Self {
        Self { size: Size::new(width, height), first_baseline: None, last_baseline: None }
    }

    pub(crate) fn sanitized(mut self) -> Self {
        fn nn(v: f64) -> f64 {
            if v.is_finite() && v > 0.0 { v } else { 0.0 }
        }
        self.size.width = nn(self.size.width);
        self.size.height = nn(self.size.height);
        self.first_baseline = self.first_baseline.filter(|b| b.is_finite());
        self.last_baseline = self.last_baseline.filter(|b| b.is_finite());
        self
    }
}

/// A measure callback. It must be a pure function of its input and of the content it captured:
/// results are cached per node until the measure is replaced ([`crate::LayoutTree::set_measure`]).
pub type MeasureFn = Arc<dyn Fn(MeasureInput) -> Measured + Send + Sync>;

/// How a leaf gets its intrinsic size.
#[derive(Clone)]
pub enum Measure {
    /// A size that does not depend on the available space (images, icons, test fixtures).
    Static(Measured),
    /// A callback, e.g. text measurement that wraps at the given width.
    Func(MeasureFn),
}

impl Measure {
    /// Wrap a closure.
    pub fn func(f: impl Fn(MeasureInput) -> Measured + Send + Sync + 'static) -> Self {
        Measure::Func(Arc::new(f))
    }

    pub(crate) fn call(&self, input: MeasureInput) -> Measured {
        match self {
            Measure::Static(m) => *m,
            Measure::Func(f) => f(input),
        }
        .sanitized()
    }
}

impl fmt::Debug for Measure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Measure::Static(m) => f.debug_tuple("Static").field(m).finish(),
            Measure::Func(_) => f.write_str("Func(..)"),
        }
    }
}
