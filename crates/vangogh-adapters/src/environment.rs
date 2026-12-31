//! Bundled adapter environment policy. Capture compiles just this data
//! without a dependency on the native runtimes.
pub const PRIVATE: &[(&str, &str)] =
    &[("claude-adapter", include_str!("claude/private-env.txt")), ("codex", include_str!("codex/private-env.txt"))];
