//! vangogh-bench: the performance budgets of docs/14 as runnable scenarios.
//!
//! Each [`Scenario`] builds a seeded fixture, then times one user-level action through the same
//! public APIs the server uses (the command registry → `Doc::apply`, `vangogh-io`, `vangogh-render`).
//! `budgets.toml` holds the budget per scenario; [`evaluate`] compares a run against it. The
//! binary (`cargo run -p vangogh-bench --release -- --check`) prints the table and gates CI.

pub mod alloc;
pub mod fixtures;
pub mod scenarios;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::hint::black_box;
use std::time::Instant;

/// What a scenario's samples measure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unit {
    #[serde(rename = "ms")]
    Ms,
    #[serde(rename = "MiB")]
    MiB,
}

impl Unit {
    pub fn label(self) -> &'static str {
        match self {
            Unit::Ms => "ms",
            Unit::MiB => "MiB",
        }
    }
}

/// `Full` runs the documented sizes; `Smoke` runs every scenario on a tiny fixture, to prove it
/// works (tests), not how fast it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Full,
    Smoke,
}

/// How a scenario is run.
#[derive(Debug, Clone, Copy)]
pub struct Run {
    pub mode: Mode,
}

impl Run {
    /// A fixture size: `full`, or a tiny stand-in in smoke mode.
    pub fn size(&self, full: usize) -> usize {
        match self.mode {
            Mode::Full => full,
            Mode::Smoke => (full / 1000).max(4),
        }
    }

    /// Time `routine` in milliseconds: `warmup` untimed rounds, then `iters` timed ones. Each
    /// round gets a fresh `setup()` value; setup and dropping are never timed.
    pub fn time<S, R>(
        &self,
        warmup: usize,
        iters: usize,
        mut setup: impl FnMut() -> S,
        mut routine: impl FnMut(&mut S) -> R,
    ) -> Vec<f64> {
        let (warmup, iters) = match self.mode {
            Mode::Full => (warmup, iters.max(1)),
            Mode::Smoke => (0, 2),
        };
        let mut samples = Vec::with_capacity(iters);
        for round in 0..warmup + iters {
            let mut state = setup();
            let start = Instant::now();
            let out = black_box(routine(black_box(&mut state)));
            let ms = start.elapsed().as_secs_f64() * 1e3;
            drop(out);
            drop(state);
            if round >= warmup {
                samples.push(ms);
            }
        }
        samples
    }
}

/// What one scenario run produced.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub samples: Vec<f64>,
    /// Facts about the fixture worth printing (node counts, file size, op counts).
    pub note: String,
}

/// One budgeted action.
pub struct Scenario {
    /// Key in `budgets.toml` and the `--only` name.
    pub name: &'static str,
    pub unit: Unit,
    pub run: fn(&Run) -> Outcome,
}

/// The percentile `--check` gates on. Other work on the machine only ever adds time, so the
/// fastest tenth of the rounds (the fastest round when there are fewer than ten) is what the code
/// costs; a busy machine inflates the median and p95, which are reported but don't gate. A real
/// regression slows every round, the fastest ones too.
pub const GATE_PERCENTILE: f64 = 10.0;

/// One entry of `budgets.toml`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    pub unit: Unit,
    /// The gate value ([`GATE_PERCENTILE`]) must stay at or below this.
    pub budget: f64,
    /// The docs/14 line this enforces, or how the budget was derived from it.
    pub docs14: String,
    /// What the scenario does.
    pub description: String,
    /// An open issue (e.g. "H1.R16") that explains a known miss: reported as KNOWN, not a failure.
    #[serde(default)]
    pub known: Option<String>,
}

/// The budgets shipped with this crate.
pub const BUDGETS_TOML: &str = include_str!("../budgets.toml");

pub fn parse_budgets(text: &str) -> Result<BTreeMap<String, Budget>, String> {
    toml::from_str(text).map_err(|e| format!("budgets.toml: {e}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Pass,
    /// Over budget, with no open issue: `--check` fails.
    Over,
    /// Over budget, covered by an open issue.
    Known,
}

/// A scenario's result against its budget.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Measured {
    pub name: String,
    pub unit: Unit,
    /// What the budget is checked against: the [`GATE_PERCENTILE`] of the samples.
    pub gate: f64,
    pub median: f64,
    pub p95: f64,
    pub min: f64,
    pub samples: usize,
    pub budget: f64,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub known: Option<String>,
    pub note: String,
    pub description: String,
    pub docs14: String,
}

/// Nearest-rank percentile (`p` in 0–100) of a non-empty sample set.
pub fn percentile(samples: &[f64], p: f64) -> f64 {
    let mut s = samples.to_vec();
    s.sort_by(f64::total_cmp);
    let rank = ((p / 100.0) * s.len() as f64).ceil() as usize;
    s[rank.clamp(1, s.len()) - 1]
}

pub fn evaluate(name: &str, outcome: Outcome, budget: &Budget) -> Measured {
    let gate = percentile(&outcome.samples, GATE_PERCENTILE);
    let status = match (gate <= budget.budget, &budget.known) {
        (true, _) => Status::Pass,
        (false, None) => Status::Over,
        (false, Some(_)) => Status::Known,
    };
    Measured {
        name: name.into(),
        unit: budget.unit,
        gate,
        median: percentile(&outcome.samples, 50.0),
        p95: percentile(&outcome.samples, 95.0),
        min: percentile(&outcome.samples, 0.0),
        samples: outcome.samples.len(),
        budget: budget.budget,
        status,
        known: budget.known.clone(),
        note: outcome.note,
        description: budget.description.clone(),
        docs14: budget.docs14.clone(),
    }
}

/// The machine a report was measured on (budgets are for the reference profile; numbers from
/// other machines are not normalized).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    pub cpu: String,
    pub threads: usize,
    pub os: String,
    /// 1-minute load average when the run started (Linux): other work on the machine makes the
    /// numbers noisy.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub load_avg: Option<f64>,
}

impl Machine {
    pub fn detect() -> Machine {
        let cpu = std::fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|s| s.lines().find(|l| l.starts_with("model name"))?.split(':').nth(1).map(|v| v.trim().into()))
            .unwrap_or_else(|| "unknown".into());
        Machine {
            cpu,
            threads: std::thread::available_parallelism().map_or(1, |n| n.get()),
            os: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
            load_avg: std::fs::read_to_string("/proc/loadavg").ok().and_then(|s| s.split(' ').next()?.parse().ok()),
        }
    }

    /// Busy: the load average is above half the threads, so other work competes for the cores
    /// and timings are unreliable.
    pub fn busy(&self) -> bool {
        self.load_avg.is_some_and(|l| l > self.threads as f64 / 2.0)
    }
}

/// The `--json` report.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub machine: Machine,
    /// Seconds since the Unix epoch.
    pub measured_at: u64,
    pub results: Vec<Measured>,
}

fn fmt_value(v: f64) -> String {
    if v >= 100.0 {
        format!("{v:.0}")
    } else if v >= 10.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

/// The compact table the binary prints.
pub fn table(results: &[Measured]) -> String {
    let rows: Vec<[String; 7]> = results
        .iter()
        .map(|r| {
            let unit = r.unit.label();
            let status = match (r.status, &r.known) {
                (Status::Pass, None) => "ok".to_string(),
                (Status::Pass, Some(k)) => format!("ok (drop known {k})"),
                (Status::Over, _) => "OVER".to_string(),
                (Status::Known, k) => format!("KNOWN {}", k.as_deref().unwrap_or("")),
            };
            [
                r.name.clone(),
                format!("{} {unit}", fmt_value(r.gate)),
                format!("{} {unit}", fmt_value(r.median)),
                format!("{} {unit}", fmt_value(r.p95)),
                format!("{} {unit}", fmt_value(r.budget)),
                status,
                r.note.clone(),
            ]
        })
        .collect();
    let head = ["scenario", "p10", "median", "p95", "budget", "status", "fixture"];
    let width = |i: usize| rows.iter().map(|r| r[i].chars().count()).chain([head[i].len()]).max().unwrap_or(0);
    let widths: Vec<usize> = (0..7).map(width).collect();
    let line = |cells: [&str; 7]| {
        let mut s = String::new();
        for (i, c) in cells.iter().enumerate() {
            // Numbers right-aligned, text left-aligned; the last column isn't padded.
            match i {
                6 => s.push_str(c),
                1..=4 => s.push_str(&format!("{c:>w$}  ", w = widths[i])),
                _ => s.push_str(&format!("{c:<w$}  ", w = widths[i])),
            }
        }
        s.trim_end().to_string() + "\n"
    };
    let mut out = line(head);
    for r in &rows {
        out += &line([&r[0], &r[1], &r[2], &r[3], &r[4], &r[5], &r[6]]);
    }
    out
}
