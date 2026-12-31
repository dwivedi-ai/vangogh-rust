import { profile } from "../../adapters";
import type { RunState } from "@vangogh/engine";
import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { api, type DecisionInput } from "../../api";
import { useChangeGuidance } from "../../api/queries";
import { useRuntimeChoice } from "../../components/ModelSelect";
import { providerKey, providerName } from "../../state/app";
import { useDoc } from "../doc/useFileSync";
import { say } from "../messages";
import { useEditor } from "../store";
import { useCanvasMode, useModeOverride } from "./CanvasMode";
import { draftKey } from "./chips";
import { readyHashes, useComposerDraft } from "./composerImages";
import { decisionContext, parseRemember, REMEMBER_ENTRY } from "./memory";
import { mentionQuery, removeMention, searchLayers, type LayerMatch } from "./mentions";
import { openResearchForm, parseResearch, researchMatches } from "./researchDraft";
import { askAi, reportAiError, stopRun } from "./runs";
import { matchSkills, parseSlash, useProjectSkills } from "./skills";

/** The composer's `/research` entry (not a skill: it opens the research form). */
const RESEARCH_ENTRY = { name: "research", description: "Research this project: a plan with its budget first, then notes in Libraries ▸ Research", source: "builtin" };

export interface ComposerProps {
  projectId: string; fileId: string; sessionId: string | null; busyRun: RunState | null; queued?: boolean; placeholder: string;
}

/** Everything the session composer decides. The view components only render it. */
export function useComposer({ busyRun, queued, placeholder, projectId, fileId, sessionId }: ComposerProps) {
  const owner = draftKey(projectId, fileId, sessionId);
  const chips = useEditor((s) => s.draftChips).filter((c) => c.owner === owner);
  const { removeChip, addChip } = useEditor.getState();
  const selection = useEditor((s) => s.selection);
  const input = useComposerDraft((s) => s.drafts[owner]);
  const { text = "", scope: storedChoice = "attached", handoff } = input ?? {};
  const edit = useComposerDraft((s) => s.edit);
  const settle = () => {
    if (!useEditor.getState().sessionSettled) useEditor.setState({ sessionSettled: true });
  };
  const setText = (value: string) => {
    settle();
    edit(owner, { text: value });
  };
  const [caret, setCaret] = useState(0);
  const [sending, setSending] = useState(false);
  const [pick, setPick] = useState(0);
  const ref = useRef<HTMLTextAreaElement>(null);
  const allSkills = useProjectSkills();
  // `@` mentions: pick a layer to attach (it becomes a chip, which also scopes the run).
  const mention = mentionQuery(text, caret);
  const pageId = useEditor((s) => s.pageId);
  const mentionDoc = useDoc((s) => (mention ? s.doc : null));
  const layers = useMemo(() => (mention && mentionDoc ? searchLayers(mentionDoc, mention.query, pageId) : []), [mention?.query, mention?.start, mentionDoc, pageId]); // keyed on the query, not the whole mention object
  const chosenLayer = layers[Math.min(pick, layers.length - 1)];
  const memory = useChangeGuidance(projectId);
  const [draft, setDraft] = useState<DecisionInput | null>(null);
  const remember = parseRemember(text);
  const onlyMemory = storedChoice === "file" || storedChoice === "personal";
  const choice = onlyMemory && remember === null ? "attached" : storedChoice;
  const slash = caret >= 0 && text.startsWith("/") && !/\s/.test(text);
  // Local commands sit beside invocable skills while `/…` is typed.
  const skills: { name: string; description: string; source: string }[] = slash
    ? [
        ...(researchMatches(text) ? [RESEARCH_ENTRY] : []),
        ...("/remember".startsWith(text.toLowerCase()) ? [REMEMBER_ENTRY] : []),
        ...matchSkills(allSkills, text).filter((skill) => skill.name !== "remember"),
      ].slice(0, 6)
    : [];
  const chosen = skills[Math.min(pick, skills.length - 1)];
  const typedSkill = remember === null ? parseSlash(text, allSkills) : null;
  const pendingSkill = typedSkill ? allSkills.find((s) => s.name === typedSkill.skill) : undefined;
  const attached = chips.flatMap((c) => (c.nodeId ? [c.nodeId] : []));
  // What the run may change: the attached layers (none = the whole file), this page, or the
  // selection. A slash skill with no attached layers operates on the selection. Use those same
  // effective IDs for validation, deferred submission and send.
  const scope = choice === "personal" || choice === "file" ? [] : choice === "page" ? (pageId ? [pageId] : [])
    : choice === "selection" || (typedSkill && !attached.length) ? selection : attached;
  const missingChips = useDoc((s) => chips.filter((c) => c.nodeId && !s.doc?.get(c.nodeId)).map((c) => c.id), (a, b) => a.join() === b.join());
  const missing = useDoc((s) => scope.some((id) => !s.doc?.get(id)));
  const invalidScope = missing || ((choice === "page" || choice === "selection") && !scope.length);
  const images = useComposerDraft((s) => s.images).filter((i) => i.owner === owner);
  const hashes = readyHashes(images);
  const handoffWriting = !!handoff && !handoff.text?.trim();
  const canvasMode = useCanvasMode(projectId, owner);
  const { mode } = canvasMode;
  const uploading = hashes === null;
  const attachmentFailed = images.some((image) => image.failed);
  const routeKey = providerKey(sessionId, fileId);
  const route = useRuntimeChoice(routeKey);
  const writeIssue = useDoc((s) => s.writeIssue);
  const incompatible = route.images === false && images.length > 0;
  const canSend = !!text.trim() && !busyRun && !sending && !memory.isPending && !invalidScope && !writeIssue &&
    (remember !== null || (!queued && !route.issue && !incompatible && !uploading && !handoffWriting && !attachmentFailed));
  // Steering can only add text to the running turn. Selecting a different
  // agent, changing scope or attaching context prepares the next message.
  const steer = !!busyRun && busyRun.info.provider === route.provider && !!(route.runtime?.runtime?.steering ?? profile(route.provider)?.steering) &&
    busyRun.info.sessionId === sessionId && !!busyRun.info.requestedBy && !handoffWriting &&
    !images.length && !chips.length && choice === "attached" && !text.trimStart().startsWith("/");
  // The running run keeps its own worker; the next request may go elsewhere.
  const runningProvider = busyRun?.info.provider ?? null;
  const nextDiffers = !!busyRun && !!route.provider && !!runningProvider && runningProvider !== route.provider;
  const shownPlaceholder = steer ? "Steer " + providerName(route.provider) + "…"
    : busyRun ? nextDiffers ? `Draft for ${providerName(route.provider)}…` : "Draft a follow-up…"
    : placeholder;
  // Only serialize while waiting. The image hash arrives asynchronously,
  // but the intended attachment, owner and all other inputs must match.
  const signature = () => JSON.stringify([owner, route.request, mode, input, pendingSkill, scope,
    chips.map(c => c.id), images.map(i => i.key)]);
  const [waiting, setWaiting] = useState<string | null>(null);
  useEffect(() => {
    if (!waiting) return;
    if (busyRun || waiting !== signature() || route.issue || invalidScope || incompatible || attachmentFailed || writeIssue || queued) {
      setWaiting(null);
      say({ tone: "info", text: "The request changed. Review it and send when ready." });
    } else if (!uploading) {
      setWaiting(null);
      void send();
    }
  });

  function clearSubmittedText() {
    const latest = useComposerDraft.getState().drafts[owner];
    if (latest?.text === text) edit(owner, { text: "", scope: "attached" });
  }

  function remembered(personal = false) {
    clearSubmittedText();
    say({ tone: "done", text: personal ? "Saved in this browser profile" : "Decision saved in project memory" });
  }

  function onSent() {
    clearSubmittedText();
    useModeOverride.getState().reset(owner);
    for (const image of images) useComposerDraft.getState().remove(image.key);
    for (const chip of chips) removeChip(chip.id);
  }

  const send = async () => {
    if (sending || memory.isPending || writeIssue) return;
    if (busyRun) {
      if (!steer || !text.trim()) return;
      setSending(true);
      try {
        await api.steer(fileId, busyRun.info.runId, text);
        if (useComposerDraft.getState().drafts[owner]?.text === text) edit(owner, { text: "" });
      } catch (e) {
        reportAiError(e, "Check the run before resending");
      } finally {
        setSending(false);
      }
      return;
    }
    if (remember !== null) {
      if (!canSend) return;
      const decision = { text: remember, ...decisionContext(fileId, sessionId, scope) };
      if (choice === "file") decision.scope = `File ${fileId}`;
      if (!remember || choice === "personal") setDraft(decision);
      // The session may unmount before the response. Only clear this owner's
      // exact submitted text, keeping a newer edit or an unconfirmed save.
      else {
        try {
          await memory.mutateAsync({ kind: "remember", decision });
          remembered();
        } catch {
          // The mutation's inline error and original draft remain available.
        }
      }
      return;
    }
    const research = parseResearch(text);
    if (research !== null) {
      setText("");
      openResearchForm(research);
      return;
    }
    if (uploading && text.trim() && !busyRun && !sending && !queued && !handoffWriting && !incompatible) return setWaiting(signature());
    if (!canSend) return;
    setSending(true);
    await askAi({
      prompt: typedSkill?.prompt ?? text, skill: typedSkill?.skill, skillScope: pendingSkill?.scope,
      scope, images: hashes ?? [], sessionId, onSent, mode, expected: route.request,
    });
    setSending(false);
  };

  const focusAt = (at: number) => requestAnimationFrame(() => {
    ref.current?.focus();
    ref.current?.setSelectionRange(at, at);
  });
  /** Put `insert` at the caret (or the end) and focus there: `+` menu entries use it. */
  const insertAtCaret = (insert: string) => {
    const at = ref.current?.selectionStart ?? text.length;
    const pad = at > 0 && !/\s/.test(text[at - 1]!) ? ` ${insert}` : insert;
    setText(text.slice(0, at) + pad + text.slice(at));
    setCaret(at + pad.length);
    focusAt(at + pad.length);
  };
  /** Start a slash command, replacing a draft that is only a partial command. */
  const startCommand = (name: string) => {
    // A bare "/" opens the skill list; a named command keeps the draft after it.
    const head = name ? `/${name} ` : "/";
    setText(name && text.trim() && !text.startsWith("/") ? head + text : head);
    setPick(0);
    setCaret(head.length);
    focusAt(head.length);
  };
  const complete = (name: string) => {
    setText(`/${name} `);
    setPick(0);
    ref.current?.focus();
  };
  const attach = (m: LayerMatch) => {
    if (!mention) return;
    addChip({ kind: m.isScreen ? "screen" : "element", label: m.name, nodeId: m.id });
    const next = removeMention(text, mention, caret);
    setText(next.text);
    setCaret(next.caret);
    setPick(0);
    focusAt(next.caret);
  };
  const onKey = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (mention && layers.length) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        setPick((p) => (p + (e.key === "ArrowDown" ? 1 : layers.length - 1)) % layers.length);
        return;
      }
      if ((e.key === "Enter" || e.key === "Tab") && !e.shiftKey && chosenLayer) {
        e.preventDefault();
        attach(chosenLayer);
        return;
      }
    }
    if (mention && e.key === "Escape") {
      e.stopPropagation();
      setCaret(-1); // closes the picker until the caret moves
      return;
    }
    if (slash && skills.length && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
      e.preventDefault();
      setPick((p) => (p + (e.key === "ArrowDown" ? 1 : skills.length - 1)) % skills.length);
      return;
    }
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      if (slash && chosen) complete(chosen.name);
      else if (!busyRun || !e.altKey) void send();
    }
    if (e.key === "Tab" && slash && chosen) {
      e.preventDefault();
      complete(chosen.name);
    }
    if (e.key === "Escape" && slash) {
      e.stopPropagation();
      setCaret(-1);
    } else if (e.key === "Escape" && busyRun) {
      e.stopPropagation();
      void stopRun(busyRun.info.runId);
    }
  };
  const addImages = (files: readonly File[]) => {
    settle();
    useComposerDraft.getState().add(owner, fileId, files);
  };

  return {
    owner, routeKey, text, setText, caret, setCaret, pick, setPick, ref, onKey, send, sending, waiting,
    chips, attached, selection, choice, scope, missingChips, invalidScope, pendingSkill, remember, handoffWriting,
    setChoice: (next: typeof choice) => { settle(); edit(owner, { scope: next }); },
    removeChip, addChip, mention, layers, chosenLayer, attach, slash, skills, chosen, complete, startCommand, insertAtCaret,
    images, hashes, addImages, incompatible, route, writeIssue, memory, draft, setDraft, remembered,
    canvasMode, canSend, steer, runningProvider, nextDiffers, placeholder: shownPlaceholder, onSent,
  };
}

export type ComposerModel = ReturnType<typeof useComposer>;
