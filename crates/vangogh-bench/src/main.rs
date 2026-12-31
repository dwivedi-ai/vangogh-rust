//! `cargo run -p vangogh-bench --release -- [--check] [--json out.json] [--only <name>]...`

use std::process::ExitCode;
use vangogh_bench::{Machine, Mode, Report, Run, Status, alloc, evaluate, parse_budgets, scenarios, table};

#[global_allocator]
static ALLOC: alloc::Counting = alloc::Counting;

const USAGE: &str = "usage: vangogh-bench [--check] [--json <out.json>] [--only <scenario>]...

Runs the docs/14 performance budgets (crates/vangogh-bench/budgets.toml) in release mode and prints
p10, median and p95 against each budget. --check exits 1 when a p10 is over budget (other work on
the machine only adds time; see the README), unless the budget names an open issue (`known`):
those print KNOWN. A scenario over budget runs once more before it counts.";

struct Args {
    check: bool,
    json: Option<String>,
    only: Vec<String>,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args { check: false, json: None, only: vec![] };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--check" => a.check = true,
            "--json" => a.json = Some(it.next().ok_or("--json needs a path")?),
            "--only" => a.only.push(it.next().ok_or("--only needs a scenario name")?),
            "-h" | "--help" => return Err(USAGE.into()),
            other => return Err(format!("unknown argument {other:?}\n\n{USAGE}")),
        }
    }
    Ok(a)
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("{msg}");
            return ExitCode::from(2);
        }
    };
    let budgets = parse_budgets(vangogh_bench::BUDGETS_TOML).expect("budgets.toml is valid (see the crate's tests)");
    let names: Vec<&str> = scenarios::ALL.iter().map(|s| s.name).collect();
    if let Some(bad) = args.only.iter().find(|o| !names.contains(&o.as_str())) {
        eprintln!("no scenario named {bad:?}; scenarios: {}", names.join(", "));
        return ExitCode::from(2);
    }
    if cfg!(debug_assertions) {
        eprintln!("warning: a debug build; budgets are for release builds (cargo run --release)");
    }
    let machine = Machine::detect();
    eprintln!("vangogh-bench on {} ({} threads)", machine.cpu, machine.threads);
    if machine.busy() {
        let load = machine.load_avg.unwrap_or_default();
        eprintln!(
            "note: machine busy (load average {load:.1} on {} threads) — timings unreliable; the gate uses each \
             scenario's fastest rounds (p10)",
            machine.threads
        );
    }
    let run = Run { mode: Mode::Full };
    let mut results = vec![];
    for s in scenarios::ALL.iter().filter(|s| args.only.is_empty() || args.only.iter().any(|o| o == s.name)) {
        eprint!("  {} …", s.name);
        let mut r = evaluate(s.name, (s.run)(&run), &budgets[s.name]);
        eprintln!(" {:.2} {}", r.gate, r.unit.label());
        if r.status == Status::Over {
            // One slow stretch (a build starting, a GC elsewhere) can cover every round: look again.
            eprint!("  {} over budget; running it again …", s.name);
            let again = evaluate(s.name, (s.run)(&run), &budgets[s.name]);
            eprintln!(" {:.2} {}", again.gate, again.unit.label());
            if again.gate < r.gate {
                r = again;
            }
        }
        results.push(r);
    }
    print!("{}", table(&results));
    if let Some(path) = &args.json {
        let measured_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let report = Report { machine, measured_at, results: results.clone() };
        let json = serde_json::to_string_pretty(&report).expect("reports serialize");
        if let Err(e) = std::fs::write(path, json + "\n") {
            eprintln!("could not write {path}: {e}");
            return ExitCode::from(2);
        }
    }
    let over: Vec<&str> = results.iter().filter(|r| r.status == Status::Over).map(|r| r.name.as_str()).collect();
    if args.check && !over.is_empty() {
        eprintln!("over budget: {}", over.join(", "));
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
