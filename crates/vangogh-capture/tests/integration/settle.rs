//! The capture driver with real Chrome: a page that redirects on the client after load is
//! captured as the page it lands on (settling survives the navigation), and where Chrome's
//! sandbox can't start the driver requires an explicit fallback.

use std::path::{Path, PathBuf};
use std::process::Command;

fn node() -> bool {
    let ok = Command::new("node").arg("--version").output().is_ok();
    if !ok {
        eprintln!("skipped: no node");
    }
    ok
}

fn site(name: &str, files: &[(&str, &str)]) -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("vangogh-lens-settle-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    for (f, text) in files {
        let p = base.join("site").join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    (base.join("site"), base.join("out"))
}

/// The driver's `--stream` events, and whether it exited cleanly.
fn capture(site: &Path, out: &Path, routes: &str, env: &[(&str, &str)]) -> (Vec<serde_json::Value>, bool) {
    let o = Command::new("node")
        .arg(vangogh_capture::driver_path())
        .args(["capture", "--stream", "--workers", "1", "--widths", "800", "--routes", routes, "--dir"])
        .arg(site)
        .arg("--out")
        .arg(out)
        .envs(env.iter().copied())
        .output()
        .unwrap();
    let events = String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    (events, o.status.success())
}

#[test]
fn a_page_that_redirects_on_the_client_is_captured_where_it_lands() {
    if !node() {
        return;
    }
    let (site, out) = site(
        "redirect",
        &[
            (
                "index.html",
                r#"<!doctype html><html><body><p>Root page</p>
<script>addEventListener("load", () => setTimeout(() => location.replace("/en/"), 150));</script></body></html>"#,
            ),
            ("en/index.html", "<!doctype html><html><body><p>English page</p></body></html>"),
            ("other.html", "<!doctype html><html><body><p>Other page</p></body></html>"),
        ],
    );
    // `/` redirects; `/other.html` is captured after it by the same page (its listeners gone).
    let (events, ok) = capture(&site, &out, "/,/other.html", &[]);
    assert!(ok, "{events:?}");
    let kind = |k: &'static str| events.iter().filter(move |e| e["event"] == k);
    assert_eq!(kind("routeFailed").count(), 0, "{events:?}");
    assert_eq!(kind("note").count(), 0, "settled, not capped: {events:?}");
    let captured: Vec<(String, String)> = kind("capture")
        .map(|e| (e["route"].as_str().unwrap().to_string(), e["file"].as_str().unwrap().to_string()))
        .collect();
    assert_eq!(captured.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["/", "/other.html"]);
    let home = std::fs::read_to_string(out.join(&captured[0].1)).unwrap();
    assert!(home.contains("English page") && !home.contains("Root page"), "the page it landed on");
    assert!(std::fs::read_to_string(out.join(&captured[1].1)).unwrap().contains("Other page"));
    let _ = std::fs::remove_dir_all(site.parent().unwrap());
}

#[test]
fn without_a_usable_sandbox_chrome_requires_an_explicit_fallback() {
    if !node() {
        return;
    }
    let (site, out) = site("sandbox", &[("index.html", "<!doctype html><html><body><p>Hi</p></body></html>")]);
    let (_, ok) = capture(&site, &out, "/", &[("LENS_SIMULATE_NO_SANDBOX", "1"), ("LENS_ALLOW_NO_SANDBOX", "0")]);
    assert!(!ok);
    let (events, ok) = capture(&site, &out, "/", &[("LENS_SIMULATE_NO_SANDBOX", "1"), ("LENS_ALLOW_NO_SANDBOX", "1")]);
    assert!(ok, "{events:?}");
    let browser = events.iter().find(|e| e["event"] == "browser").expect("a browser event");
    assert_eq!(browser["sandbox"], false);
    assert_eq!(events.iter().filter(|e| e["event"] == "capture").count(), 1, "{events:?}");
    // Normally the sandbox is on.
    let (events, ok) = capture(&site, &out, "/", &[]);
    assert!(ok);
    assert_eq!(events.iter().find(|e| e["event"] == "browser").unwrap()["sandbox"], true);
    let _ = std::fs::remove_dir_all(site.parent().unwrap());
}
