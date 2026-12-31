import { useContext, type ComponentProps } from "react";
import { notifyNavigation, PageContext, type Params, type Search } from "./navigationState";
export { PageContext, useLocation } from "./navigationState";

// Every page is local. URL segments are identifiers, never arbitrary destinations.
const routes = ["/", "/all-files", "/starred", "/sessions", "/trash", "/activity", "/projects/$projectId", "/settings/$section", "/files/$fileId", "/files/$fileId/screens"] as const;
export type Route = typeof routes[number];
type Target<T extends string> = T extends `${string}$${infer Tail}`
  ? { to: T; params: Record<Tail extends `${infer Param}/${string}` ? Param : Tail, string> }
  : { to: T; params?: never };

export type Destination = Target<Route | "."> & {
  search?: Search | ((current: Record<string, unknown>) => Record<string, unknown>);
  replace?: boolean;
  hash?: string;
};

export const loadEditor = () => import("./editor/EditorPage");
export const loadScreens = () => import("./pages/screens/ScreensPage");

export function matchPage(path: string): { route: Route | null; params: Partial<Params> } {
  const parts = path.replace(/\/+$/, "").split("/");
  for (const route of routes) {
    const pattern = route === "/" ? [""] : route.split("/");
    if (pattern.length !== parts.length) continue;
    const params: Partial<Params> = {};
    if (pattern.every((segment, i) => {
      if (!segment.startsWith("$")) return segment === parts[i];
      if (!parts[i]) return false;
      try {
        params[segment.slice(1) as keyof Params] = decodeURIComponent(parts[i]);
        return true;
      } catch {
        return false;
      }
    })) return { route, params };
  }
  return { route: null, params: {} };
}

function searchParams() {
  return Object.fromEntries(new URLSearchParams(location.search));
}

export function hrefFor({ to, params, search, hash }: Destination) {
  const values: Partial<Params> = params ?? {};
  const path = to === "." ? location.pathname : to.replace(/\$(\w+)/g, (_, key: keyof Params) => {
    const value = values[key];
    if (!value || value === "." || value === "..") throw Error("Missing or invalid route parameter " + key);
    return encodeURIComponent(value);
  });
  const query = new URLSearchParams(search == null && to === "." ? location.search : "");
  for (const [key, value] of Object.entries(typeof search === "function" ? search(searchParams()) : search ?? {})) {
    if (typeof value === "string") query.set(key, value);
  }
  const fragment = hash == null ? (to === "." ? location.hash : "") : hash ? "#" + encodeURIComponent(hash) : "";
  return path + (query.size ? "?" + query : "") + fragment;
}

export function navigate(destination: Destination) {
  const url = hrefFor(destination);
  if (destination.replace || url === location.pathname + location.search + location.hash) history.replaceState(history.state, "", url);
  else history.pushState({ pageKey: crypto.getRandomValues(new Uint32Array(2)).join("-") }, "", url);
  notifyNavigation();
}

export const useNavigate = () => navigate;
export function useParams<T extends keyof Params>(key: T) {
  const value = useContext(PageContext).params[key];
  if (!value) throw Error("Missing page parameter " + key);
  return value;
}
export function useHash() {
  return useContext(PageContext).hash ?? "";
}
export function useSearch() {
  return useContext(PageContext).search;
}

/** `currentWithin`: a path prefix whose pages this link leads into (the sidebar's Settings), marked current with "true". */
export type LinkProps = ComponentProps<"a"> & Destination & { currentWithin?: string };
export function Link(destination: LinkProps) {
  const { to, params, search, hash, replace, onClick, onMouseEnter, onFocus, currentWithin, ...props } = destination;
  const href = hrefFor(destination);
  const pathname = useContext(PageContext).pathname;
  const active = pathname === href.split(/[?#]/)[0];
  const within = !active && !!currentWithin && (pathname === currentWithin || pathname.startsWith(currentWithin + "/"));
  const preload = () => {
    const load = to === "/files/$fileId" ? loadEditor : to === "/files/$fileId/screens" ? loadScreens : null;
    // Surface a failed import through the page error boundary on actual navigation.
    if (load) void load().catch(() => {});
  };
  return <a {...props} href={href} aria-current={active ? "page" : within ? "true" : undefined} onMouseEnter={e => { onMouseEnter?.(e); preload(); }} onFocus={e => { onFocus?.(e); preload(); }}
    onClick={(event) => {
      onClick?.(event);
      if (event.defaultPrevented || event.button || event.ctrlKey || event.metaKey || event.altKey || event.shiftKey
        || props.download != null || (props.target && props.target !== "_self")) return;
      event.preventDefault();
      navigate(destination);
    }} />;
}
