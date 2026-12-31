use super::*;

fn stack(count: usize) -> (B, NodeId, Vec<NodeId>) {
    let (mut b, s) = phone();
    let ids = (0..count).map(|k| b.rect(s, &format!("Item {k}"), 0., 31. * k as f64, 40., 20., "#EEEEEE")).collect();
    (b, s, ids)
}

#[test]
fn a_partial_stack_reports_the_gap_without_exposing_or_moving_other_siblings() {
    let (b, s, kids) = stack(6);
    let doc = b.build();
    let scoped = |scope: &[NodeId]| {
        lint(&doc, Some(scope), &crate::common::scales(), &()).into_iter().filter(|f| f.rule == R).collect::<Vec<_>>()
    };
    let one = scoped(&kids[1..2]);
    assert_eq!(ids(&one), kids[1..2]);
    assert!(!one[0].message.contains("Item 0"));
    assert!(one[0].data["previous"].is_null() && one[0].data["parent"].is_null());
    assert!(one[0].fix.is_none());
    let pair = scoped(&kids[..2]);
    assert_eq!(pair[0].data["previous"], json!(kids[0]));
    assert!(pair[0].fix.is_none());
    let tail = scoped(&kids[2..]);
    assert_eq!(ids(&tail), kids[2..]);
    assert!(tail[0].fix.is_none());
    assert!(tail[1..].iter().all(|f| f.fix.is_some()));
    for f in &tail[1..] {
        let args = &f.fix.as_ref().unwrap().args;
        assert_eq!(args["start"], json!(kids[2]));
        assert!(!args.to_string().contains(&s.to_string()));
    }
    let mut updated = doc.clone();
    for f in &tail[1..] {
        apply_fix(&mut updated, f);
    }
    assert_eq!(ids(&only_default(&updated, R)), kids[1..3]);
    for id in &kids[..3] {
        assert_eq!(updated.get(*id), doc.get(*id));
    }
}

#[test]
fn every_gap_is_independent_and_batching_changes_each_layer_once_in_page_space() {
    let (mut b, s, kids) = stack(5);
    b.n(s).transform = Affine { d: 2., ..Affine::translate(10., 20.) };
    let mut doc = b.build();
    let f = check(&doc, R, &());
    assert_eq!(ids(&f), kids[1..]);
    let mut args = f[0].fix.as_ref().unwrap().args.clone();
    let mut separate = doc.clone();
    for issue in f.iter().rev() {
        let fix = issue.fix.as_ref().unwrap();
        assert_eq!(fix.command, "node.setStackGaps");
        assert_eq!(fix.args["order"], args["order"]);
        assert_eq!(fix.args["gaps"][0]["from"], 22.);
        apply_fix(&mut separate, issue);
    }
    args["gaps"] = json!(f.iter().map(|f| &f.fix.as_ref().unwrap().args["gaps"][0]).collect::<Vec<_>>());
    exec(&mut doc, "node.setStackGaps", args);
    assert_eq!(doc.document().nodes, separate.document().nodes);
    assert!(only_default(&doc, R).is_empty());
    for (k, id) in kids.iter().enumerate() {
        assert_eq!(doc.get(*id).unwrap().transform.f, 32. * k as f64);
    }
}

#[test]
fn even_a_single_gap_requires_an_unlocked_move() {
    let (mut b, s, kids) = stack(3);
    b.n(kids[2]).transform.f = 63.;
    let finding = |b: &B| only_default(&b.build(), R).pop().unwrap();
    assert_eq!(finding(&b).fix.unwrap().command, "node.setStackGaps");
    b.n(kids[2]).locked = true;
    assert!(finding(&b).fix.is_none());
    b.n(kids[2]).locked = false;
    b.n(s).locked = true;
    assert!(finding(&b).fix.is_none());
    b.n(s).locked = false;
    b.n(kids[0]).locked = true;
    assert_eq!(finding(&b).fix.unwrap().command, "node.setStackGaps");
}

#[test]
fn negative_tokens_cannot_turn_clear_stacks_into_overlapping_layers() {
    let (mut b, _, kids) = stack(3);
    b.n(kids[1]).transform.f = 21.;
    b.n(kids[2]).transform.f = 53.;
    let mut doc = b.build();
    let (vars, _) = collection(&mut doc, "Space", &["Value"]);
    variable(&mut doc, vars, "overlap", json!(-8), &["gap"]);
    let issues = check(&doc, R, &());
    assert_eq!(ids(&issues), kids[1..]);
    assert!(issues.iter().all(|f| f.fix.is_none() && f.data["suggested"].is_null()));
    variable(&mut doc, vars, "open", json!(12), &["gap"]);
    let issues = check(&doc, R, &());
    assert_eq!(ids(&issues), kids[1..2]);
    assert!(!issues[0].message.contains("-8"));
    apply_fix(&mut doc, &issues[0]);
    assert_eq!(doc.get(kids[1]).unwrap().transform.f, 32.);
    assert_eq!(doc.get(kids[2]).unwrap().transform.f, 64.);
}

#[test]
fn a_nearly_singular_parent_reports_measured_gaps_without_suggesting_wrong_moves() {
    let (mut b, s) = phone();
    let f = b.frame(s, "Rows", 0., 0., 100., 140.);
    b.n(s).transform.a = 1e-6;
    b.n(f).transform = Affine { a: 1e-6, d: 0.5, ..Affine::IDENTITY };
    for y in [0., 31., 62.] {
        b.rect(f, "Item", 0., y, 40., 20., "#EEEEEE");
    }
    let issues = check(&b.build(), R, &());
    assert_eq!(issues.len(), 2);
    assert!(issues.iter().all(|f| f.data["gap"] == 5.5 && f.fix.is_none()));
}

#[test]
fn compact_fixes_reject_stale_membership_gaps_and_locks_atomically() {
    let (mut b, s, kids) = stack(5);
    let all = check(&b.build(), R, &());
    let fix = all[0].fix.as_ref().unwrap();
    let rejected = |mut doc: Doc, args| {
        let before = doc.document().clone();
        assert!(try_exec(&mut doc, &fix.command, args).is_err());
        assert_eq!(doc.document(), &before);
    };
    for key in ["from", "before", "after", "to"] {
        let mut a = fix.args.clone();
        a["gaps"][0][key] = match key {
            "from" => json!(10.),
            "to" => json!(-1.),
            _ => json!(kids[3]),
        };
        rejected(b.build(), a);
    }
    let mut batch = fix.args.clone();
    batch["gaps"].as_array_mut().unwrap().push(all[2].fix.as_ref().unwrap().args["gaps"][0].clone());
    b.n(kids[3]).transform.f += 1.;
    rejected(b.build(), batch);
    b.n(kids[3]).transform.f -= 1.;
    b.n(kids[3]).locked = true;
    rejected(b.build(), fix.args.clone());
    let partial = only_default(&b.build(), R);
    assert!(partial[..3].iter().all(|f| f.fix.is_none()));
    assert!(partial[3].fix.is_some());
    b.n(kids[3]).locked = false;
    b.n(kids[3]).visible = false;
    rejected(b.build(), fix.args.clone());
    b.n(kids[3]).visible = true;
    // Same count and same measured gap, different downstream order.
    b.n(kids[3]).transform.f = 124.;
    b.n(kids[4]).transform.f = 93.;
    rejected(b.build(), fix.args.clone());
    b.n(kids[3]).transform.f = 93.;
    b.n(kids[4]).transform.f = 124.;
    let extra = b.rect(s, "Later", 0., 155., 40., 20., "#EEEEEE");
    rejected(b.build(), fix.args.clone());
    b.n(extra).visible = false;
    b.n(s).transform = Affine::rotate(0.2);
    rejected(b.build(), fix.args.clone());
    assert!(only_default(&b.build(), R).is_empty());
}

#[test]
fn dense_and_sparse_reports_have_constant_size_per_suggestion() {
    let (mut b, _, kids) = stack(512);
    let issues = only_default(&b.build(), R);
    assert_eq!(issues.len(), 511);
    for issue in issues {
        let fix = issue.fix.unwrap();
        assert_eq!(fix.command, "node.setStackGaps");
        assert!(fix.args.to_string().len() < 180);
    }
    for (i, id) in kids.iter().enumerate().skip(1) {
        b.n(*id).transform.f = (i * 32 - 1) as f64;
    }
    let mut doc = b.build();
    let sparse = check(&doc, R, &());
    assert_eq!(sparse.len(), 1);
    assert_eq!(sparse[0].fix.as_ref().unwrap().command, "node.setStackGaps");
    apply_fix(&mut doc, &sparse[0]);
    assert!(only_default(&doc, R).is_empty());
}
