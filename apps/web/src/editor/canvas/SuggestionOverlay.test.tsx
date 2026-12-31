import { previewDraft, type Op, type RunState } from "@vangogh/engine";
import { render } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { DocSnapshot } from "../doc/session";
import { scene } from "../doc/test-utils";
import { useEditor } from "../store";
import { SuggestionOverlay } from "./SuggestionOverlay";

// Two pages with a layer each, both changed by the suggestion, which also adds one to each.
const doc = scene({ here: ["rectangle", { x: 10 }] });
const page = { ...doc.get("0:1")!, id: "0:2", index: "b" };
const box = (id: string, parent: string) => ({ ...doc.get("here")!, id, parent });
doc.applyLenient([{ op: "create", node: page }, { op: "create", node: box("there", "0:2") }]);
const snapshot = { doc, version: 1 } as DocSnapshot;
vi.mock("../doc/useFileSync", async (orig) => ({ ...(await orig<object>()), useDoc: (select: (s: DocSnapshot) => unknown) => select(snapshot) }));

afterEach(() => useEditor.setState({ pageId: null, reviewView: "after", aiHighlight: [] }));

it("outlines the changes on the page shown, not those on other pages", () => {
  const ops: Op[] = [
    { op: "set", id: "here", path: "opacity", value: 0.5 },
    { op: "set", id: "there", path: "opacity", value: 0.5 },
    { op: "create", node: box("new here", "0:1") },
    { op: "create", node: box("new there", "0:2") },
  ];
  const run = { info: { runId: "R", status: "awaitingReview", scope: ["here", "there"] }, ops, events: [] } as unknown as RunState;
  useEditor.setState({ pageId: "0:1", reviewView: "after", aiHighlight: ["there"] });
  const { container } = render(<SuggestionOverlay review={{ run, ops, preview: previewDraft(doc, ops) }} running={[run]} />);
  expect([...container.querySelectorAll("polygon")].map((p) => p.dataset.kind)).toEqual(["scope", "changed", "added"]);
});
