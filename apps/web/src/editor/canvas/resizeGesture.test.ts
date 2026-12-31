import { afterEach, expect, it, vi } from "vitest";
import { scene } from "../doc/test-utils";

const doc = scene({
  frame: ["frame", { w: 200, h: 100, children: {
    pin: ["rectangle", { x: 160, y: 20, w: 20, h: 20, constraints: { horizontal: "max", vertical: "min" } }],
  } }],
  other: ["rectangle", { x: 250, w: 50, h: 50 }],
});

vi.mock("../doc/useFileSync", async (orig) => ({
  ...(await orig<typeof import("../doc/useFileSync")>()),
  docSnapshot: () => ({ doc }),
}));
const commit = vi.fn();
vi.mock("../doc/actions", async (orig) => ({
  ...(await orig<typeof import("../doc/actions")>()),
  run: (...args: unknown[]) => commit(...args),
}));

const { usePreview } = await import("../doc/preview");
const { beginResize, beginGroupResize } = await import("./gestures");

afterEach(() => {
  usePreview.getState().clear();
  commit.mockClear();
});

it("clears the child preview when the modifier changes or the drag is cancelled", () => {
  const drag = beginResize("frame", "e")!;
  drag.update(100, 0, { zoom: 1 });
  expect(usePreview.getState().overrides.pin?.transform?.e).toBe(260);
  drag.update(100, 0, { zoom: 1, ignoreConstraints: true });
  expect(usePreview.getState().overrides.pin).toBeUndefined();
  drag.cancel();
  expect(usePreview.getState().overrides).toEqual({});
  expect(commit).not.toHaveBeenCalled();
});

it("previews the children of selected frames but commits only the selected items", () => {
  const drag = beginGroupResize(["frame", "other"], "e")!;
  drag.update(150, 0, { zoom: 1 });
  expect(usePreview.getState().overrides.pin?.transform?.e).toBe(260);
  drag.commit();
  expect(commit).toHaveBeenCalledTimes(1);
  const [command, options] = commit.mock.calls[0]!;
  expect(command.command).toBe("node.setGeometry");
  expect(command.args.items.map((i: { id: string }) => i.id)).toEqual(["frame", "other"]);
  expect(options.clear.sort()).toEqual(["frame", "other", "pin"]);
});
