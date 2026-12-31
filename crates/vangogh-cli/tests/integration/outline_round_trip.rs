//! The outline is the AI's view of a file and markup is how it edits one: echoing the outline back
//! through `markup.apply` must change nothing, for every kind of layer (H1 R13, R14).

use serde_json::{Value, json};
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, IdGen};

struct T {
    doc: Doc,
    ids: IdGen,
    reg: Registry,
}

impl T {
    fn run(&mut self, name: &str, args: Value) -> Vec<vangogh_schema::NodeId> {
        let (_, sel) = self
            .reg
            .exec(&mut self.doc, &mut self.ids, Actor::System, name, args)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        sel.unwrap_or_default()
    }

    fn named(&self, name: &str) -> String {
        let n = self.doc.document().nodes.values().find(|n| n.name == name).expect(name);
        n.id.to_string()
    }
}

#[test]
fn an_echoed_outline_changes_nothing() {
    let doc = Doc::new_with_page("Page 1");
    let ids = IdGen::for_session(1, &doc);
    let mut t = T { doc, ids, reg: Registry::standard() };
    let fixture = r##"<Screen name="S" device="phone">
  <Frame name="Grid" layout="grid" columns="120px" rows="hug" x=10 y=10 w=200><Rect w=20 h=20/></Frame>
  <Group name="G"><Rect x=20 y=150 w=10 h=10/><Ellipse x=40 y=150 w=10 h=10/></Group>
  <Rect name="Flipped" x=40 y=200 w=30 h=20 fill="#FF0000"/>
  <Rect name="Turned" x=40 y=250 w=30 h=20 rotation=30/>
  <Rect name="Mirrored" x=100 y=250 w=30 h=20/>
  <Ellipse x=100 y=200 w=30 h=30/>
  <Text x=10 y=300>Hello</Text>
  <Line x1=10 y1=400 x2=110 y2=450 arrow="end"/>
  <Polygon x=10 y=500 w=40 h=40 points=5/>
  <Star x=60 y=500 w=40 h=40 points=5 inner=0.4/>
  <Vector x=120 y=500 d="M0 0 L10 0 L10 10 Z" fill="#FF0000"/>
  <Boolean op="union"><Rect x=200 y=500 w=10 h=10/><Ellipse x=205 y=500 w=10 h=10/></Boolean>
</Screen>"##;
    t.run("markup.apply", json!({ "markup": fixture }));
    let screen = t.named("S");
    // A horizontal flip (written as rotation=180 before), a flip with a turn and a scale.
    t.run("node.flip", json!({"ids": [t.named("Flipped")], "axis": "horizontal"}));
    let m = t.named("Mirrored");
    let mirrored = json!({"a": -1.5, "b": 0.5, "c": 0.5, "d": 1.5, "e": 130, "f": 250});
    t.run("node.setGeometry", json!({"items": [{"id": m, "transform": mirrored}]}));
    // A vector whose path is too long to write inline (summarized as counts).
    let long: String = (1..400).map(|i| format!(" L{} {}", i, (i * 7) % 13)).collect();
    t.run("shape.createVector", json!({"parent": screen, "x": 10, "y": 600, "path": format!("M0 0{long}")}));

    let page = t.doc.pages()[0];
    let text = vangogh_ai::outline::outline(&t.doc, page, None);
    for want in ["columns=\"120px\"", "<Line ", "x1=10 y1=400 x2=110 y2=450 arrow=\"end\"", "vertices=400", "rotation="]
    {
        assert!(text.contains(want), "missing {want:?} in\n{text}");
    }
    let body = text.lines().skip(1).take_while(|l| !l.starts_with("</Page")).collect::<Vec<_>>().join("\n");
    let before = t.doc.document().clone();
    match t.reg.exec(&mut t.doc, &mut t.ids, Actor::System, "markup.apply", json!({ "markup": body })) {
        Err(e) => assert_eq!(e.code, "no_op", "{e}\n{text}"),
        Ok((applied, _)) => panic!("the echoed outline changed things: {:?}\n{text}", applied.tx.ops),
    }
    assert_eq!(t.doc.document(), &before);
}
