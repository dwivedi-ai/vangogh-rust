use vangogh_doc::Doc;
pub(crate) use vangogh_doc::undo_fingerprint as fingerprint;

impl super::RunEntry {
    pub(crate) fn undo_intact(&self, doc: &Doc) -> bool {
        // Older receipts with reverse operations have no proof that the
        // values or subtree about to be overwritten are still the agent's.
        self.reverse.is_empty()
            || self.undo_guard.as_ref().is_some_and(|expected| *expected == fingerprint(doc, &self.reverse))
    }

    pub(crate) fn update_undo_guard(&mut self, doc: &Doc, prior_intact: bool) {
        // A later partial accept must never authorize erasing an intervening
        // manual edit to an earlier part. Keep a non-matching guard in that case.
        self.undo_guard = Some(if prior_intact { fingerprint(doc, &self.reverse) } else { "conflict".into() });
    }
}
