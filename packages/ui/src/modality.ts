/**
 * Input modality for focus styling (C-01 §5): text fields match :focus-visible even when clicked, so
 * the root carries how focus last moved. Tab and F6 mean keyboard; a pointer press means pointer.
 * Fields draw the keyboard outline only under data-modality="keyboard" (or before any input).
 */
const KEYS = new Set(["Tab", "F6"]);
let installed = false;

/** Called once from the Button module, which every surface loads. */
export function installModality() {
  if (installed || typeof document === "undefined") return;
  installed = true;
  const root = document.documentElement;
  const set = (mode: "keyboard" | "pointer") => {
    if (root.dataset.modality !== mode) root.dataset.modality = mode;
  };
  document.addEventListener("keydown", e => { if (KEYS.has(e.key)) set("keyboard"); }, true);
  document.addEventListener("pointerdown", () => set("pointer"), true);
}
