//! `vangogh find`: layers by selector and filters.

use std::process::Command;

fn vangogh(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_vangogh")).args(args).output().expect("runs")
}

#[test]
fn finds_layers_by_selector() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.vangogh");
    let f = file.to_str().unwrap();
    assert!(vangogh(&["new", f]).status.success());
    let markup = r##"{"markup":"<Screen name=\"Login\" device=\"phone\"><Text name=\"Title\" x=24 y=24 size=24>Welcome</Text><Text name=\"Hint\" x=24 y=80 size=11>Tiny</Text></Screen>"}"##;
    assert!(vangogh(&["exec", f, "markup.apply", markup]).status.success());

    let out = vangogh(&["find", f, "Screen > Text[fontSize<12]"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let lines = String::from_utf8(out.stdout).unwrap();
    assert!(lines.ends_with("\ttext\tHint\n") && lines.lines().count() == 1, "{lines}");
    // Combined with a filter: both must hold.
    let out = vangogh(&["find", f, "Text", "--name", "title", "--json"]);
    let ids: Vec<String> = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(ids.len(), 1);

    let bad = vangogh(&["find", f, "Text[colour=red]"]);
    let err = String::from_utf8_lossy(&bad.stderr);
    assert!(!bad.status.success() && err.contains("invalid selector at 5: unknown attribute `colour`"), "{err}");
}
