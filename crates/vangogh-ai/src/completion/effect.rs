use super::{Commitment, Refusal};

/// What a step did, beyond its answer. Only what it leads to is stored, in the receipt.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Effect {
    #[default]
    None,
    Snapshot {
        view: std::sync::Arc<crate::snapshot::Observation>,
        delivered: bool,
    },
    /// The declaration recorded by a successful track_work call.
    Work(Box<Commitment>),
    /// A declaration of this work ID refused for having no check. It changed
    /// nothing and states nothing to recover.
    WorkUnmeasured(String),
    /// A refused declaration, as its author meant it.
    WorkRefused(Box<Commitment>),
    /// A `finish` refused while a declared deliverable was unmet.
    WorkOpen,
    /// A change that was refused. Only later steps can show that it was made after all.
    Refused(Box<Refusal>),
    /// A `finish` refused over problems its changes add, with every one found so far.
    Flagged(vangogh_lint::Rechecks),
    /// An accepted `finish` after that: under these rules, every flagged layer was measured again
    /// and passed, or its author answered for it. A layer that was removed or hidden did not pass.
    Settled(String),
    /// A change to the design, with the layers it made.
    Changed(Vec<vangogh_schema::NodeId>),
    /// A change the design already had.
    Unchanged,
    /// An action the runtime took itself, as its adapter described it.
    Native(crate::messages::NativeAction),
}

impl Effect {
    /// What a native step did, for its receipt; None for vanGogh's own tools.
    pub fn native(&self) -> Option<crate::messages::NativeAction> {
        match self {
            Self::Native(action) => Some(action.clone()),
            _ => None,
        }
    }
}
