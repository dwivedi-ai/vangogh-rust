// Generate real nested components through the editor's commands. Only the repetitive order
// lines are expanded offline, in a disposable design, after the server has stopped.
import assert from "node:assert/strict";

export async function checkoutFixture(command, count) {
  const [button] = await command("markup.apply", {
    markup: `<Frame name="Payment action" x=0 y=-120 w=144 h=48 fill="#222222">
      <Frame name="Content" x=8 y=8 w=128 h=32>
        <Frame name="Review" x=0 y=0 w=120 h=32>
          <Rect name="Receipt" x=4 y=12 w=8 h=8 fill="#FFFFFF"/>
          <Text name="Label" x=20 y=8 fill="#FFFFFF">Pay $48.00</Text>
        </Frame>
      </Frame>
    </Frame>`,
  });
  const [component] = await command("component.create", { ids: [button] });
  const screens = count / 100;
  const cols = Math.ceil(Math.sqrt(screens));
  const markup = Array.from({ length: screens }, (_, i) => {
    const x = 450 + (i % cols) * 416;
    const y = Math.floor(i / cols) * 870;
    return `<Frame name="Order ${i + 1}" x=${x} y=${y} w=390 h=842 fill="#FFFFFF">
      <Text name="Heading" x=24 y=20 size=20 weight=600>Review order ${i + 1}</Text>
      <Instance component="${component}" x=222 y=770/>
    </Frame>`;
  });
  for (let start = 0; start < screens; start += 50) {
    await command("markup.apply", { markup: markup.slice(start, start + 50).join("") });
  }
  const [mark] = await command("shape.createRectangle", {
    parent: "1:1", name: "Order divider", x: 24, y: 90, w: 342, h: 1,
  });
  return (doc) => addOrderLines(doc.nodes, count, mark, screens);
}

function addOrderLines(nodes, count, mark, screens) {
  const layers = Object.values(nodes);
  const cards = layers.filter((n) => n.kind === "frame" && n.name.startsWith("Order "));
  const label = layers.find((n) => n.name === "Heading");
  const deep = layers.find((n) => n.name === "Receipt" && !n.instanceSource);
  assert.equal(cards.length, screens);
  assert.equal(layers.filter((n) => n.kind === "instance").length, screens);
  const scattered = [];
  for (let i = 0; i < count - layers.length; i++) {
    const card = cards[i % screens];
    const line = Math.floor(i / screens);
    const row = Math.floor(line / 5);
    const column = line % 5;
    const id = "2:" + (i + 1);
    const source = column === 0 ? nodes[mark] : label;
    const fields = ["", "Item " + (row + 1), "× 1", "USD", "$" + (row % 4 + 1) + ".00"];
    nodes[id] = {
      ...source, id, parent: card.id, index: "Q" + String(line).padStart(3, "0") + "V",
      transform: { ...source.transform, e: [24, 24, 172, 234, 305][column], f: 58 + row * 36 + (column ? 8 : 0) },
      ...(column && {
        name: fields[column], size: { w: 60, h: 17 },
        text: { ...source.text, characters: fields[column], fontSize: 14, fontWeight: 400, resize: "fixed" },
      }),
    };
    if (line === 0) scattered.push(id);
  }
  assert.equal(scattered.length, screens);
  return { scattered, deep: deep.id };
}
