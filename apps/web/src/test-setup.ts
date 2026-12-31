// jsdom lacks a few browser APIs Radix touches.
class RO { observe() {} unobserve() {} disconnect() {} }
(globalThis as unknown as { ResizeObserver: unknown }).ResizeObserver ??= RO;
if (!HTMLElement.prototype.setPointerCapture) {
  HTMLElement.prototype.setPointerCapture = () => {};
  HTMLElement.prototype.releasePointerCapture = () => {};
}

import { cleanup, configure } from "@testing-library/react";
import { afterEach } from "vitest";
afterEach(() => cleanup());
// `findBy…` and `waitFor` answer as soon as they can; the limit only ends a hang (the default 1 s
// also fails a test on a busy machine).
configure({ asyncUtilTimeout: 30_000 });
