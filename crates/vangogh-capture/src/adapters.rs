//! The capture executable needs names only. Never link or start a runtime here.
#[path = "../../vangogh-adapters/src/environment.rs"]
mod environment;

pub(super) fn private(key: &str) -> bool {
    environment::PRIVATE
        .iter()
        .flat_map(|(_, names)| names.lines())
        .any(|s| s.strip_suffix('*').map_or(key == s, |prefix| key.starts_with(prefix)))
}
