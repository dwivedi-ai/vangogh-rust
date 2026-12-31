import { RestoreScroll } from "./components/RestoreScroll";
import { SettingsPage, settingsSection } from "./pages/SettingsPage";
import { ProjectPage, projectTabs } from "./pages/ProjectPage";
import { ActivityPage, NotFoundPage } from "./pages/MiscPages";
import { loadEditor, loadScreens, matchPage, PageContext, useLocation, type Route } from "./navigation";
import { notifyNavigation } from "./navigationState";
import { AppLayout } from "./components/AppLayout";
import { CommandPalette } from "./components/CommandPalette";
import { NewFileDialog, NewProjectDialog } from "./components/CreateDialogs";
import { OpenFolderDialog } from "./components/OpenFolderDialog";
import { OpenCodebaseDialog } from "./components/OpenCodebaseDialog";
import { ImportDialog } from "./components/ImportDialog";
import { GlobalConfirm } from "./components/ConfirmDialog";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { useHotkeys } from "./lib/hotkeys";
import { HomePage, StarredPage, AllFilesPage } from "./pages/HomePage";
import { TrashPage } from "./pages/TrashPage";
import { SessionsPage } from "./pages/SessionsPage";
import { useApp } from "./state/app";
import { lazy, Suspense, useLayoutEffect, type ComponentType, type CSSProperties } from "react";

const pages: Record<Route, ComponentType> = {
  "/": HomePage,
  "/all-files": AllFilesPage,
  "/starred": StarredPage,
  "/sessions": SessionsPage,
  "/trash": TrashPage,
  "/activity": ActivityPage,
  "/projects/$projectId": ProjectPage,
  "/settings/$section": SettingsPage,
  "/files/$fileId": lazy(async () => ({ default: (await loadEditor()).EditorPage })),
  "/files/$fileId/screens": lazy(async () => ({ default: (await loadScreens()).ScreensPage })),
};

/**
 * While the editor's code loads, its shell holds the place: the top bar, the layers and inspector columns
 * and the canvas sit where the file will open, so nothing arrives late or moves (no "Loading…" flash).
 */
const editorColumns = { "--left": "var(--ui-editor-layers)", "--right": "var(--ui-editor-inspector)" } as CSSProperties;
function EditorShell() {
  return (
    <div className="editor" style={editorColumns}>
      <header className="topbar" />
      <div className="editor__body">
        <aside className="left-panel" />
        <div className="editor__center" />
        <aside className="right-panel" />
      </div>
      <span className="u-sr-only" role="status">Opening the file…</span>
    </div>
  );
}

/** Keep existing project bookmarks and accept direct /projects/id/tab links.
 * Replacing only the path leaves encoded asset names and fragments intact. */
function resolvePage(url: URL) {
  const path = url.pathname.replace(/\/+$/, "") || "/";
  let current = path === "/projects" ? "/" : path === "/settings" ? "/settings/appearance" : path;
  const tab = /^(\/projects\/[^/]+)\/([^/]+)$/.exec(path);
  if (tab && projectTabs.includes(tab[2]!)) current = tab[1]!;
  const { route, params } = matchPage(current);
  if (route === "/settings/$section") {
    params.section = settingsSection(params.section!).id;
    current = "/settings/" + params.section;
  }
  if (route && current !== path) {
    url.pathname = current;
    if (tab) url.hash = tab[2] === "files" ? "" : tab[2]!;
  }
  return { route, params, current };
}

export function Router() {
  const href = useLocation();
  const url = new URL(href);
  const { current, route, params } = resolvePage(url);
  useLayoutEffect(() => {
    const previous = history.scrollRestoration;
    history.scrollRestoration = "manual";
    return () => { history.scrollRestoration = previous; };
  }, []);
  useLayoutEffect(() => {
    if (url.href !== href && location.href === href) {
      history.replaceState(history.state, "", url);
      notifyNavigation();
    }
  }, [href, url.href]);
  const Page = route ? pages[route] : NotFoundPage;
  const setCommandOpen = useApp((s) => s.setCommandOpen);
  useHotkeys({ "Mod+k": () => setCommandOpen(!useApp.getState().commandOpen) });
  const page = (
    <ErrorBoundary label="this page" resetKeys={[url.href]} className="render-error--page">
      <Suspense fallback={route === "/files/$fileId" ? <EditorShell /> : <div role="status">Loading…</div>}>
        <Page key={current} />
        <RestoreScroll pageKey={history.state?.pageKey ?? url.href} />
      </Suspense>
    </ErrorBoundary>
  );
  return (
    <PageContext.Provider value={{ pathname: current, params, search: Object.fromEntries(url.searchParams), hash: url.hash.slice(1) }}>
      {route === "/files/$fileId" || !route ? page : <><AppLayout>{page}</AppLayout><CommandPalette /></>}
      <NewProjectDialog />
      <OpenFolderDialog />
      <OpenCodebaseDialog />
      <ImportDialog />
      <GlobalConfirm />
      <NewFileDialog />
    </PageContext.Provider>
  );
}
