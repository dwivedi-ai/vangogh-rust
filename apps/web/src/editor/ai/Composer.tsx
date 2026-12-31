import { Button } from "@vangogh/ui";
import { useState } from "react";
import { errorMessage, useRecheckAgent } from "../../api/queries";
import { PersonalDialog } from "../../components/PersonalDefaults";
import { GuidanceDialog } from "../../components/ProjectGuidance";
import { pickFiles } from "../../lib/files";
import { navigate } from "../../navigation";
import { useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";
import { AttachMenu } from "./AttachMenu";
import { ModeMenu } from "./CanvasMode";
import { ComposerAttachments } from "./ComposerAttachments";
import { ComposerLists } from "./ComposerLists";
import { ComposerSendButton, ComposerStop } from "./ComposerSend";
import { composerStatus, ComposerStatus, type StatusKind } from "./ComposerStatus";
import { DirectionsDialog } from "./Directions";
import { imageFiles } from "./composerImages";
import { RuntimeTrigger, useRuntimePopover } from "./RuntimeTrigger";
import { scopeLabel, ScopeMenu } from "./ScopeMenu";
import { useComposer, type ComposerProps } from "./useComposer";


/** Session composer (Atelier A-02b): attachments, status, text, scope and mode, then add,
 * runtime and Send or Stop. The logic lives in `useComposer`. */
export function Composer(props: ComposerProps) {
  const c = useComposer(props);
  const { busyRun, projectId } = props;
  const selection = c.selection;
  const node = useDoc((s) => (selection.length === 1 ? s.doc?.get(selection[0]!) : undefined));
  const isScreen = useDoc((s) => selection.length === 1 && !!s.doc?.isScreen(selection[0]!));
  const [dropping, setDropping] = useState(false);
  const [directions, setDirections] = useState(false);
  const recheck = useRecheckAgent(c.route.provider);
  const alternatives = Object.entries(c.route.configured ?? {}).some(([id, r]) => id !== c.route.provider && r.available);
  const status = composerStatus({
    remember: c.choice === "personal" ? "personal" : c.remember !== null,
    writeIssue: c.writeIssue,
    routeIssue: c.remember === null ? c.route.issue : null,
    provider: c.route.provider,
    runtime: c.route.runtime,
    alternatives,
    missingChips: c.missingChips.length,
    invalidScope: c.invalidScope,
    incompatible: c.incompatible && c.remember === null,
    memoryError: c.memory.error ? errorMessage(c.memory.error) : null,
  });
  const act = (kind: StatusKind) => {
    if (kind === "recheck") recheck();
    else if (kind === "remove-missing") for (const id of c.missingChips) c.removeChip(id);
    else if (kind === "switch") useRuntimePopover.getState().set(c.routeKey);
    else void navigate({ to: "/settings/$section", params: { section: "ai" } });
  };
  // Two directions needs a sendable, ordinary request (not a command).
  const directionsReady = c.canSend && !c.waiting && !c.text.trim().startsWith("/");
  const target = scopeLabel(c.choice, c.chips.filter((x) => x.nodeId), selection.length, false, node?.name);

  return (
    <div className="composer">
      {c.draft && (c.choice === "personal"
        ? <PersonalDialog draft={c.draft} saved={() => { c.remembered(true); c.setDraft(null); }} close={() => c.setDraft(null)} />
        : <GuidanceDialog projectId={projectId} editor={{ kind: "remember", draft: c.draft }} onSaved={c.remembered} close={() => c.setDraft(null)} />)}
      {directions && <DirectionsDialog text={c.text} target={target} scope={c.scope} images={c.hashes ?? []}
        onStart={c.onSent} onClose={() => setDirections(false)} />}
      <ComposerLists c={c} />
      <div
        className="composer__box"
        data-disabled={!!busyRun || undefined}
        data-drop={dropping || undefined}
        onDragOver={(e) => {
          if (![...e.dataTransfer.items].some((i) => i.kind === "file")) return;
          e.preventDefault();
          setDropping(true);
        }}
        onDragLeave={() => setDropping(false)}
        onDrop={(e) => {
          setDropping(false);
          const files = imageFiles(e.dataTransfer);
          if (!files.length) return;
          e.preventDefault();
          e.stopPropagation();
          c.addImages(files);
        }}
      >
        <ComposerAttachments images={c.images} textOnly={c.route.images === false} />
        <ComposerStatus row={status} act={act} />
        <div className="composer__text" data-survives-reload>
          <textarea
            ref={c.ref}
            rows={1}
            value={c.text}
            placeholder={c.placeholder}
            aria-label="Message"
            onChange={(e) => {
              if (c.memory.error) c.memory.reset();
              c.setText(e.target.value);
              c.setCaret(e.target.selectionStart ?? e.target.value.length);
              c.setPick(0);
            }}
            onSelect={(e) => c.setCaret(e.currentTarget.selectionStart ?? 0)}
            onBlur={() => c.setCaret(-1)}
            onKeyDown={c.onKey}
            onPaste={(e) => {
              const files = imageFiles(e.clipboardData);
              if (!files.length) return;
              e.preventDefault();
              c.addImages(files);
            }}
          />
          {c.steer && c.text.trim() && (
            <Button size="sm" variant="primary" className="composer__steer" aria-label={c.placeholder.replace(/…$/, "")}
              disabled={c.sending || !!c.writeIssue} onClick={() => void c.send()}>
              {c.sending ? "Sending…" : "Steer"}
            </Button>
          )}
        </div>
        <div className="composer__options">
          <ScopeMenu
            choice={c.choice}
            chips={c.chips}
            selection={selection.length}
            selectedName={node?.name}
            remember={c.remember !== null}
            skill={c.pendingSkill}
            onChoose={c.setChoice}
            onRemove={(ids) => ids.forEach(c.removeChip)}
          />
          {c.remember === null && <ModeMenu {...c.canvasMode}
            directions={{ disabled: !directionsReady, start: () => setDirections(true) }} />}
        </div>
        <div className="composer__bar">
          <AttachMenu
            layer={node ? { name: node.name } : null}
            images={c.images.length}
            imagesAllowed={c.route.images !== false}
            onAttachLayer={() => node && c.addChip({ kind: isScreen ? "screen" : "element", label: node.name, nodeId: node.id })}
            onAddImage={async () => c.addImages(await pickFiles("image/png,image/jpeg,image/gif,image/webp"))}
            onMention={() => c.insertAtCaret("@")}
            onCommand={(name) => {
              if (name) c.startCommand(name);
              else if (!c.text.trim()) c.startCommand("");
              else useEditor.getState().setLeftSection("skills");
            }}
          />
          <RuntimeTrigger sessionKey={c.routeKey} />
          <span className="composer__spacer" />
          {busyRun ? (
            <ComposerStop run={busyRun} nextDiffers={c.nextDiffers} />
          ) : (
            <ComposerSendButton label={c.remember !== null ? "Remember decision" : "Send"} canSend={c.canSend}
              busy={c.sending || !!c.waiting || c.memory.isPending} waiting={!!c.waiting} onSend={() => void c.send()} />
          )}
        </div>
      </div>
    </div>
  );
}
