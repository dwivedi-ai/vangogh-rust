import { useDoc } from "../doc/useFileSync";
import { Spinner } from "@vangogh/ui";
import { IconArrowUp, IconClose } from "@vangogh/ui/icons";
import { useEffect, useState } from "react";
import { useRecheckAgent, useSessions } from "../../api/queries";
import { RuntimeHistory, useRuntimeChoice } from "../../components/ModelSelect";
import { providerKey } from "../../state/app";
import { ModeMenu, useCanvasMode, useModeOverride } from "./CanvasMode";
import { ComposerAttachments } from "./ComposerAttachments";
import { composerStatus, ComposerStatus } from "./ComposerStatus";
import { imageFiles, readyHashes, useComposerDraft, type ScopeChoice } from "./composerImages";
import { RuntimeTrigger, useRuntimePopover } from "./RuntimeTrigger";
import { ScopeMenu } from "./ScopeMenu";
import { navigate } from "../../navigation";
import { askAi } from "./runs";
import { useEditor } from "../store";

/** Quick Prompt keeps its own one-request mode, apart from every session draft. */
const QUICK_SURFACE = "quick-prompt";

/** ⌘↵ prompt bar: asks AI to change the current selection, in the active session (docs/16 § 4). */
export function QuickPrompt() {
  const open = useEditor((s) => s.quickPromptOpen);
  return open ? <PromptHistory /> : null;
}

function PromptHistory() {
  const sessions = useSessions(useEditor((s) => s.projectId) ?? undefined);
  const activeId = useEditor((s) => s.activeSessionId);
  const name = sessions.data?.find((x) => x.id === activeId)?.name;
  return <RuntimeHistory value={sessions.data ?? []}><Prompt name={name} /></RuntimeHistory>;
}

function Prompt({ name }: { name?: string }) {
  const selection = useEditor((s) => s.selection);
  const selectedName = useDoc((s) => (selection.length === 1 ? s.doc?.get(selection[0]!)?.name : undefined));
  const pageId = useEditor((s) => s.pageId);
  const setOpen = useEditor((s) => s.setQuickPrompt);
  const [text, setText] = useState("");
  const [sending, setSending] = useState(false);
  // Quick Prompt keeps its own scope: the selection unless the person widens it.
  const [picked, setPicked] = useState<ScopeChoice>("selection");
  const choice: ScopeChoice = picked === "selection" && !selection.length ? "attached" : picked;
  const scope = choice === "selection" ? selection : choice === "page" ? (pageId ? [pageId] : []) : [];
  // Pasted or dropped images, like the session composer's; they end with the prompt.
  const fileId = useEditor((s) => s.fileId);
  const owner = `${QUICK_SURFACE}:${fileId ?? ""}`;
  const images = useComposerDraft((s) => s.images).filter((i) => i.owner === owner);
  const hashes = readyHashes(images);
  useEffect(() => () => {
    const draft = useComposerDraft.getState();
    for (const i of draft.images) if (i.owner === owner) draft.remove(i.key);
  }, [owner]);
  const addImages = (data: DataTransfer | null) => {
    const files = imageFiles(data);
    if (!files.length || !fileId) return false;
    useComposerDraft.getState().add(owner, fileId, files);
    return true;
  };

  const key = useEditor(s => providerKey(s.activeSessionId, s.fileId));
  const route = useRuntimeChoice(key);
  const recheck = useRecheckAgent(route.provider);
  const mode = useCanvasMode(useEditor(s => s.projectId), QUICK_SURFACE);
  // Like its text, the one-request mode ends when the prompt closes or sends.
  useEffect(() => () => useModeOverride.getState().reset(QUICK_SURFACE), []);
  const alternatives = Object.entries(route.configured ?? {}).some(([id, r]) => id !== route.provider && r.available);
  const status = composerStatus({
    remember: false, writeIssue: null, routeIssue: route.issue, provider: route.provider, runtime: route.runtime,
    alternatives, missingChips: 0, invalidScope: false, incompatible: route.images === false && images.length > 0, memoryError: null,
  });
  return (
    <form
      className="quick-prompt"
      data-overlay
      role="dialog"
      aria-label="Ask AI"
      onDragOver={(e) => {
        if ([...e.dataTransfer.items].some((i) => i.kind === "file")) e.preventDefault();
      }}
      onDrop={(e) => {
        if (!addImages(e.dataTransfer)) return;
        e.preventDefault();
        e.stopPropagation();
      }}
      onSubmit={async (e) => {
        e.preventDefault();
        if (!text.trim() || sending || !hashes) return;
        setSending(true);
        const runId = await askAi({ prompt: text, scope, images: hashes, mode: mode.mode, expected: route.request });
        setSending(false);
        if (runId) setOpen(false);
      }}
    >
      <ComposerStatus row={status} act={(kind) => kind === "recheck" ? recheck()
        : kind === "switch" ? useRuntimePopover.getState().set(key)
        : void navigate({ to: "/settings/$section", params: { section: "ai" } })} />
      <div className="quick-prompt__route">
        <ScopeMenu choice={choice} chips={[]} selection={selection.length} selectedName={selectedName} remember={false}
          onChoose={setPicked} onRemove={() => undefined} />
        <span className="quick-prompt__session u-truncate" title="Runs go to the active session">→ {name ?? "New session"}</span>
        <ModeMenu {...mode} />
      </div>
      <ComposerAttachments images={images} textOnly={route.images === false} />
      <input
        autoFocus
        value={text}
        onChange={(e) => setText(e.target.value)}
        placeholder="What should change?"
        aria-label="Prompt"
        disabled={sending}
        onPaste={(e) => {
          if (addImages(e.clipboardData)) e.preventDefault();
        }}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            setOpen(false);
          }
        }}
      />
      <div className="quick-prompt__bar">
        <RuntimeTrigger sessionKey={key} />
        <span className="composer__spacer" />
        <button type="button" className="quick-prompt__close" aria-label="Close" onClick={() => setOpen(false)}>
          <IconClose />
        </button>
        <button type="submit" className="quick-prompt__send" aria-label="Send" disabled={!text.trim() || sending || !!route.issue || !hashes || (route.images === false && images.length > 0)}>
          {sending ? <Spinner label="Sending" /> : <IconArrowUp />}
        </button>
      </div>
    </form>
  );
}
