import { Button, Dialog, DialogContent } from "@vangogh/ui";
import { useQueryClient } from "@tanstack/react-query";
import { IconChevronRight } from "@vangogh/ui/icons";
import { useEffect, useMemo, useState } from "react";
import { api } from "../../api";
import { errorMessage, useNativeRequests } from "../../api/queries";
import { sameItems, useActivity } from "../doc/useFileSync";
import { stopRun } from "./runs";
import { requestKey, useAttention } from "./attention";
import { REQUEST_ICONS, RequestCard } from "./RequestCard";
import { presentRequest, type PresentedRequest } from "./requestView";

/** A prompt can arrive outside the active conversation. Keep it visible without taking focus. */
export function NativeRequests({ fileId }: { fileId: string }) {
  const ids = useActivity((s) => Array.from(s.runs.values()).filter((r) => r.info.status === "running").map((r) => r.info.runId), sameItems);
  if (!ids.length) return null;
  return (
    <div className="native-requests" aria-live="polite">
      {ids.map((runId) => <RunRequests key={runId} fileId={fileId} runId={runId} />)}
    </div>
  );
}

function RunRequests({ fileId, runId }: { fileId: string; runId: string }) {
  const info = useActivity((s) => s.runs.get(runId)?.info);
  const { data, error, refetch } = useNativeRequests(fileId, runId);
  const requests = useMemo(() => data?.map((r) => presentRequest(r, info?.provider)) ?? [], [data, info?.provider]);
  // The top bar counts what waits here and can open it directly.
  useEffect(() => useAttention.getState().report(runId, requests), [runId, requests]);
  useEffect(() => () => useAttention.getState().report(runId, []), [runId]);
  return <>
    {error && <span role="alert">Couldn’t refresh agent questions. {errorMessage(error)}</span>}
    {requests.map((request) => (
      <Callback key={request.id} request={request} runId={runId} prompt={info?.prompt ?? runId}
        reply={async (result) => {
          try {
            await api.nativeReply(fileId, runId, request.id, result);
          } finally {
            void refetch();
          }
        }} />
    ))}
  </>;
}

function Callback({ request, runId, prompt, reply }: {
  request: PresentedRequest; runId: string; prompt: string; reply: (result: unknown) => Promise<void>;
}) {
  const [open, setOpen] = useState(false);
  const [slot, setSlot] = useState<HTMLDivElement | null>(null);
  const focused = useAttention((s) => s.focus === requestKey(runId, request.id));
  useEffect(() => {
    if (!focused) return;
    setOpen(true);
    useAttention.getState().focusOn(null);
  }, [focused]);
  const key = requestKey(runId, request.id);
  useEffect(() => {
    if (!open) return;
    useAttention.getState().setOpened(key);
    return () => { if (useAttention.getState().opened === key) useAttention.getState().setOpened(null); };
  }, [open, key]);
  const { agent, provider, view } = request;
  return (
    <>
      <Button size="sm" onClick={() => setOpen(true)} title={prompt}>
        <span className="provider-mark" data-provider={provider} aria-hidden />
        <span className="u-truncate">{agent} needs an answer · {prompt}</span>
      </Button>
      {/* A new card per opening: an abandoned answer is never kept. */}
      {open && <Dialog open onOpenChange={setOpen}>
        <DialogContent title={view.title} icon={REQUEST_ICONS[view.icon]} iconTone="review" width="medium" onOpenAutoFocus={focusTitle}
          className="request-dialog" description={`${agent} · ${prompt}`}
          footer={<>
            <Button variant="ghost" className="dialog-foot-start request-dialog__stop" onClick={() => void stopRun(runId)}>Stop run</Button>
            <div ref={setSlot} className="request-dialog__slot" />
          </>}>
          <RequestCard request={request} runId={runId} heading={false} actionsSlot={slot}
            reply={async (result) => {
              await reply(result);
              setOpen(false);
            }} />
        </DialogContent>
      </Dialog>}
    </>
  );
}

/** Opening a request focuses its heading, never a grant. */
function focusTitle(e: Event) {
  const title = (e.target as HTMLElement | null)?.querySelector<HTMLElement>(".bui-dialog__title");
  if (!title) return;
  e.preventDefault();
  title.tabIndex = -1;
  title.focus();
}

/** The conversation's own waiting requests (A-04b 588:1): the oldest as a card, the rest
 * as "Also waiting" rows that open their decision. Reads what `NativeRequests` polls. */
export function SessionRequests({ fileId, sessionId }: { fileId: string; sessionId: string | null }) {
  const waiting = useAttention((s) => s.waiting);
  const opened = useAttention((s) => s.opened);
  const runs = useActivity((s) => s.runs);
  const qc = useQueryClient();
  if (!sessionId) return null;
  const mine = Object.entries(waiting).flatMap(([runId, list]) => {
    const info = runs.get(runId)?.info;
    return info?.sessionId === sessionId ? list.map((request) => ({ runId, request })) : [];
  });
  if (!mine.length) return null;
  const [first, ...rest] = mine;
  return (
    <div className="session-requests" aria-live="polite">
      <div className="msg__agent"><span className="pixel-companion" aria-hidden />{first!.request.agent}</div>
      {opened === requestKey(first!.runId, first!.request.id)
        ? <p className="session-requests__elsewhere u-muted">Answering in the open dialog.</p>
        : <RequestCard key={requestKey(first!.runId, first!.request.id)} request={first!.request} runId={first!.runId}
        onStop={() => void stopRun(first!.runId)}
        reply={async (result) => {
          try {
            await api.nativeReply(fileId, first!.runId, first!.request.id, result);
          } finally {
            void qc.invalidateQueries({ queryKey: ["nativeRequests", fileId, first!.runId] });
          }
        }} />}
      {rest.length > 0 && <div className="session-requests__more" role="group" aria-label="Also waiting">
        <span className="u-muted">Also waiting</span>
        {rest.map(({ runId, request }) => (
          <button key={requestKey(runId, request.id)} type="button" className="session-requests__row"
            onClick={() => useAttention.getState().focusOn(requestKey(runId, request.id))}>
            <span className="u-truncate">{request.view.title}</span>
            <IconChevronRight aria-hidden />
          </button>
        ))}
      </div>}
    </div>
  );
}
