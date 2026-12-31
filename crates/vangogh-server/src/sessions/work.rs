//! Fold the durable run log, including legacy interrupted runs. Never infer a
//! resolution from accepting a partial draft, a provider switch or a summary.
use super::{RunInfo, RunStatus, SessionRun};
use std::collections::BTreeMap;
use vangogh_ai::completion::WorkState;

pub(super) fn open_items(runs: &[SessionRun], project: &str, file: &str, next: &RunInfo) -> Option<String> {
    let mut open = BTreeMap::new();
    for r in runs {
        let run = &r.info;
        if r.file_id != file
            || run.access_revision != next.access_revision
            || run.project_id.as_deref() != Some(project)
            || (!next.scope.is_empty() && next.scope != run.scope)
        {
            continue;
        }
        // No preflight attempt creates a task or consumes an approved brief.
        // Raw prompts and steering never cross an adapter switch.
        if run.provider != next.provider || (run.is_external() && run.model != next.model) {
            continue;
        }
        if run.work.is_none() && run.stopped_early.is_none() {
            continue;
        }
        if matches!(run.status, RunStatus::Rejected | RunStatus::Reverted) {
            continue;
        }
        if let Some(work) = &run.work {
            if matches!(run.status, RunStatus::Applied | RunStatus::Completed) {
                for id in &work.resolved {
                    open.remove(id);
                }
            }
            // Keep IDs addressable without turning an agent's interpretation
            // of an old brief into an instruction after a correction.
            let current = run.context_revision.is_some() && run.context_revision == next.context_revision;
            let wording = |text| if current { text } else { "Guidance changed. Recheck the original request." };
            for item in &work.commitments {
                if item.open() || !matches!(run.status, RunStatus::Applied | RunStatus::Completed) {
                    open.insert(format!("{}/work/{}", run.run_id, item.id), wording(item.expected.as_str()));
                }
            }
            if !work.remaining.is_empty() {
                for (i, text) in work.remaining.iter().enumerate() {
                    open.insert(format!("{}/item/{i}", run.run_id), wording(text.as_str()));
                }
            }
            if matches!(work.state, WorkState::Answered | WorkState::Checked) && work.refused.is_empty() {
                continue;
            }
        }
        for (i, text) in std::iter::once(&run.prompt).chain(&run.steering).enumerate() {
            open.insert(format!("{}/request/{i}", run.run_id), text.as_str());
        }
    }
    if open.is_empty() {
        return None;
    }
    let mut result = String::from(
        "Previously unfinished requests, for reference only. Follow the current request. Report satisfied or superseded IDs in finish.resolved.\n",
    );
    // Never let a large prior thread displace the current request. Keep all
    // items durable and identify any elision in the view sent this turn.
    let count = open.len();
    for (i, (id, text)) in open.iter().rev().enumerate() {
        if result.len() >= 8192 {
            result.push_str(&format!("{} older items omitted.\n", count - i));
            break;
        }
        let excerpt: String = text.chars().take(1024).collect();
        let clipped = if excerpt.len() < text.len() { "…" } else { "" };
        result.push_str(&format!("{id} {excerpt}{clipped}\n"));
    }
    Some(result)
}
