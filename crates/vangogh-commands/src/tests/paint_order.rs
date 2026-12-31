use super::*;

fn stack(t: &mut T, reverse_z: bool) -> (NodeId, [NodeId; 3]) {
    let markup = format!(
        r##"<Frame w=60 h=30 layout="horizontal" reverseZ={reverse_z}>
  <Rect absolute x=0 w=20 h=20 fill="#FF0000"/>
  <Rect absolute x=10 w=20 h=20 fill="#00FF00"/>
  <Rect absolute x=20 w=20 h=20 fill="#0000FF"/>
</Frame>"##
    );
    let frame = t.run("markup.apply", json!({ "markup": markup }))[0];
    (frame, t.doc.children(frame).try_into().unwrap())
}

#[test]
fn visual_operations_use_the_bottommost_shape_and_preserve_stacking() {
    for command in ["node.group", "node.frame", "component.create", "node.useAsMask", "boolean.create", "node.flatten"]
    {
        let mut t = T::new();
        let (frame, [top, middle, bottom]) = stack(&mut t, true);
        let fill = t.doc.get(bottom).unwrap().fills.clone();
        let mut args = json!({ "ids": [middle, top, bottom] });
        if command == "boolean.create" {
            args["op"] = json!("subtract");
        }
        let id = t.run(command, args)[0];
        if matches!(command, "node.flatten" | "boolean.create") {
            assert_eq!(t.doc.get(id).unwrap().fills, fill, "{command}");
        }
        if command != "node.flatten" {
            assert_eq!(t.doc.children(id), [bottom, middle, top], "{command}");
        }
        if command == "node.useAsMask" {
            assert!(t.doc.get(bottom).unwrap().mask.is_some());
            assert!(t.doc.get(top).unwrap().mask.is_none());
        }
        if command == "node.group" {
            t.run("node.ungroup", json!({ "ids": [id] }));
            assert_eq!(t.doc.children(frame), [top, middle, bottom]);
        }
    }
}

#[test]
fn reorder_uses_each_parents_stacking_and_never_swaps_a_blocked_selection() {
    let mut t = T::new();
    let (normal, [a, b, c]) = stack(&mut t, false);
    let (reverse, [x, y, z]) = stack(&mut t, true);
    // One end is already pinned. The other crosses the unselected middle child.
    let split = json!({ "ids": [z, c, a, x], "direction": "forward" });
    t.run("node.reorder", split);
    assert_eq!(t.doc.children(normal), [b, a, c]);
    assert_eq!(t.doc.children(reverse), [x, z, y]);
    t.run("node.reorder", json!({ "ids": [z, a], "direction": "backward" }));
    assert_eq!(t.doc.children(normal), [a, b, c]);
    assert_eq!(t.doc.children(reverse), [x, y, z]);
    for direction in ["forward", "backward", "front", "back"] {
        t.run("node.reorder", json!({ "ids": [y, b], "direction": direction }));
        match direction {
            "forward" | "front" => {
                assert_eq!(t.doc.children(normal), [a, c, b]);
                assert_eq!(t.doc.children(reverse), [y, x, z]);
                let pinned = json!({ "ids": [x, b, c, y], "direction": direction });
                assert_eq!(t.err("node.reorder", pinned), "no_op");
            }
            "backward" => {
                assert_eq!(t.doc.children(normal), [a, b, c]);
                assert_eq!(t.doc.children(reverse), [x, y, z]);
            }
            _ => {
                assert_eq!(t.doc.children(normal), [b, a, c]);
                assert_eq!(t.doc.children(reverse), [x, z, y]);
            }
        }
    }
}
