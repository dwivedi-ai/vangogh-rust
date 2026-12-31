import { useLayoutEffect } from "react";

// The sidebar layout scrolls its main element. Remember positions per history
// entry, including two visits to the same URL. The browser owns new-tab loads.
const positions = new Map<string, number>();

export function RestoreScroll({ pageKey }: { pageKey: string }) {
  useLayoutEffect(() => {
    const main = document.getElementById("main");
    if (!main) return;
    const top = positions.get(pageKey) ?? 0;
    let restoring = true;
    const stop = () => {
      restoring = false;
      observer.disconnect();
    };
    const restore = () => {
      if (!restoring) return;
      main.scrollTop = top;
      if (main.scrollTop >= top - 1) stop();
    };
    const save = () => {
      if (restoring) return;
      positions.delete(pageKey);
      positions.set(pageKey, main.scrollTop);
      if (positions.size > 100) positions.delete(positions.keys().next().value!);
    };
    // When the list is still loading the browser clamps scrollTop. Retry as
    // content appears, unless the person starts scrolling independently.
    const observer = new MutationObserver(restore);
    restore();
    if (restoring) observer.observe(main, { childList: true, subtree: true });
    const interactions = ["wheel", "pointerdown", "touchstart", "keydown"];
    for (const name of interactions) main.addEventListener(name, stop, { passive: true });
    main.addEventListener("scroll", save);
    return () => {
      stop();
      for (const name of interactions) main.removeEventListener(name, stop);
      main.removeEventListener("scroll", save);
    };
  }, [pageKey]);
  return null;
}
