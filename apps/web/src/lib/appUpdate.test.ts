import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { toast } from "@vangogh/ui";
import { watchForUpdate } from "./appUpdate";

vi.mock("@vangogh/ui", async (original) => ({ ...(await original<typeof import("@vangogh/ui")>()), toast: vi.fn() }));

const reload = vi.fn();
let served = "/assets/index-old.js";
const page = (src: string) => `<!doctype html><html><head><script type="module" crossorigin src="${src}"></script></head><body></body></html>`;

const stops: (() => void)[] = [];
/** A fresh tab running the old editor. */
function tab() {
  const app = watchForUpdate(reload);
  stops.push(app.start());
  return app;
}
const type = (field: HTMLElement) => { field.focus(); field.dispatchEvent(new Event("input", { bubbles: true })); };

beforeEach(() => {
  vi.useFakeTimers();
  sessionStorage.clear();
  served = "/assets/index-old.js";
  document.head.innerHTML = `<script type="module" src="/assets/index-old.js"></script>`;
  document.body.innerHTML = `<input id="name"><div data-survives-reload><textarea id="message"></textarea></div>`;
  vi.stubGlobal("fetch", vi.fn(async () => new Response(page(served))));
});
afterEach(() => {
  for (const stop of stops.splice(0)) stop();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

describe("a tab left open while vanGogh is updated", () => {
  it("stays as it is while the server serves the same editor, or doesn't answer", async () => {
    const { check } = tab();
    await check();
    vi.stubGlobal("fetch", vi.fn(async () => { throw new TypeError("Failed to fetch"); }));
    await check();
    expect(reload).not.toHaveBeenCalled();
  });

  it("reloads at once when nothing is in progress, and only once per update", async () => {
    const { check } = tab();
    served = "/assets/index-new.js";
    await check();
    expect(reload).toHaveBeenCalledTimes(1);
    expect(toast).not.toHaveBeenCalled();
    // Whatever keeps serving a different name, the reloaded tab doesn't go round in circles.
    await tab().check();
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("waits for a typed value to be committed, and offers to reload now", async () => {
    const { check } = tab();
    served = "/assets/index-new.js";
    const name = document.querySelector<HTMLElement>("#name")!;
    type(name);
    await check();
    await vi.advanceTimersByTimeAsync(60_000);
    expect(reload).not.toHaveBeenCalled();
    expect(toast).toHaveBeenCalledTimes(1);
    expect(vi.mocked(toast).mock.calls[0]![0]).toMatchObject({ title: "vanGogh was updated", action: { label: "Reload now" }, duration: 0 });
    name.blur();
    await vi.advanceTimersByTimeAsync(1000);
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("waits for changes on their way to the server, an open dialog and a held pointer", async () => {
    const { check, hold } = tab();
    served = "/assets/index-new.js";
    let pending = true;
    const release = hold(() => pending);
    await check();
    await vi.advanceTimersByTimeAsync(2000);
    expect(reload).not.toHaveBeenCalled();
    pending = false;
    const dialog = document.body.appendChild(document.createElement("div"));
    dialog.setAttribute("role", "dialog");
    await vi.advanceTimersByTimeAsync(2000);
    expect(reload).not.toHaveBeenCalled();
    dispatchEvent(new Event("pointerdown"));
    dialog.remove();
    await vi.advanceTimersByTimeAsync(2000);
    expect(reload).not.toHaveBeenCalled();
    dispatchEvent(new Event("pointerup"));
    await vi.advanceTimersByTimeAsync(1000);
    expect(reload).toHaveBeenCalledTimes(1);
    release();
  });

  it("doesn't wait for the message box to lose focus: what is typed there survives", async () => {
    const { check } = tab();
    served = "/assets/index-new.js";
    type(document.querySelector<HTMLElement>("#message")!);
    await check();
    expect(reload).not.toHaveBeenCalled(); // mid-sentence
    await vi.advanceTimersByTimeAsync(4000);
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("checks when code it hasn't loaded yet is gone", async () => {
    tab();
    served = "/assets/index-new.js";
    dispatchEvent(new Event("vite:preloadError"));
    await vi.advanceTimersByTimeAsync(0);
    expect(reload).toHaveBeenCalled();
  });
});
