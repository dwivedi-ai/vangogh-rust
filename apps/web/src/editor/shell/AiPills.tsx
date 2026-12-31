import { profile } from "../../adapters";
import { useRuntimeChoice } from "../../components/ModelSelect";
import { providerKey, providerName, useApp } from "../../state/app";
import { useNavigate } from "../../navigation";
import { Menu, MenuContent, MenuItem, MenuTrigger, Spinner, StatusDot, Tooltip } from "@vangogh/ui";
import { IconChevronDown, IconOff, IconPause, IconResume, IconSettings, IconSkill } from "@vangogh/ui/icons";
import { errorMessage, useAiStatus, usePauseAi } from "../../api/queries";
import { useActivity } from "../doc/useFileSync";
import { useEditor } from "../store";
import { useDecided } from "../review/useReview";
import { usePauseAiFlow } from "../ai/PauseAi";
import { plural } from "../../lib/text";

/**
 * The idle state of the agent this file would use (Atelier 428:2), not a second
 * "AI chat" label beside the inspector's tab. A restored conversation is not claimed for the default agent.
 */
function IdleAgent() {
  const session = useEditor(s => s.activeSessionId);
  const key = providerKey(session, useEditor(s => s.fileId));
  const pinned = useApp(s => s.sessionProviders[key]);
  const { runtime, provider, issue } = useRuntimeChoice(key);
  if (session && !pinned) return "AI ready";
  if (!provider || issue || !runtime?.available) return "Choose agent";
  return `${providerName(provider)} ready`;
}

/** AI presence in the top bar: off / idle / running on this file, and suggestions to review. */
export function AiPills() {
  const navigate = useNavigate();
  const status = useAiStatus();
  const runs = useActivity((s) => s.runs);
  const running = [...runs.values()].filter((r) => r.info.status === "running");
  const { settled } = useDecided(); // decided in the commit window: no longer waiting on the person
  const review = [...runs.values()].filter((r) => r.info.status === "awaitingReview" && !settled.has(r.info.runId));
  const { setLeftSection, openSession, setReviewRun } = useEditor.getState();
  const reviewOpen = useEditor((s) => s.reviewPanel);
  const agents = Object.values(status.data?.runtimes ?? {});
  const off = status.isError || (!status.data?.available && !agents.some((r) => r.available));
  const checking = status.isPending || status.data?.checking || agents.some((r) => r.checking);
  const paused = !!status.data?.paused;
  const pause = usePauseAi();
  const pauseFlow = usePauseAiFlow();

  return (
    <>
      {pauseFlow.dialog}
      {paused ? (
        <Menu>
          <Tooltip content="AI is paused: nothing new starts until you resume">
            <MenuTrigger asChild>
              <button type="button" className="topbar__pill" data-tone="paused">
                <IconPause />
                AI paused
              </button>
            </MenuTrigger>
          </Tooltip>
          <MenuContent align="end">
            <MenuItem icon={<IconResume />} onSelect={() => pause.mutate(false)}>Resume AI</MenuItem>
          </MenuContent>
        </Menu>
      ) : off && running.length === 0 ? (
        <Tooltip content={status.error ? errorMessage(status.error) : status.data?.message || "Checking installed agents…"}>
          <button type="button" className="topbar__pill" data-tone="off" onClick={() => void navigate({ to: "/settings/$section", params: { section: "ai" } })}>
            {checking ? <Spinner label="Checking" /> : <IconOff />}
            {checking ? "Checking AI…" : "AI unavailable"}
          </button>
        </Tooltip>
      ) : (
        <span className="topbar__split">
          <Tooltip content={profile(status.data?.provider)?.scripted ? `${providerName(status.data?.provider)} · scripted replies — open AI sessions` : "AI sessions"}>
            <button
              type="button"
              className="topbar__pill topbar__ai"
              onClick={() => {
                const sid = running[0]?.info.sessionId;
                if (sid) openSession(sid);
                else useEditor.getState().setRightTab("ai");
              }}
            >
              <span className="pixel-companion" aria-hidden />
              {running.length ? `${running.length} active ${running.length === 1 ? "run" : "runs"}` : <IdleAgent />}
            </button>
          </Tooltip>
          <Menu>
            <MenuTrigger asChild>
              <button type="button" className="topbar__pill topbar__pill--caret" aria-label="AI options">
                <IconChevronDown />
              </button>
            </MenuTrigger>
            <MenuContent align="end">
              <MenuItem icon={<IconPause />} onSelect={pauseFlow.request}>
                Pause AI
              </MenuItem>
              <MenuItem icon={<IconSkill />} onSelect={() => setLeftSection("skills")}>Skills</MenuItem>
              <MenuItem icon={<IconSettings />} onSelect={() => void navigate({ to: "/settings/$section", params: { section: "ai" } })}>AI settings…</MenuItem>
            </MenuContent>
          </Menu>
        </span>
      )}
      {review.length ? (
        <Tooltip content="Review the AI's suggestions, change by change">
          <button
            type="button"
            className="topbar__pill"
            aria-label={`${plural(review.length, "suggestion")} to review`}
            aria-pressed={reviewOpen}
            onClick={() => {
              const st = useEditor.getState();
              if (st.reviewPanel) return st.setReviewPanel(false);
              setReviewRun(review.at(-1)!.info.runId);
              st.setReviewPanel(true);
            }}
          >
            <StatusDot state="review" />
            <span>{review.length}<span className="topbar__pill-long">{review.length === 1 ? " suggestion" : " suggestions"}</span> to review</span>
          </button>
        </Tooltip>
      ) : null}
    </>
  );
}
