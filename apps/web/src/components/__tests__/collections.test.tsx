import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { FileMeta } from "../../api";
import { EmptyTrashDialog, trashContents } from "../EmptyTrashDialog";
import { applyFileView } from "../FilesToolbar";
import { fileMeta } from "../FileCard";
import { gridRuns } from "../FileCollection";
import { matches } from "../ProjectResources";

const file = (over: Partial<FileMeta>): FileMeta => ({
  id: "f", projectId: "p1", projectName: "Checkout", name: "Payment", createdAt: "2026-01-01T00:00:00Z", updatedAt: "2026-01-02T00:00:00Z",
  lastOpenedAt: null, starred: false, pageCount: 1, screenCount: 0, thumbnailUrl: null, ...over,
});

describe("empty trash confirmation", () => {
  it("names what goes and keeps deletion off until the count is typed", () => {
    const onConfirm = vi.fn();
    render(<EmptyTrashDialog open onOpenChange={() => {}} projects={2} files={21} onConfirm={onConfirm} />);
    screen.getByRole("dialog", { name: "Delete 23 items forever?" });
    screen.getByText(/permanently removes 2 projects and 21 files from disk\. Type 23 to confirm\./);
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Keep items" }));
    const destroy = screen.getByRole("button", { name: "Delete 23 items forever" });
    expect(destroy).toHaveProperty("disabled", true);
    const field = screen.getByLabelText("Item count");
    fireEvent.change(field, { target: { value: "22" } });
    fireEvent.keyDown(field, { key: "Enter" });
    expect(onConfirm).not.toHaveBeenCalled();
    fireEvent.change(field, { target: { value: "23" } });
    expect(destroy).toHaveProperty("disabled", false);
    fireEvent.click(destroy);
    expect(onConfirm).toHaveBeenCalledOnce();
  });

  it("describes a single kind without an empty half", () => {
    expect(trashContents(0, 1)).toBe("1 file");
    expect(trashContents(1, 0)).toBe("1 project");
  });
});

describe("file collections", () => {
  const files = [
    file({ id: "a", name: "Payment", projectId: "p1", projectName: "Checkout" }),
    file({ id: "b", name: "Marketing site", projectId: "p2", projectName: "Brand", updatedAt: "2026-01-05T00:00:00Z" }),
    file({ id: "c", name: "Settings screens", projectId: "p2", projectName: "Brand", starred: true }),
  ];

  it("searches names and projects, and narrows to a project", () => {
    expect(applyFileView(files, "name", "all", { q: "brand site" }).map((f) => f.id)).toEqual(["b"]);
    expect(applyFileView(files, "name", "all", { q: "PAY" }).map((f) => f.id)).toEqual(["a"]);
    expect(applyFileView(files, "name", "all", { project: "p2" }).map((f) => f.id)).toEqual(["b", "c"]);
    expect(applyFileView(files, "name", "starred", { project: "p2", q: "settings" }).map((f) => f.id)).toEqual(["c"]);
    expect(applyFileView(files, "lastModified", "all")[0]!.id).toBe("b");
  });

  it("describes a file by the time it is sorted by, then project and screens", () => {
    const now = Date.now();
    const viewed = file({ lastOpenedAt: new Date(now - 2 * 3_600_000).toISOString(), updatedAt: new Date(now - 3 * 86_400_000).toISOString(), screenCount: 6 });
    expect(fileMeta(viewed, "lastViewed", true)).toBe("Viewed 2h ago · Checkout · 6 screens");
    expect(fileMeta(viewed, "lastModified", false)).toBe("Edited 3d ago · 6 screens");
    expect(fileMeta(file({ updatedAt: new Date(now).toISOString() }), "lastViewed", false)).toBe("Edited just now");
  });

  it("matches every search word across fields", () => {
    expect(matches("pay btn", "Payment button", "Checkout")).toBe(false);
    expect(matches("pay check", "Payment button", "Checkout")).toBe(true);
    expect(matches("", "anything")).toBe(true);
  });
});

describe("file grid runs", () => {
  it("puts previews in the grid, then files without one as compact rows, each in sort order", () => {
    const pic = (id: string) => file({ id, thumbnailUrl: `/t/${id}` });
    const none = (id: string) => file({ id });
    const runs = gridRuns([pic("a"), none("b"), pic("c"), none("d"), none("e"), pic("f")]);
    expect(runs.map((r) => [r.compact, r.files.map((f) => f.id).join("")])).toEqual([
      [false, "acf"], [true, "bde"],
    ]);
    expect(gridRuns([none("b")]).map((r) => r.compact)).toEqual([true]);
    expect(gridRuns([pic("a")]).map((r) => r.compact)).toEqual([false]);
  });
});
