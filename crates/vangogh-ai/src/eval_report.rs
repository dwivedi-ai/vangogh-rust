//! Eval reports: many runs of each case summarized per case, and two reports compared case by
//! case. A harness change is judged by paired differences on the same cases, model and budgets,
//! not by one suite total (`docs/research/16-harness-plan.md` § 1).

use crate::evals::EvalResult;
use serde::{Deserialize, Serialize};

/// A suite run: who ran it and what each case did.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub provider: String,
    pub model: String,
    /// Runs of each case.
    pub repeat: usize,
    pub cases: Vec<CaseSummary>,
    /// Every run, in order.
    #[serde(default)]
    pub results: Vec<EvalResult>,
}

/// One case over its runs. Means are over the runs that reached the model (no setup error).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaseSummary {
    pub name: String,
    pub runs: usize,
    pub passed: usize,
    /// Runs that ended in an error before any check (fixture, provider).
    pub errors: usize,
    pub pass_rate: f64,
    pub mean_turns: f64,
    pub mean_tool_calls: f64,
    pub mean_failed_calls: f64,
    pub mean_prompt_tokens: f64,
    pub mean_output_tokens: f64,
    pub mean_duration_ms: f64,
    /// How the runs stopped, with counts (`finished`: 3, `budget: …`: 1).
    pub stops: Vec<(String, usize)>,
}

/// Summarize `results` per case, in the order cases first appear.
pub fn summarize(results: &[EvalResult]) -> Vec<CaseSummary> {
    let mut names: Vec<&str> = vec![];
    for r in results {
        if !names.contains(&r.name.as_str()) {
            names.push(&r.name);
        }
    }
    names
        .into_iter()
        .map(|name| {
            let runs: Vec<&EvalResult> = results.iter().filter(|r| r.name == name).collect();
            let ran: Vec<&&EvalResult> = runs.iter().filter(|r| r.error.is_none()).collect();
            let mean = |f: &dyn Fn(&EvalResult) -> f64| {
                if ran.is_empty() { 0.0 } else { ran.iter().map(|r| f(r)).sum::<f64>() / ran.len() as f64 }
            };
            let mut stops: Vec<(String, usize)> = vec![];
            for r in &runs {
                let stop = r.stop.clone().unwrap_or_else(|| "error".into());
                match stops.iter_mut().find(|(s, _)| *s == stop) {
                    Some((_, n)) => *n += 1,
                    None => stops.push((stop, 1)),
                }
            }
            let passed = runs.iter().filter(|r| r.passed).count();
            CaseSummary {
                name: name.to_string(),
                runs: runs.len(),
                passed,
                errors: runs.len() - ran.len(),
                pass_rate: passed as f64 / runs.len() as f64,
                mean_turns: mean(&|r| r.turns as f64),
                mean_tool_calls: mean(&|r| r.tool_calls as f64),
                mean_failed_calls: mean(&|r| r.failed_calls as f64),
                mean_prompt_tokens: mean(&|r| r.prompt_tokens as f64),
                mean_output_tokens: mean(&|r| r.output_tokens as f64),
                mean_duration_ms: mean(&|r| r.duration_ms as f64),
                stops,
            }
        })
        .collect()
}

/// One case in both reports.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaseDiff {
    pub name: String,
    pub base_pass_rate: f64,
    pub pass_rate: f64,
    pub turns: f64,
    pub tool_calls: f64,
    pub prompt_tokens: f64,
    pub duration_ms: f64,
}

impl CaseDiff {
    pub fn pass_delta(&self) -> f64 {
        self.pass_rate - self.base_pass_rate
    }
}

/// Two reports compared on the cases they share. Deltas are new − base.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub cases: Vec<CaseDiff>,
    /// Shared cases whose pass rate went up, and down.
    pub better: Vec<String>,
    pub worse: Vec<String>,
    /// Cases only one report has.
    pub only_base: Vec<String>,
    pub only_new: Vec<String>,
    /// Mean pass rate over the shared cases, base and new.
    pub base_pass_rate: f64,
    pub pass_rate: f64,
}

pub fn compare(base: &[CaseSummary], new: &[CaseSummary]) -> Comparison {
    let mut cases = vec![];
    for n in new {
        if let Some(b) = base.iter().find(|b| b.name == n.name) {
            cases.push(CaseDiff {
                name: n.name.clone(),
                base_pass_rate: b.pass_rate,
                pass_rate: n.pass_rate,
                turns: n.mean_turns - b.mean_turns,
                tool_calls: n.mean_tool_calls - b.mean_tool_calls,
                prompt_tokens: n.mean_prompt_tokens - b.mean_prompt_tokens,
                duration_ms: n.mean_duration_ms - b.mean_duration_ms,
            });
        }
    }
    let names = |s: &[CaseSummary], other: &[CaseSummary]| -> Vec<String> {
        s.iter().filter(|c| !other.iter().any(|o| o.name == c.name)).map(|c| c.name.clone()).collect()
    };
    let mean = |f: &dyn Fn(&CaseDiff) -> f64| {
        if cases.is_empty() { 0.0 } else { cases.iter().map(f).sum::<f64>() / cases.len() as f64 }
    };
    Comparison {
        better: cases.iter().filter(|c| c.pass_delta() > 1e-9).map(|c| c.name.clone()).collect(),
        worse: cases.iter().filter(|c| c.pass_delta() < -1e-9).map(|c| c.name.clone()).collect(),
        only_base: names(base, new),
        only_new: names(new, base),
        base_pass_rate: mean(&|c| c.base_pass_rate),
        pass_rate: mean(&|c| c.pass_rate),
        cases,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(name: &str, passed: bool, turns: usize, stop: Option<&str>) -> EvalResult {
        EvalResult {
            name: name.into(),
            passed,
            checks: vec![],
            summary: None,
            turns,
            input_tokens: 0,
            output_tokens: 10,
            tool_calls: turns * 2,
            failed_calls: 0,
            tool_errors: vec![],
            error: stop.is_none().then(|| "provider down".to_string()),
            duration_ms: 1000,
            model_requests: turns,
            first_change_ms: None,
            first_prompt_tokens: 0,
            prompt_tokens: 100 * turns as u64,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            stop: stop.map(str::to_string),
            requests: vec![],
        }
    }

    #[test]
    fn summaries_are_per_case_and_skip_errors_in_means() {
        let results = [
            result("a", true, 2, Some("finished")),
            result("b", false, 0, None),
            result("a", false, 4, Some("budget: reached the limit of 24 model turns")),
            result("b", true, 1, Some("finished")),
        ];
        let s = summarize(&results);
        assert_eq!(s.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        let (a, b) = (&s[0], &s[1]);
        assert_eq!((a.runs, a.passed, a.errors), (2, 1, 0));
        assert_eq!(a.pass_rate, 0.5);
        assert_eq!(a.mean_turns, 3.0);
        assert_eq!(a.stops.len(), 2);
        // The errored run counts against the pass rate but not in the means.
        assert_eq!((b.runs, b.passed, b.errors), (2, 1, 1));
        assert_eq!(b.mean_turns, 1.0);
        assert_eq!(b.stops, vec![("error".to_string(), 1), ("finished".to_string(), 1)]);
    }

    #[test]
    fn comparisons_pair_cases_and_list_flips() {
        let base = summarize(&[result("a", true, 2, Some("finished")), result("gone", true, 1, Some("finished"))]);
        let new = summarize(&[result("a", false, 3, Some("end-turn")), result("added", true, 1, Some("finished"))]);
        let c = compare(&base, &new);
        assert_eq!(c.cases.len(), 1);
        assert_eq!(c.worse, vec!["a".to_string()]);
        assert!(c.better.is_empty());
        assert_eq!(c.cases[0].turns, 1.0);
        assert_eq!(c.only_base, vec!["gone".to_string()]);
        assert_eq!(c.only_new, vec!["added".to_string()]);
        assert_eq!((c.base_pass_rate, c.pass_rate), (1.0, 0.0));
    }
}
