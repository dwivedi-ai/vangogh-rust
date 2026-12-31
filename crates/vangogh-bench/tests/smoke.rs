//! Every scenario runs (tiny fixtures: this proves they work, not how fast), and `budgets.toml`
//! budgets exactly the scenarios that exist.

use vangogh_bench::{
    BUDGETS_TOML, Budget, Mode, Outcome, Run, Status, alloc, evaluate, parse_budgets, percentile, scenarios, table,
};

#[global_allocator]
static ALLOC: alloc::Counting = alloc::Counting;

#[test]
fn every_scenario_runs_on_a_tiny_fixture() {
    let budgets = parse_budgets(BUDGETS_TOML).unwrap();
    let run = Run { mode: Mode::Smoke };
    let mut results = vec![];
    for s in scenarios::ALL {
        let outcome = (s.run)(&run);
        assert!(!outcome.samples.is_empty(), "{} produced no samples", s.name);
        assert!(outcome.samples.iter().all(|v| v.is_finite() && *v >= 0.0), "{}: {:?}", s.name, outcome.samples);
        results.push(evaluate(s.name, outcome, &budgets[s.name]));
    }
    let memory = results.iter().find(|r| r.name == "memory").unwrap();
    assert!(memory.median > 0.0, "a loaded document retains heap");
    let printed = table(&results);
    assert_eq!(printed.lines().count(), scenarios::ALL.len() + 1);
}

#[test]
fn budgets_name_exactly_the_scenarios() {
    let budgets = parse_budgets(BUDGETS_TOML).unwrap();
    let mut named: Vec<&str> = budgets.keys().map(String::as_str).collect();
    let mut exist: Vec<&str> = scenarios::ALL.iter().map(|s| s.name).collect();
    named.sort();
    exist.sort();
    assert_eq!(named, exist);
    for s in scenarios::ALL {
        let b = &budgets[s.name];
        assert_eq!(b.unit, s.unit, "{}: budgets.toml unit", s.name);
        assert!(b.budget > 0.0 && !b.docs14.is_empty() && !b.description.is_empty(), "{}", s.name);
        assert!(b.known.as_deref().is_none_or(|k| k.starts_with("H")), "{}: known names an issue id", s.name);
    }
}

#[test]
fn budgets_reject_unknown_fields() {
    assert!(parse_budgets("[x]\nunit = \"ms\"\nbudget = 1\ndocs14 = \"a\"\ndescription = \"b\"\nlimit = 2\n").is_err());
}

#[test]
fn status_follows_the_fastest_rounds_and_known() {
    let budget = |known: Option<&str>| Budget {
        unit: vangogh_bench::Unit::Ms,
        budget: 4.0,
        docs14: "d".into(),
        description: "d".into(),
        known: known.map(Into::into),
    };
    let outcome = |samples: &[f64]| Outcome { samples: samples.to_vec(), note: String::new() };
    // The fastest tenth decides (the fastest round, with fewer than ten): a busy machine only
    // slows rounds down, so it moves the median and p95, which are reported, not gated.
    let r = evaluate("x", outcome(&[1.0, 2.0, 3.0, 50.0]), &budget(None));
    assert_eq!((r.status, r.gate, r.median, r.p95), (Status::Pass, 1.0, 2.0, 50.0));
    let busy = evaluate("x", outcome(&[3.0, 9.0, 9.0, 9.0, 9.0, 9.0, 9.0, 9.0, 9.0, 9.0]), &budget(None));
    assert_eq!((busy.status, busy.gate, busy.median), (Status::Pass, 3.0, 9.0));
    let slower: Vec<f64> = (0..20).map(|i| if i < 2 { 3.0 } else { 9.0 }).collect();
    assert_eq!(evaluate("x", outcome(&slower), &budget(None)).gate, 3.0, "p10 of 20 = the 2nd fastest");
    let regressed: Vec<f64> = (0..20).map(|i| if i < 1 { 3.0 } else { 9.0 }).collect();
    assert_eq!(evaluate("x", outcome(&regressed), &budget(None)).status, Status::Over, "one lucky round isn't enough");
    assert_eq!(evaluate("x", outcome(&[5.0, 6.0]), &budget(None)).status, Status::Over);
    assert_eq!(evaluate("x", outcome(&[5.0, 6.0]), &budget(Some("H1.R16"))).status, Status::Known);
    assert!(table(&[evaluate("x", outcome(&[1.0]), &budget(Some("H1.R16")))]).contains("drop known H1.R16"));
    let head: Vec<String> = table(&[r]).split_whitespace().take(5).map(String::from).collect();
    assert_eq!(head, ["scenario", "p10", "median", "p95", "budget"]);
}

#[test]
fn percentiles_are_nearest_rank() {
    let s: Vec<f64> = (1..=100).map(f64::from).collect();
    assert_eq!(percentile(&s, 50.0), 50.0);
    assert_eq!(percentile(&s, 95.0), 95.0);
    assert_eq!(percentile(&s, 0.0), 1.0);
    assert_eq!(percentile(&[7.0], 95.0), 7.0);
}
