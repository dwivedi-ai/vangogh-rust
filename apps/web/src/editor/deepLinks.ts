import { useEffect } from "react";
import { api } from "../api";
import { errorMessage } from "../api/queries";
import { confirmAction } from "../components/ConfirmDialog";
import { navigate } from "../navigation";
import { revertRun } from "./ai/runs";
import { canvasSize, fitSelection, pendingFocus } from "./canvas/viewport";
import { asSystem } from "./doc/selectionSteps";
import type { FileSession } from "./doc/session";
import { activeSession, docSnapshot } from "./doc/useFileSync";
import { say } from "./messages";
import { useEditor } from "./store";
import { previewVersion } from "./versions/history";

/** A deliberate session switch updates this file's existing history entry.
 * Opening Back or Forward can then recover the right draft, including an
 * explicitly new conversation (session=). Passive last-session adoption
 * doesn't change the URL. */
export function useSessionLink(projectId: string | null, fileId: string, id?: string) {
  useEffect(() => {
    if (!projectId) return;
    const path = location.pathname;
    const editor = useEditor.getState();
    editor.setFile(projectId, fileId);
    if (id) editor.openSession(id);
    else if (id === "") editor.setActiveSession(null);
    return useEditor.subscribe((state, previous) => {
      if (state.sessionByFile === previous.sessionByFile || !state.sessionSettled || state.fileId !== fileId) return;
      const session = state.activeSessionId ?? "";
      if (session !== id && path === location.pathname && new URLSearchParams(location.search).get("session") === (id ?? null)) {
        navigate({ to: ".", search: s => ({ ...s, session }), replace: true });
      }
    });
  }, [projectId, fileId, id]);
}

/** A link to a layer becomes active once its page exists. Re-entering the
 * same link via history should focus it again, including in the same file. */
export function useFocusScreen(session: FileSession, screen?: string) {
  useEffect(() => {
    if (!screen) return;
    let frame: number | undefined;
    const tryFocus = () => {
      const doc = docSnapshot().doc;
      if (frame !== undefined || !doc?.get(screen) || activeSession() !== session) return;
      // Selection changes can notify subscribers synchronously.
      frame = requestAnimationFrame(() => {
        if (pendingFocus.id === screen && canvasSize.width > 10 && activeSession() === session) {
          pendingFocus.id = null;
          fitSelection();
        }
      });
      const page = doc.pageOf(screen);
      asSystem(() => {
        if (page) useEditor.getState().setPage(page);
        useEditor.getState().select([screen]);
      });
      pendingFocus.id = screen;
    };
    tryFocus();
    const off = session.subscribe(tryFocus);
    return () => {
      off();
      if (frame !== undefined) cancelAnimationFrame(frame);
      if (pendingFocus.id === screen) pendingFocus.id = null;
    };
  }, [session, screen]);
}

/** Each history entry owns its asynchronous work. Moving on before a dialog or
 * version lookup resolves must never act on the next file or rewrite its URL. */
function whenOpen(session: FileSession, key: "revert" | "version", id: string, action: (signal: AbortSignal) => Promise<void>) {
  const controller = new AbortController();
  let started = false;
  const current = () => !controller.signal.aborted && activeSession() === session && new URLSearchParams(location.search).get(key) === id;
  const tryOpen = () => {
    if (started || !current() || docSnapshot().status !== "open") return;
    started = true;
    void action(controller.signal).then(() => {
      if (current()) navigate({ to: ".", search: (s) => ({ ...s, [key]: undefined }), replace: true });
    });
  };
  tryOpen();
  const off = session.subscribe(tryOpen);
  return () => {
    controller.abort();
    off();
  };
}

export function useRevertParam(session: FileSession, runId?: string) {
  useEffect(() => {
    if (!runId) return;
    return whenOpen(session, "revert", runId, async (signal) => {
      const ok = await confirmAction({
        title: "Undo this AI run?",
        description: "Undo the canvas edits in one step. Saved files and external actions remain. Bring back the edits with ⌘Z.",
        confirmLabel: "Undo run",
        tone: "primary",
      }, signal);
      if (ok && !signal.aborted && activeSession() === session) await revertRun(runId);
    });
  }, [session, runId]);
}

export function useVersionParam(session: FileSession, versionId?: string) {
  useEffect(() => {
    if (!versionId) return;
    return whenOpen(session, "version", versionId, async (signal) => {
      try {
        const version = await api.getVersion(session.fileId, versionId);
        if (signal.aborted || activeSession() !== session) return;
        useEditor.getState().setVersionsPanel(true);
        await previewVersion(session.fileId, version);
      } catch (err) {
        if (!signal.aborted) say({ tone: "failed", text: "Couldn't open that version.", detail: errorMessage(err), ttl: 6000 });
      }
    });
  }, [session, versionId]);
}
