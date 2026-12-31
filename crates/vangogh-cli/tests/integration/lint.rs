//! `vangogh lint`: findings with fixes, the project's lint.json, JSON output, and an error exit when
//! there are error-level findings.

use std::process::Command;

fn vangogh(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_vangogh")).args(args).output().expect("runs")
}

#[test]
fn lints_a_file_with_the_projects_rules() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.vangogh");
    let f = file.to_str().unwrap();
    assert!(vangogh(&["new", f]).status.success());
    let markup = r##"{"markup":"<Screen name=\"A\" device=\"phone\"><Text name=\"Hint\" x=24 y=24 size=14 fill=\"#E5E5E5\">Low contrast</Text></Screen>"}"##;
    let out = vangogh(&["exec", f, "markup.apply", markup]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));

    let out = vangogh(&["lint", f]);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(!out.status.success(), "an error-level finding fails: {text}");
    assert!(text.contains("contrast/text") && text.contains("“Hint”") && text.contains("fix: node.setFill"), "{text}");
    assert!(text.lines().last().unwrap().starts_with("health "), "{text}");

    let out = vangogh(&["lint", f, "--json", "--scope", "0:1"]); // the page
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(report["summary"]["errors"].as_u64().unwrap() >= 1);
    assert!(!vangogh(&["lint", f, "--scope", "9:9"]).status.success());

    // The project's rules, next to the file.
    std::fs::create_dir_all(dir.path().join(".vangogh/config")).unwrap();
    std::fs::write(dir.path().join(".vangogh/config/lint.json"), r#"{"rules": {"contrast/text": "off"}}"#).unwrap();
    let out = vangogh(&["lint", f]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    assert!(!String::from_utf8_lossy(&out.stdout).contains("contrast/text"));
}
