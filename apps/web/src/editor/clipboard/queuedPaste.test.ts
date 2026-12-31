import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { PAGE, scene } from "../doc/test-utils";

function session(fileId: string) {
  return {
    fileId,
    doc: scene({ frame: ["frame", { children: { a: ["rectangle", {}] } }], b: ["rectangle", { x: 32 }] }),
    onSyncEvent: () => () => {},
    exec: vi.fn().mockResolvedValue({ txId: "t", select: ["copy"] }),
    whenIdle: vi.fn().mockResolvedValue(undefined),
    undo: vi.fn().mockResolvedValue({ restoreSelection: ["a"] }),
  };
}

let active = session("first");
const importAsset = vi.fn();
vi.mock("../../api", async (orig) => {
  const real = await orig<typeof import("../../api")>();
  return { ...real, api: { ...real.api, importAsset } };
});
vi.mock("../doc/useFileSync", async (orig) => ({
  ...(await orig<typeof import("../doc/useFileSync")>()),
  activeSession: () => active,
  docSnapshot: () => ({ doc: active.doc }),
}));

const { buildPayload, copy, importSvg, pasteOver, pastePlacement, pasteReplace, pasteSpecial } = await import("./transfer");
const { duplicateSelection, nudgeSelection, rememberDuplicate, run, serial, smartDuplicateOffset, undo } = await import("../doc/actions");
const { usePreview } = await import("../doc/preview");
const { setImageFile } = await import("../paint/images");
const { placeImages } = await import("../paint/imageUpload");
const { useEditor } = await import("../store");

function open(fileId: string, selection: string[] = ["b"]) {
  active = session(fileId);
  setImageFile(fileId);
  useEditor.setState({ pageId: PAGE, selection, projectId: "p-" + fileId, fileId });
}

const payload = () => buildPayload(active.doc, ["a"], { id: active.fileId, doc: active.doc })!;
function gate() {
  let release!: () => void;
  const wait = new Promise<void>((resolve) => { release = resolve; });
  return { wait, release };
}

beforeEach(() => {
  open("first");
  importAsset.mockReset().mockResolvedValue({ hash: "a".repeat(64), width: 4, height: 3, mime: "image/png", bytes: 12 });
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
  usePreview.getState().clear();
});

it("replaces a same-numbered layer copied from another file without inheriting the foreign parent", async () => {
  const copied = payload();
  open("second", ["a"]);
  expect(pastePlacement(active.doc, copied, PAGE, [])).toMatchObject({ parent: PAGE });
  await pasteOver(copied);
  expect(active.exec.mock.calls[0]?.[1]).toMatchObject({ position: 1, from: copied.from });
  useEditor.setState({ selection: ["a"] });
  await pasteReplace(copied);
  expect(active.exec.mock.calls.map(([cmd]) => cmd)).toEqual(["node.paste", "node.paste", "node.delete"]);
  expect(active.exec.mock.calls[2]?.[1]).toEqual({ ids: ["a"] });
});

it("never applies a delayed command's selection, preview cleanup or duplicate offset to a reopened file", async () => {
  rememberDuplicate(["a"], ["b"]);
  expect(smartDuplicateOffset(active.doc, ["b"])).toEqual({ dx: 32, dy: 0 });
  const pending = run({ command: "node.duplicate", args: { ids: ["b"] } }, { select: true, clear: ["b"] });
  open("first");
  usePreview.getState().set({ b: { opacity: 0.5 } });
  await pending;
  expect(useEditor.getState().selection).toEqual(["b"]);
  expect(usePreview.getState().explicit.b).toEqual({ opacity: 0.5 });
  expect(smartDuplicateOffset(active.doc, ["b"])).toBeNull();
});

it("drops a delayed keyboard paste fallback after navigation", async () => {
  vi.useFakeTimers();
  copy();
  pasteSpecial("over");
  open("second", ["a"]);
  await vi.advanceTimersByTimeAsync(150);
  expect(active.exec).not.toHaveBeenCalled();
});

it("stops replace before deletion on navigation, discards stale queued work and unblocks the new file", async () => {
  const old = active;
  const { wait, release } = gate();
  old.exec.mockImplementationOnce(async () => {
    await wait;
    return { txId: "t", select: ["copy"] };
  });
  const pending = pasteReplace(payload());
  const queued = duplicateSelection();
  await vi.waitFor(() => expect(old.exec).toHaveBeenCalledTimes(1));
  open("second");
  const fresh = vi.fn().mockResolvedValue(undefined);
  const done = serial(fresh)();
  await Promise.resolve();
  const started = fresh.mock.calls.length;
  release();
  await Promise.all([pending, queued, done]);
  expect(old.exec).toHaveBeenCalledTimes(1);
  expect(active.exec).not.toHaveBeenCalled();
  expect(started).toBe(1);
  expect(useEditor.getState().selection).toEqual(["b"]);
});

it("does not flush queued arrow key repeats into a different file with the same layer IDs", async () => {
  const old = active;
  const { wait, release } = gate();
  old.exec.mockReturnValueOnce(wait);
  nudgeSelection("ArrowRight", false);
  nudgeSelection("ArrowRight", false);
  expect(old.exec).toHaveBeenCalledTimes(1);
  open("second");
  nudgeSelection("ArrowDown", false);
  release();
  await wait;
  await Promise.resolve();
  expect(active.exec).toHaveBeenCalledTimes(1);
  expect(active.exec.mock.calls[0]?.[1]).toMatchObject({ ids: ["b"], dx: 0, dy: 1 });
});

it("stops a pending undo at the session boundary", async () => {
  const old = active;
  const { wait, release } = gate();
  old.whenIdle.mockReturnValue(wait);
  const pending = undo();
  await vi.waitFor(() => expect(old.whenIdle).toHaveBeenCalled());
  open("second");
  release();
  await pending;
  expect(old.undo).not.toHaveBeenCalled();
  expect(active.undo).not.toHaveBeenCalled();
});

it.each([{ selection: [] }, { selection: ["a"] }, { selection: ["a", "b"] }])("falls back to ordinary paste for $selection and releases subsequent actions", async ({ selection }) => {
  useEditor.setState({ selection });
  await Promise.all([pasteOver(payload()), undo()]);
  expect(active.exec.mock.calls.map(([cmd]) => cmd)).toEqual(["node.paste"]);
  expect(active.undo).toHaveBeenCalledTimes(1);
});

const raster = () => new File(["image"], "image.png", { type: "image/png" });

it("does not upload or place a delayed SVG image in a different file", async () => {
  const fetch = vi.fn().mockResolvedValue({ ok: true, blob: async () => raster() });
  vi.stubGlobal("fetch", fetch);
  const pending = importSvg('<svg width="4" height="3"><image href="data:image/png;base64,AA==" width="4" height="3"/></svg>');
  expect(fetch).toHaveBeenCalledTimes(1);
  open("second");
  await pending;
  expect(importAsset).not.toHaveBeenCalled();
  expect(active.exec).not.toHaveBeenCalled();
});

it("finishes an upload only in its project, including after switching conversations", async () => {
  const pending = placeImages([raster()]);
  useEditor.setState({ activeSessionId: "another conversation" });
  await pending;
  expect(importAsset.mock.calls[0]?.[0]).toBe("p-first");
  expect(active.exec.mock.calls[0]?.[0]).toBe("image.place");
  const second = placeImages([raster()]);
  useEditor.setState({ projectId: "another project" });
  await second;
  expect(active.exec).toHaveBeenCalledTimes(1);
});
