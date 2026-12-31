import type { ResearchBudget, ResearchSession } from "@vangogh/engine";
import { create } from "zustand";
import { useEditor } from "../store";

/*
 * Research mode's entry (S4.6c; docs/research/design-skill-and-research-mode.md Part B): Sessions ▸
 * ＋ ▸ Research… or `/research` in the composer opens a short form (the question and three
 * skippable fields) in the Sessions panel; its plan run proposes questions with a budget that the
 * person edits before Start.
 */

/** The most questions a plan may have (`vangogh_ai::research::MAX_QUESTIONS`). */
export const MAX_QUESTIONS = 8;

/** The research form in the Sessions panel: open with a question to start from, or closed. */
export const useResearchForm = create<{ question: string | null; answers?: ResearchSession["answers"] }>(() => ({ question: null }));

/** Open the research form (in the Sessions panel), optionally with the question typed so far. */
export function openResearchForm(question = "", answers?: ResearchSession["answers"]) {
  useResearchForm.setState({ question, answers });
  useEditor.getState().setRightTab("ai");
}

export function closeResearchForm() {
  useResearchForm.setState({ question: null, answers: undefined });
}

/** `/research [question]` → the question ("" when none yet); null for anything else. */
export function parseResearch(text: string): string | null {
  const m = /^\/research(?:\s+([\s\S]*))?$/i.exec(text.trim());
  return m ? (m[1] ?? "").trim() : null;
}

/** The composer's `/research` entry while `/…` is typed (matches like a skill name does). */
export function researchMatches(typed: string): boolean {
  const q = typed.replace(/^\//, "").toLowerCase();
  return "research".startsWith(q) || (q.length > 0 && "research".includes(q));
}

/** The budget in real units: "About 15 searches · 12 page reads · 11 min". */
export function budgetText(b: ResearchBudget): string {
  return `About ${b.searches} searches · ${b.pageReads} page reads · ${b.minutes} min`;
}
