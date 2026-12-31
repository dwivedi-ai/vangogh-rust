import { createContext, useSyncExternalStore } from "react";

// Route components and consumers in a lazy editor can update independently
// during development. Keep one shared context and subscription across both.
export type Params = { fileId: string; projectId: string; section: string };
export type Search = Partial<Record<"session" | "screen" | "node" | "version" | "revert" | "asset" | "page" | "q" | "project", string>>;

export const PageContext = createContext<{ pathname: string; params: Partial<Params>; search: Search; hash?: string }>({
  pathname: "/", params: {}, search: {},
});

const changes = new EventTarget();
export function notifyNavigation() {
  changes.dispatchEvent(new Event("navigate"));
}

function subscribe(update: () => void) {
  changes.addEventListener("navigate", update);
  window.addEventListener("popstate", update);
  window.addEventListener("hashchange", update);
  return () => {
    changes.removeEventListener("navigate", update);
    window.removeEventListener("popstate", update);
    window.removeEventListener("hashchange", update);
  };
}

export function useLocation() {
  return useSyncExternalStore(subscribe, () => location.href);
}
