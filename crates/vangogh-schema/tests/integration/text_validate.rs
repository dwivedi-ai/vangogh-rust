//! `TextData::validate` and the web's mirror (`validateText`, `apps/web/src/editor/doc/richText.ts`,
//! the editor's backstop before a commit) run the same cases: `tests/fixtures/text-validate.json`
//! (H1.MIRR). `error` is a part of the message, or null for valid text.

use serde_json::Value;
use vangogh_schema::TextData;

#[test]
fn shared_validation_cases() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/text-validate.json");
    let cases: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert!(cases.len() >= 10);
    for c in &cases {
        let name = c["name"].as_str().unwrap();
        let t: TextData = serde_json::from_value(c["text"].clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
        match (t.validate(), c["error"].as_str()) {
            (Ok(()), None) => {}
            (Err(e), Some(part)) => assert!(e.to_string().contains(part), "{name}: {e:?} doesn't mention {part:?}"),
            (got, want) => panic!("{name}: got {got:?}, want error {want:?}"),
        }
    }
}
