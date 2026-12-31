//! A repeated view refers to its earlier PNG and cannot certify a different area.

use super::*;
use crate::{Spent, call_tool};

#[tokio::test]
async fn one_image_can_be_referenced_and_resent_only_within_its_run() {
    let (live, reg, tools) = setup();
    let provider = Provider::new(FakeProvider::new(vec![
        tool_turn(&[
            ("first", "get_snapshot", json!({"node":"1:2"})),
            ("same", "get_snapshot", json!({"node":"1:2","scale":10,"marks":false})),
            ("send", "get_snapshot", json!({"node":"1:2","resend":true})),
            ("seen", "get_snapshot", json!({"node":"1:2"})),
        ]),
        end_turn("Done."),
    ]));
    let cfg = RunConfig::new("test");
    let mut draft = Draft::new(&live);
    let outcome = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut IdGen::for_session(3, &live), "Inspect the cart.", &cfg, &mut |_| {})
        .await;
    let requests = provider.implementation::<FakeProvider>().unwrap().requests.lock().unwrap();
    let results = requests[1]["messages"].as_array().unwrap().last().unwrap()["content"].as_array().unwrap();
    let part = |i: usize| &results[i]["content"][0];
    assert_eq!(part(0)["type"], "image");
    assert_eq!(part(0), part(2));
    for i in [1, 3] {
        assert_eq!(part(i)["type"], "text");
        assert!(outcome.steps[i].ok);
        assert!(outcome.steps[i].result.contains("resend:true"));
    }
    let size = crate::snapshot::snapshot(&live, "1:2".parse().unwrap(), false, None).unwrap();
    assert_eq!((outcome.snapshots, outcome.snapshot_pixels), (2, 2 * u64::from(size.width) * u64::from(size.height)));
}

#[test]
fn the_reference_key_includes_permissions_run_and_every_view_setting() {
    let (live, reg, tools) = setup();
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(3, &live);
    let mut spent = Spent::default();
    let mut cfg = RunConfig::new("test");
    let mut call =
        |cfg: &RunConfig, name, input| call_tool(&reg, &tools, cfg, &mut draft, &mut ids, &mut spent, name, &input);
    let create = call(&cfg, "markup_apply", json!({"parent":"1:1","markup":"<Rect x=16 y=28 w=18 h=17/>"}));
    assert!(create.ok, "{}", create.result);
    let mut shot = |cfg: &RunConfig, input| call(cfg, "get_snapshot", input);
    let crop = json!({"node":"1:1","crop":"3:1","scale":1});
    for view in [
        crop.clone(),
        json!({"node":"1:1","crop":"3:1","scale":1,"padding":1}),
        json!({"node":"1:1","crop":"3:1","scale":1,"marks":true}),
        json!({"node":"1:1","crop":"3:1","scale":0.9999}),
        json!({"node":"3:1","scale":1}),
    ] {
        let image = shot(&cfg, view.clone());
        assert!(image.ok && image.image.is_some(), "{}", image.result);
        let reference = shot(&cfg, view);
        assert!(reference.ok && reference.image.is_none(), "{}", reference.result);
    }
    assert!(!shot(&cfg, json!({"node":"1:1","crop":"3:1","resend":"true"})).ok);
    assert!(!shot(&cfg, json!({"node":"1:1","crop":"1:2"})).ok);
    cfg.read_roots = Some(vec!["3:1".parse().unwrap()]);
    let denied = shot(&cfg, crop.clone());
    assert!(!denied.ok && denied.image.is_none() && !denied.result.contains("revision"), "{}", denied.result);
    cfg.read_roots = None;
    cfg.run_id = "another".into();
    assert!(shot(&cfg, crop).image.is_some());
    assert_eq!(spent.snapshots, 6);
}

#[test]
fn standalone_hosts_require_the_requested_original_even_for_a_reference() {
    let (mut live, reg, tools) = setup();
    let mut ids = IdGen::for_session(7, &live);
    let original = crate::snapshot::snapshot(&live, "1:1".parse().unwrap(), false, None).unwrap().png;
    let other = crate::snapshot::snapshot(&live, "1:2".parse().unwrap(), false, None).unwrap().png;
    let hash = vangogh_io::sha256_hex(&original);
    let input = json!({"hash":hash,"width":20,"height":20,"w":20,"h":20});
    let id = reg.exec(&mut live, &mut ids, Actor::System, "image.place", input).unwrap().1.unwrap()[0];
    let mut cfg = RunConfig::new("test");
    let mut draft = Draft::new(&live);
    let mut spent = Spent::default();
    let mut shot = |cfg: &RunConfig| {
        call_tool(&reg, &tools, cfg, &mut draft, &mut ids, &mut spent, "get_snapshot", &json!({"node":id}))
    };
    assert!(!shot(&cfg).ok);
    let blobs = tempfile::tempdir().unwrap();
    cfg.blobs = Some(blobs.path().to_owned());
    std::fs::write(blobs.path().join(&hash), &original).unwrap();
    let seen = shot(&cfg);
    assert!(seen.ok && seen.image.is_some(), "{}", seen.result);
    std::fs::write(blobs.path().join(&hash), other).unwrap();
    let damaged = shot(&cfg);
    assert!(!damaged.ok && damaged.image.is_none());
    std::fs::write(blobs.path().join(&hash), original).unwrap();
    let checked = shot(&cfg);
    assert!(checked.ok && checked.image.is_none());
    assert_eq!((spent.snapshots, spent.snapshot_pixels), (1, 1600));
}
