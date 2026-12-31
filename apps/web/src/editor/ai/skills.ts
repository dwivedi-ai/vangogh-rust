import type { SkillInfo } from "../../api";
import { useSkills } from "../../api/queries";
import { useEditor } from "../store";

/*
 * Skills in the editor (docs/16 § Skills): the project's skills come from the server (built-in,
 * user and project SKILL.md files). `/name` in the composer, the context menu's AI ▸ skills and
 * the Skills panel all run one through `askAi({ skill })`.
 */

const NONE: SkillInfo[] = [];

/** Valid skills of the open file's project (for `/` suggestions and menus). */
export function useProjectSkills(): SkillInfo[] {
  const projectId = useEditor((s) => s.projectId);
  const q = useSkills(projectId);
  return q.data ? q.data.filter((s) => s.valid) : NONE;
}

/** Skills whose name starts with what was typed after `/`. */
/** The research session's skill: started from Sessions ▸ New ▸ Research, never as `/name`. */
export const RESEARCH_SKILL = "research-project";

/** Skills a person runs with `/name`: not the ones that join runs by themselves (design-sense), not research. */
const invocable = (s: SkillInfo) => s.load === "manual" && s.name !== RESEARCH_SKILL;

export function matchSkills(all: readonly SkillInfo[], typed: string): SkillInfo[] {
  const skills = all.filter(invocable);
  const q = typed.replace(/^\//, "").toLowerCase();
  return skills.filter((s) => s.name.startsWith(q)).concat(q ? skills.filter((s) => !s.name.startsWith(q) && s.name.includes(q)) : []);
}

/** `/name rest…` → the skill and the remaining instructions; null when it isn't a known skill. */
export function parseSlash(text: string, skills: readonly SkillInfo[]): { skill: string; prompt: string } | null {
  const m = /^\/([a-z0-9-]+)(?:\s+([\s\S]*))?$/.exec(text.trim());
  if (!m || !skills.some((s) => s.name === m[1] && invocable(s))) return null;
  return { skill: m[1]!, prompt: (m[2] ?? "").trim() };
}

export const SCOPE_LABEL: Record<SkillInfo["scope"], string> = {
  selection: "Changes the selection",
  screen: "Changes the selection's screens",
  page: "Can add layers on the page",
  file: "Can change the whole file",
};
