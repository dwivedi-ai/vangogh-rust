import { afterEach, describe, expect, it, vi } from "vitest";
import { api } from "../../api";
import { queryClient } from "../../api/client";
import * as dialogs from "../../components/ConfirmDialog";
import * as routing from "../ai/route";
import { anchorAt, createThread, mentionsAi, pinPosition, replyThread } from "./threads";
import { PAGE, scene } from "../doc/test-utils";

const doc = () => scene({ f: ["frame", { x: 100, y: 50, w: 400, h: 400, children: { b: ["rectangle", { x: 20, y: 30, w: 100, h: 40 }] } }] });

describe("comment anchors", () => {
  it("pins to the deepest layer under the point, as an offset from its corner", () => {
    const d = doc();
    const a = anchorAt(d, PAGE, { x: 130, y: 90 }, ["f", "b"]);
    expect(a).toEqual({ pageId: PAGE, nodeId: "b", offset: { x: 10, y: 10 }, point: { x: 130, y: 90 } });
    expect(anchorAt(d, PAGE, { x: 5, y: 5 }, null)).toEqual({ pageId: PAGE, nodeId: null, offset: null, point: { x: 5, y: 5 } });
  });

  it("follows the layer, and stays put when the layer is gone", () => {
    const d = doc();
    const a = anchorAt(d, PAGE, { x: 130, y: 90 }, ["f", "b"]);
    d.apply({ id: "t", ops: [{ op: "set", id: "b", path: "transform", value: { a: 1, b: 0, c: 0, d: 1, e: 220, f: 30 } }], actor: { type: "system" }, label: "", origin: "local", timestamp: 0 } as never);
    expect(pinPosition(d, a)).toEqual({ x: 330, y: 90 });
    d.apply({ id: "t", ops: [{ op: "delete", id: "b" }], actor: { type: "system" }, label: "", origin: "local", timestamp: 0 } as never);
    expect(pinPosition(d, a)).toEqual({ x: 130, y: 90 });
  });

  it("jumping to a thread centers its pin where it is now (H1 U8)", async () => {
    const { revealThread } = await import("./threads");
    const { canvasSize } = await import("../canvas/viewport");
    const { useEditor } = await import("../store");
    const d = doc();
    const anchor = anchorAt(d, PAGE, { x: 130, y: 90 }, ["f", "b"]);
    // The layer moved 200 px right since the pin was placed.
    d.apply({ id: "t", ops: [{ op: "set", id: "b", path: "transform", value: { a: 1, b: 0, c: 0, d: 1, e: 220, f: 30 } }], actor: { type: "system" }, label: "", origin: "local", timestamp: 0 } as never);
    Object.assign(canvasSize, { width: 1000, height: 600 });
    useEditor.setState({ pageId: PAGE, viewport: { zoom: 2, panX: 0, panY: 0 } });
    revealThread({ id: "T1", anchor } as never, d);
    // Was: centered on (130, 90), where the pin was placed — now empty space.
    expect(useEditor.getState().viewport).toMatchObject({ panX: 500 - 330 * 2, panY: 300 - 90 * 2 });
    expect(useEditor.getState().openThread).toBe("T1");
  });

  it("recognizes @ai as a word", () => {
    expect(mentionsAi("@ai make it pop")).toBe(true);
    expect(mentionsAi("thoughts, @AI?")).toBe(true);
    expect(mentionsAi("mail kai@ait.com")).toBe(false);
    expect(mentionsAi("@aimee")).toBe(false);
  });
});

describe("unavailable agent on a comment", () => {
  afterEach(() => {
    queryClient.clear();
    vi.restoreAllMocks();
  });

  it("offers to post the exact mention and reply without using a default agent", async () => {
    const route = vi.spyOn(routing, "routeForSend").mockRejectedValue(new Error("Claude offline"));
    const confirm = vi.spyOn(dialogs, "confirmAction").mockResolvedValue(true);
    const anchor = anchorAt(doc(), PAGE, { x: 1, y: 2 }, null);
    const thread = { id: "T", createdAt: "", anchor } as never;
    const create = vi.spyOn(api, "createComment").mockResolvedValue(thread);
    const reply = vi.spyOn(api, "replyComment").mockResolvedValue(thread);
    expect(await createThread("F", anchor, "@ai check")).toBe(thread);
    expect(await replyThread("F", "T", "why @AI?", "S")).toBe(true);
    expect(route).toHaveBeenLastCalledWith("F", "S");
    expect(confirm).toHaveBeenCalledTimes(2);
    expect(create).toHaveBeenCalledWith("F", { anchor, body: "@ai check", runtime: null });
    expect(reply).toHaveBeenCalledWith("F", "T", "why @AI?", null);
  });

  it("leaves the draft alone on Cancel and never asks about a plain comment", async () => {
    const route = vi.spyOn(routing, "routeForSend").mockRejectedValue(new Error("Unavailable"));
    const confirm = vi.spyOn(dialogs, "confirmAction").mockResolvedValue(false);
    const reply = vi.spyOn(api, "replyComment").mockResolvedValue({ id: "T" } as never);
    expect(await replyThread("F", "T", "@ai")).toBe(false);
    expect(reply).not.toHaveBeenCalled();
    expect(await replyThread("F", "T", "plain")).toBe(true);
    expect(route).toHaveBeenCalledOnce();
    expect(confirm).toHaveBeenCalledOnce();
  });
});
