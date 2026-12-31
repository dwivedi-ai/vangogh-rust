//! Errors. Each names the token (by its slash name), the mode and the field where it applies, so
//! a person or a model can fix the input from the message alone.

/// An import, validation, resolution or export error.
///
/// `at` locates a value: `color/bg (Dark)`, `type/body (Default) fontSize`, or for DTCG input a
/// JSON location: `color.bg.$value`.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Error {
    /// The DTCG input is malformed or uses something this crate does not support.
    #[error("{at}: {message}")]
    Dtcg { at: String, message: String },
    /// The CSS input is malformed or uses something this crate does not support. `at` is the
    /// property and line: `--paper (line 31)`.
    #[error("{at}: {message}")]
    Css { at: String, message: String },
    /// The Figma variables JSON is malformed or uses something this crate does not support, or a
    /// token has no Figma variable type. `at` is a JSON location or a token name.
    #[error("{at}: {message}")]
    Figma { at: String, message: String },
    #[error("invalid name {name:?}: {reason}")]
    InvalidName { name: String, reason: String },
    /// Two of something that must be unique (`variable name`, `variable id`, `collection id`, …).
    #[error("duplicate {what} {value:?}")]
    Duplicate { what: &'static str, value: String },
    /// A collection without modes, or whose default mode is not one of them.
    #[error("collection {collection:?}: {message}")]
    Collection { collection: String, message: String },
    #[error("{variable}: no value for mode {mode:?}")]
    MissingMode { variable: String, mode: String },
    #[error("{variable}: value for unknown mode id {mode:?}")]
    UnknownMode { variable: String, mode: String },
    #[error("{at}: alias to unknown variable {target:?}")]
    UnknownAlias { at: String, target: String },
    #[error("{at}: expected {expected}, found {found}")]
    TypeMismatch { at: String, expected: String, found: String },
    #[error("{at}: {message}")]
    InvalidValue { at: String, message: String },
    /// Following aliases loops (under some combination of active modes).
    #[error("alias cycle: {}", cycle.join(" → "))]
    AliasCycle { cycle: Vec<String> },
    #[error("{variable}: invalid {platform} code syntax {value:?}: {reason}")]
    CodeSyntax { variable: String, platform: &'static str, value: String, reason: String },
    /// Two variables get the same name on a platform (`color/bg` and `color-bg` are both
    /// `--color-bg`). Rename one, or set its code syntax.
    #[error("{platform} name {name} is used by both {first} and {second}")]
    NameClash { platform: &'static str, name: String, first: String, second: String },
}

/// Several errors, one per line (how they are shown to people and models).
pub fn join(errors: &[Error]) -> String {
    errors.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n")
}
