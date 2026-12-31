import type { RunState } from "@vangogh/engine";
import { IconButton, Menu, MenuContent, MenuItem, MenuLabel, MenuSeparator, MenuTrigger, Spinner, StatusDot } from "@vangogh/ui";
import { IconArrowRight, IconChevronDown, IconClose, IconFollowUp, IconList, IconPlus } from "@vangogh/ui/icons";
import { useCallback } from "react";
import { api, type SessionHandoff, type SessionInfo } from "../../api";
import { errorMessage, useSessions } from "../../api/queries";
import { liveState } from "../../lib/sessions";
import { relativeTime } from "../../lib/time";
import { draftKey } from "./chips";
import { useComposerDraft, type HandoffDraft } from "./composerImages";
import { startNewSession } from "./runs";
import type { ActivitySnapshot } from "../doc/session";
import { useActivity } from "../doc/useFileSync";
import { continueCandidates } from "./fileSession";
import { useEditor } from "../store";

/*
 * Session organization in the Sessions panel (S4.3, fileSession.ts): the "continue a session"
 * list (3A) and the "Switch session ▾" control it collapses to after the first send, and
 * "Continue in new session": the editable handoff card (the AI's summary + the facts vanGogh
 * recorded) that seeds a new session linked to the full one.
 */

const useLiveRuns = () => useActivity(useCallback((s: ActivitySnapshot) => s.runs, []));

/** "this file · 2 h" / "2 h": where and when, in a few words. */
function where(s: SessionInfo, fileId: string, now?: number): string {
  const when = relativeTime(s.updatedAt, now).replace(" ago", "");
  return s.fileIds.includes(fileId) ? `this file · ${when}` : when;
}

const runs = (n: number) => (n === 1 ? "1 run" : `${n} runs`);

/**
 * Each listed session's meta (M-01 §8 naming rule: rows never read the same). Usually where and
 * when; sessions that share a name also say how many runs they hold, and those still alike take
 * their order of creation among the namesakes ("#2"): all from the session's own record.
 */
export function sessionMeta(list: SessionInfo[], fileId: string, now?: number): Map<string, string> {
  const key = (s: SessionInfo) => s.name.trim().toLowerCase();
  const byName = new Map<string, SessionInfo[]>();
  for (const s of list) byName.set(key(s), [...(byName.get(key(s)) ?? []), s]);
  const out = new Map<string, string>();
  for (const same of byName.values()) {
    if (same.length === 1) {
      out.set(same[0]!.id, where(same[0]!, fileId, now));
      continue;
    }
    const meta = new Map(same.map((s) => [s.id, `${where(s, fileId, now)} · ${runs(s.runCount)}`]));
    const order = [...same].sort((a, b) => a.createdAt.localeCompare(b.createdAt) || a.id.localeCompare(b.id));
    for (const s of same) {
      const m = meta.get(s.id)!;
      const alike = same.filter((o) => meta.get(o.id) === m).length > 1;
      out.set(s.id, alike ? `${m} · #${order.indexOf(s) + 1}` : m);
    }
  }
  return out;
}

function useCandidates(fileId: string, max?: number): { list: SessionInfo[]; total: number } {
  const projectId = useEditor((s) => s.projectId) ?? undefined;
  const activeId = useEditor((s) => s.activeSessionId);
  const sessions = useSessions(projectId);
  const live = useLiveRuns();
  const all = sessions.data ?? [];
  return { list: continueCandidates(fileId, all, activeId, live, max), total: all.filter((s) => !s.archived).length };
}

function Row({ s, meta, live }: { s: SessionInfo; meta: string; live: ReadonlyMap<string, RunState> }) {
  const openSession = useEditor((st) => st.openSession);
  return (
    <button type="button" role="option" aria-selected={false} className="cont-row" onClick={() => openSession(s.id)}>
      <StatusDot state={liveState(s, live).state} />
      <span className="cont-row__name u-truncate" title={s.name}>{s.name}</span>
      <span className="cont-row__meta u-num">{meta}</span>
    </button>
  );
}

/** 3A: up to three sessions to continue instead, above the composer, until the first send. */
export function ContinueList({ fileId }: { fileId: string }) {
  const { list, total } = useCandidates(fileId);
  const live = useLiveRuns();
  if (!list.length) return null;
  const meta = sessionMeta(list, fileId);
  return (
    <div className="cont-list" role="group" aria-label="Continue a session">
      <p className="cont-list__title">Or continue a session</p>
      <div role="listbox" aria-label="Sessions to continue">
        {list.map((s) => (
          <Row key={s.id} s={s} meta={meta.get(s.id)!} live={live} />
        ))}
      </div>
      <button type="button" className="cont-list__all" onClick={() => useEditor.getState().openSession(null)}>
        All sessions ({total})
      </button>
    </div>
  );
}

/** After the first send: the session name opens "Switch session" (the continue list, folded). */
export function SwitchSession({ name, fileId }: { name: string; fileId: string }) {
  const { list, total } = useCandidates(fileId, 5);
  const live = useLiveRuns();
  const openSession = useEditor((s) => s.openSession);
  const meta = sessionMeta(list, fileId);
  return (
    <Menu>
      <MenuTrigger asChild>
        <button type="button" className="sess-head__name sess-head__switch" aria-label={`Switch session (now “${name}”)`} title="Switch session">
          <span className="u-truncate">{name}</span>
          <IconChevronDown aria-hidden="true" />
        </button>
      </MenuTrigger>
      <MenuContent align="start" className="sess-switch">
        {list.length ? <MenuLabel>Switch session</MenuLabel> : null}
        {list.map((s) => (
          <MenuItem key={s.id} icon={<StatusDot state={liveState(s, live).state} />} hint={meta.get(s.id)} onSelect={() => openSession(s.id)}>
            <span className="u-truncate">{s.name}</span>
          </MenuItem>
        ))}
        {list.length ? <MenuSeparator /> : null}
        <MenuItem icon={<IconPlus />} onSelect={startNewSession}>New session</MenuItem>
        <MenuItem icon={<IconList />} onSelect={() => openSession(null)}>All sessions ({total})</MenuItem>
      </MenuContent>
    </Menu>
  );
}

/** The card's text: the AI's summary, then the facts vanGogh recorded. */
export function handoffText(h: SessionHandoff): string {
  const facts = h.facts.length ? `What vanGogh recorded:\n${h.facts.map((f) => `- ${f}`).join("\n")}` : "";
  return [h.summary?.trim() ?? "", facts].filter(Boolean).join("\n\n");
}

/**
 * "Continue in new session" from a full session: a new draft with the handoff card, which the
 * old session's AI and vanGogh's records fill in while the person looks; it goes with the first send.
 */
export function continueInNewSession(from: { id: string; name: string }) {
  const st = useEditor.getState();
  const { projectId, fileId } = st;
  if (!projectId || !fileId) return;
  const owner = draftKey(projectId, fileId, null);
  const draft = () => useComposerDraft.getState().drafts[owner]?.handoff;
  st.setActiveSession(null);
  useEditor.setState({ sessionOpen: true, continueList: false });
  useEditor.getState().setRightTab("ai");
  // Reopen a pending handoff. Replacing it requires an explicit dismissal.
  if (draft()) return;
  const pending: HandoffDraft = { from: { id: from.id, name: from.name }, text: null, note: null };
  const finish = (text: string, note: string | null) => {
    if (draft() === pending) useComposerDraft.getState().edit(owner, { handoff: { ...pending, text, note } });
  };
  useComposerDraft.getState().edit(owner, { handoff: pending });
  api.sessionHandoff(projectId, from.id).then(
    (h) => finish(handoffText(h), h.error),
    (err) => finish("", "Couldn't get the handoff: " + errorMessage(err) + ". Write what the new session should know."),
  );
}

/** The editable handoff card above a continuing session's composer. */
export function HandoffCard() {
  const owner = useEditor((s) => draftKey(s.projectId, s.fileId, s.activeSessionId));
  const h = useComposerDraft((s) => s.drafts[owner]?.handoff);
  const setHandoff = (handoff?: HandoffDraft) => useComposerDraft.getState().edit(owner, { handoff });
  const openSession = useEditor((s) => s.openSession);
  if (!h) return null;
  return (
    <section className="handoff" aria-label="Handoff to the new session">
      <header className="handoff__head">
        <IconFollowUp aria-hidden="true" />
        <span className="u-truncate">
          Continues{" "}
          <button type="button" className="handoff__from" onClick={() => openSession(h.from.id)}>
            “{h.from.name}”
          </button>
        </span>
        <IconButton label="Don't continue: start fresh" icon={<IconClose />} size="sm" onClick={() => setHandoff()} />
      </header>
      {h.text === null ? (
        <p className="handoff__loading">
          <Spinner label="Writing the handoff" /> Summarizing “{h.from.name}”…
        </p>
      ) : (
        <textarea
          className="handoff__text"
          aria-label="Handoff (edit before sending)"
          value={h.text}
          rows={7}
          onChange={(e) => setHandoff({ ...h, text: e.target.value })}
        />
      )}
      {h.note ? <p className="handoff__note">{h.note}</p> : <p className="handoff__note">Sent with your first message, as written here.</p>}
    </section>
  );
}

/** In a session's transcript: where it came from, or where it continues. */
export function ContinuityLink({ dir, id }: { dir: "from" | "in"; id: string }) {
  const projectId = useEditor((s) => s.projectId) ?? undefined;
  const name = useSessions(projectId).data?.find((s) => s.id === id)?.name;
  const openSession = useEditor((s) => s.openSession);
  return (
    <div className="sess-fork-divider" role="note" data-continuity={dir}>
      {dir === "from" ? <IconFollowUp /> : <IconArrowRight />}
      <span className="u-truncate">
        {dir === "from" ? "Continues " : "Continued in "}
        <button type="button" className="sess-fork-divider__link" onClick={() => openSession(id)}>
          “{name ?? "another session"}”
        </button>
      </span>
    </div>
  );
}
