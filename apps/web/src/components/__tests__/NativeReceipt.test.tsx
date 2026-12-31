import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { NativeReceipt, receiptGroups } from "../NativeReceipt";

// What the adapters declare for their own actions.
const files = { effect: "files", label: "Files" } as const;
const web = { effect: "web", label: "Web" } as const;

it("separates native actions from staged edits and keeps summaries inert", () => {
  const { container } = render(<NativeReceipt steps={[
    { tool: "native.webSearch", native: web, ok: true, summary: "https://example.invalid" },
    { tool: "markup_apply", ok: true, summary: "Staged total" },
    { tool: "native.fileChange", native: files, ok: true, summary: "assets/reference.svg" },
    { tool: "native.futureTool", native: { effect: "external", label: "futureTool" } as const, ok: false, summary: "No access to <img src=x>" },
  ]} />);
  fireEvent.click(screen.getByText("3 native actions · Files changed · 1 failed"));
  expect(screen.getByText("assets/reference.svg")).toBeTruthy();
  expect(screen.getByText("futureTool · Failed")).toBeTruthy();
  expect(screen.queryByText("Staged total")).toBeNull();
  expect(container.querySelector("img, a")).toBeNull();
  expect(screen.getByText("Reject and Undo only affect canvas edits.")).toBeTruthy();
});

it("never reports a refused write as a changed file", () => {
  const { rerender, container } = render(<NativeReceipt steps={[
    { tool: "native.fileChange", native: files, ok: false, summary: "Declined" },
  ]} />);
  expect(screen.getByText("1 native action · 1 failed")).toBeTruthy();
  rerender(<NativeReceipt steps={[]} />);
  expect(container.childElementCount).toBe(0);
});

it("links an explicitly saved text reference to its local immutable revision", () => {
  const pin = "asset:01K00000000000000000000000@" + "f".repeat(64);
  render(<NativeReceipt projectId="P" steps={[
    { tool: "save_reference", ok: true, summary: "Saved " + pin + " · Canvas undo keeps this file." },
  ]} />);
  fireEvent.click(screen.getByText(/Research ·/));
  const link = screen.getByRole("link", { name: /View asset/ });
  expect(link.getAttribute("href")).toBe("/projects/P?asset=" + encodeURIComponent(pin) + "#assets");
});

it("groups native actions by what survives Undo and omits empty groups", () => {
  const steps = [
    { tool: "native.fileChange", native: files, ok: true, summary: "Add assets/a.svg" },
    { tool: "native.webSearch", native: web, ok: true, summary: "query" },
    { tool: "native.fileChange", native: files, ok: false, summary: "Declined" },
  ];
  expect(receiptGroups(steps).map((g) => [g.group, g.steps.length])).toEqual([["saved", 1], ["external", 1], ["failed", 1]]);
  expect(receiptGroups(steps.slice(1, 2), true).map((g) => g.group)).toEqual(["canvas", "external"]);
  render(<NativeReceipt steps={steps.slice(0, 1)} canvasUndo />);
  fireEvent.click(screen.getByText("1 native action · Files changed"));
  expect(screen.getByRole("region", { name: "Saved · kept after Undo" }).textContent).toContain("assets/a.svg");
  expect(screen.getByRole("region", { name: "Canvas · Undo available" })).toBeTruthy();
  expect(screen.queryByRole("region", { name: "External · outside Undo" })).toBeNull();
});
