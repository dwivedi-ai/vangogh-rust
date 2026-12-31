import { toast } from "@vangogh/ui";

/*
 * A tab left open while vanGogh is updated still runs the old editor against the new server, which
 * may no longer speak its language (19 December 2026: a suggestion stayed on "Loading preview…").
 * When the tab next hears from the server it compares the editor served now with its own, and
 * reloads once that interrupts nothing. Unsent messages, a waiting review decision and the view
 * survive a reload (`draftRecovery`, `decisions`, `viewMemory`).
 */

/** The served editor this tab already reloaded for: one reload per update, whatever is served. */
const RELOADED_FOR = "vangogh.reloadedFor";
const RETRY_MS = 1000;
/** How long after the last key a message that survives the reload counts as being typed. */
const TYPING_MS = 3000;

/** A page's entry script. Its name carries a hash of the editor's code. */
const entryOf = (page: Document) => page.querySelector('script[type="module"][src]')?.getAttribute("src") ?? null;

async function servedEntry(): Promise<string | null> {
  try {
    const res = await fetch("/", { headers: { accept: "text/html" }, cache: "no-store" });
    return res.ok ? entryOf(new DOMParser().parseFromString(await res.text(), "text/html")) : null;
  } catch {
    return null; // away again: the next reconnect asks
  }
}

/** One tab's watch on its own editor. `reload` is the browser's, replaced in tests. */
export function watchForUpdate(reload: () => void) {
  let pressed = false;
  let typed: { field: Element; at: number } | null = null;
  let waiting = false;
  const unsaved = new Set<() => boolean>();

  const interrupts = (): boolean => {
    if (pressed || [...unsaved].some((busy) => busy())) return true;
    if (document.querySelector('[role="dialog"], [role="alertdialog"], [role="menu"]')) return true;
    if (!typed || document.activeElement !== typed.field) return false;
    // A value typed into a field is committed when the field is left; a message is kept as it is.
    return !typed.field.closest("[data-survives-reload]") || Date.now() - typed.at < TYPING_MS;
  };

  /** Reload this tab if the server now serves another editor: now, or when the person is free. */
  const check = async (): Promise<void> => {
    const own = entryOf(document);
    if (!own || waiting) return;
    waiting = true;
    const served = await servedEntry();
    if (!served || served === own || sessionStorage.getItem(RELOADED_FOR) === served) {
      waiting = false;
      return;
    }
    const go = () => {
      sessionStorage.setItem(RELOADED_FOR, served);
      reload();
    };
    if (!interrupts()) return go();
    toast({
      title: "vanGogh was updated",
      description: "This tab reloads when you finish what you're doing.",
      action: { label: "Reload now", onClick: go },
      duration: 0,
    });
    const timer = setInterval(() => {
      if (interrupts()) return;
      clearInterval(timer);
      go();
    }, RETRY_MS);
  };

  /** Follow what the person is doing in this tab. Returns the stop. */
  const start = (): (() => void) => {
    const listening = new AbortController();
    const on = (type: string, listener: (e: Event) => void) => addEventListener(type, listener, { capture: true, signal: listening.signal });
    on("pointerdown", () => { pressed = true; });
    for (const end of ["pointerup", "pointercancel", "blur"]) on(end, () => { pressed = false; });
    on("input", (e) => { if (e.target instanceof Element) typed = { field: e.target, at: Date.now() }; });
    on("focusout", () => { typed = null; });
    // Code this tab hasn't loaded yet is gone from the new server.
    on("vite:preloadError", () => void check());
    return () => listening.abort();
  };

  return {
    check,
    start,
    /** Hold the reload while `busy()`: changes on their way to the server. Returns the release. */
    hold: (busy: () => boolean): (() => void) => {
      unsaved.add(busy);
      return () => unsaved.delete(busy);
    },
  };
}

export const appUpdate = watchForUpdate(() => location.reload());
