import { useApp } from "./app";

/** Run before mounting the gates. Radix portals and the editor share the root theme. */
export function installAppearance() {
  const root = document.documentElement;
  const contrast = window.matchMedia("(prefers-contrast: more)");
  const sync = () => {
    const { theme, density } = useApp.getState();
    const mode = contrast.matches && theme === "dark" ? "dark-high-contrast" : theme;
    root.dataset.theme = mode + (density === "compact" ? " compact" : "");
  };
  sync();
  contrast.addEventListener("change", sync);
  const unsubscribe = useApp.subscribe((state, previous) => {
    if (state.theme !== previous.theme || state.density !== previous.density) sync();
  });
  return () => {
    unsubscribe();
    contrast.removeEventListener("change", sync);
  };
}
