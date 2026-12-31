//! `vangogh codegen`: a layer as code, printed or written to files.

use std::process::Command;

fn vangogh(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_vangogh")).args(args).output().expect("runs")
}

#[test]
fn generates_code_for_a_layer() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.vangogh");
    let f = file.to_str().unwrap();
    assert!(vangogh(&["new", f]).status.success());
    let markup = r##"{"markup":"<Screen name=\"Login\" device=\"phone\"><Text name=\"Title\" x=24 y=24 size=24>Welcome back</Text></Screen>"}"##;
    assert!(vangogh(&["exec", f, "markup.apply", markup]).status.success());
    let tree = String::from_utf8(vangogh(&["find", f, "--kind", "screen", "--json"]).stdout).unwrap();
    let screen: Vec<String> = serde_json::from_str(&tree).unwrap();

    let out = vangogh(&["codegen", f, &screen[0], "--target", "swiftui"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let code = String::from_utf8_lossy(&out.stdout);
    assert!(code.contains("struct LoginView: View") && code.contains("Welcome back"), "{code}");

    let generated = dir.path().join("gen");
    let out = vangogh(&[
        "codegen",
        f,
        &screen[0],
        "--out",
        generated.to_str().unwrap(),
        "--options",
        r#"{"componentName":"SignIn"}"#,
    ]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(std::fs::read_to_string(generated.join("SignIn.tsx")).unwrap().contains("Welcome back"));
    assert!(generated.join("SignIn.module.css").exists());

    let bad = vangogh(&["codegen", f, "0:1"]);
    assert!(!bad.status.success() && String::from_utf8_lossy(&bad.stderr).contains("generate code for a screen"));
    assert!(!vangogh(&["codegen", f, &screen[0], "--target", "cobol"]).status.success());
}
