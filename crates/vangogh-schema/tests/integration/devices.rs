//! Which device a screen shows (H1 D4): one rule, `vangogh_schema::display_device`, for the web
//! (`apps/web/src/editor/inspector/devices.test.ts` runs the same fixture), the server and lint.

use serde::Deserialize;
use vangogh_schema::{Device, ScreenMeta, display_device};

#[derive(Deserialize)]
struct Case {
    name: String,
    screen: Option<ScreenMeta>,
    width: f64,
    device: Device,
}

#[test]
fn shared_fixtures() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/display-device.json");
    let cases: Vec<Case> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert!(cases.len() >= 10);
    for c in cases {
        assert_eq!(display_device(c.screen.as_ref(), c.width), c.device, "{}", c.name);
    }
}
