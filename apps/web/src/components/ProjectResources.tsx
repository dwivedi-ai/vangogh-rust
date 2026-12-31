import { Button, Input, Skeleton } from "@vangogh/ui";
import { CollectionEmpty } from "./CollectionEmpty";
import { IconArrowUpRight, IconChevronDown, IconChevronRight, IconComponentSet, IconMoreSkills, IconOpenFolder, IconPalette, IconSearch, IconSessions, IconUnderstand, IconUser, IconView } from "@vangogh/ui/icons";
import { useState, type ReactNode } from "react";
import type { LibraryItem, LibrarySummary, SkillInfo } from "@vangogh/engine";
import { libraryThumbnailUrl } from "../api/assets";
import { errorMessage, useFontRevision, useLibraries, useSkills } from "../api/queries";
import { Link } from "../navigation";

/** Every word of `query` appears in one of `fields` (any case). */
export function matches(query: string, ...fields: (string | undefined | null)[]): boolean {
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const text = fields.filter(Boolean).join(" ").toLowerCase();
  return words.every((w) => text.includes(w));
}

function ResourceSearch({ label, value, onChange }: { label: string; value: string; onChange: (v: string) => void }) {
  return <Input type="search" icon={<IconSearch />} aria-label={label} placeholder={label} value={value} onChange={(e) => onChange(e.target.value)} wrapperClassName="resource-head__search" />;
}

/** The component as the library draws it; its glyph until then, or when it can't be drawn. */
function ComponentPreview({ library, item }: { library: LibrarySummary; item: LibraryItem }) {
  const src = libraryThumbnailUrl(library.fileId, item.key, library.version, useFontRevision());
  const [state, setState] = useState<"loading" | "ready" | "failed">("loading");
  return (
    <span className="component-card__preview" data-state={state} aria-hidden="true">
      {state !== "ready" ? <IconComponentSet /> : null}
      {state !== "failed" ? <img src={src} alt="" draggable={false} loading="lazy" decoding="async" onLoad={() => setState("ready")} onError={() => setState("failed")} /> : null}
    </span>
  );
}

/**
 * Project ▸ Components (Atelier 265:748): the components its files publish, drawn by the library,
 * in a searchable gallery. Each opens its main component in the library file.
 */
export function ProjectComponents({ projectId, viewFiles }: { projectId: string; viewFiles?: () => void }) {
  const libraries = useLibraries();
  const [q, setQ] = useState("");
  if (libraries.isPending) return <Skeleton width="var(--ui-size-240)" height="var(--ui-size-16)" />;
  if (libraries.isError) return <p role="alert">{errorMessage(libraries.error)}</p>;
  const all = libraries.data
    .filter((l) => l.projectId === projectId)
    .flatMap((library) => library.items.filter((i) => i.kind === "component" || i.kind === "componentSet").map((item) => ({ library, item })));
  if (!all.length) return <CollectionEmpty action={viewFiles && <Button variant="secondary" onClick={viewFiles}>View files</Button>}>Publish a library from a file to share its components here.</CollectionEmpty>;
  const shown = all.filter(({ library, item }) => matches(q, item.name, item.page, item.frame, item.description, library.fileName));
  return (
    <section className="resources" aria-label="Published components">
      <div className="resource-head">
        <h2>Published components <span className="resource-head__count">{all.length}</span></h2>
        <ResourceSearch label="Search components" value={q} onChange={setQ} />
      </div>
      {shown.length ? (
        <ul className="component-grid">
          {shown.map(({ library, item }) => (
            <li key={`${library.fileId}:${item.key}`}>
              {/* The whole specimen is the one link to its main component (Q-04 843:1). */}
              <Link to="/files/$fileId" params={{ fileId: library.fileId }} search={{ node: item.key }} className="component-card"
                aria-label={`${item.name}, open main component`}>
                <ComponentPreview library={library} item={item} />
                <span className="component-card__caption">
                  <IconComponentSet className="component-card__icon" aria-hidden="true" />
                  <strong className="component-card__name u-truncate" title={item.name}>{item.name}</strong>
                  <IconArrowUpRight className="component-card__go" aria-hidden="true" />
                  <span className="component-card__meta">{[item.page ?? item.frame, `${library.fileName} v${library.version}`].filter(Boolean).map((t) => <span key={t} className="u-truncate">{t}</span>)}</span>
                </span>
              </Link>
            </li>
          ))}
        </ul>
      ) : (
        <p className="resource-note">No components match “{q.trim()}”.</p>
      )}
    </section>
  );
}

/*
 * Project ▸ Skills (Q-04 845:1): a task index. The built-in skills sit in four task groups under a
 * human action label, the exact slash command secondary on the right; a row opens its description in
 * place. Project and personal skills keep their own groups first. Presentation only: nothing here
 * runs, installs or enables a skill.
 */
type SkillGroup = { id: string; label: string; icon: ReactNode; tone: "ai" | "component" };
const TASKS: SkillGroup[] = [
  { id: "understand", label: "Understand the design", icon: <IconUnderstand />, tone: "ai" },
  { id: "layout", label: "Layout and devices", icon: <IconView />, tone: "ai" },
  { id: "components", label: "Components and states", icon: <IconComponentSet />, tone: "component" },
  { id: "content", label: "Content and style", icon: <IconPalette />, tone: "ai" },
];
const BUILTIN: Record<string, [group: string, label: string]> = {
  explain: ["understand", "Explain the selection"], "research-project": ["understand", "Research the project"],
  "design-sense": ["understand", "Check readability and attention"], "review-screen": ["understand", "Review a screen"],
  "fix-issues": ["understand", "Fix design issues"],
  "adapt-device": ["layout", "Adapt to another device"], "make-responsive": ["layout", "Make a screen responsive"],
  "convert-to-auto-layout": ["layout", "Convert to auto layout"], "fix-spacing": ["layout", "Even out spacing"],
  "polish-hierarchy": ["layout", "Clarify the hierarchy"],
  "extract-component": ["components", "Extract a component"], "insert-instance": ["components", "Insert an instance"],
  "generate-states": ["components", "Generate control states"], "make-variants-states": ["components", "Make state variants"],
  "icon-variants": ["components", "Draw matching icons"],
  "write-content": ["content", "Write interface copy"], "rename-layers": ["content", "Name layers"],
  "match-style": ["content", "Match the screen style"], "bind-tokens": ["content", "Bind design tokens"],
  "on-system-screen": ["content", "Design with this system"],
};
const ORDER = Object.keys(BUILTIN);
/** "brand-voice" → "Brand voice": a readable label for a skill without a built-in one. */
const humanize = (name: string) => { const t = name.replace(/[-_]+/g, " ").trim(); return t.charAt(0).toUpperCase() + t.slice(1); };
const skillLabel = (s: SkillInfo) => (s.source === "builtin" && BUILTIN[s.name]?.[1]) || humanize(s.name);
const ORIGIN_GROUPS: (SkillGroup & { source: SkillInfo["source"] })[] = [
  { id: "project", source: "project", label: "This project", icon: <IconOpenFolder />, tone: "ai" },
  { id: "user", source: "user", label: "Yours", icon: <IconUser />, tone: "ai" },
];

function SkillRow({ skill }: { skill: SkillInfo }) {
  const [open, setOpen] = useState(false);
  const id = `skill-${skill.source}-${skill.name}`;
  const more = !!skill.description || !!skill.overrides;
  return (
    <li className="skill-task" data-open={open || undefined}>
      <button type="button" className="skill-task__head" aria-expanded={more ? open : undefined} aria-controls={more ? id : undefined}
        disabled={!more} onClick={() => setOpen((o) => !o)}>
        <span className="skill-task__label u-truncate">{skillLabel(skill)}</span>
        <span className="skill-task__command">/{skill.name}</span>
        {more ? (open ? <IconChevronDown aria-hidden="true" /> : <IconChevronRight aria-hidden="true" />) : <span className="skill-task__slot" />}
      </button>
      {open && more ? <div className="skill-task__desc" id={id}>
        {skill.description ? <p>{skill.description}</p> : null}
        {skill.overrides ? <p className="skill-task__note">Replaces the {skill.overrides === "builtin" ? "built-in" : skill.overrides === "user" ? "personal" : "project"} skill of the same name.</p> : null}
      </div> : null}
      {skill.problems.map((p, i) => <p key={i} role="alert" className="skill-task__problem">{p.message}</p>)}
    </li>
  );
}

export function ProjectSkills({ projectId, viewFiles }: { projectId: string; viewFiles?: () => void }) {
  const skills = useSkills(projectId);
  const [q, setQ] = useState("");
  if (skills.isPending) return <Skeleton width="var(--ui-size-240)" height="var(--ui-size-16)" />;
  if (skills.isError) return <p role="alert">{errorMessage(skills.error)}</p>;
  if (!skills.data.length) return <CollectionEmpty action={viewFiles && <Button variant="secondary" onClick={viewFiles}>View files</Button>}>Add a skill from the Skills panel in a file.</CollectionEmpty>;
  const shown = skills.data.filter((s) => matches(q, s.name, s.description, skillLabel(s)));
  const builtinOnly = skills.data.every((s) => s.source === "builtin");
  const groups = [
    ...ORIGIN_GROUPS.map((g) => ({ ...g, skills: shown.filter((s) => s.source === g.source) })),
    ...TASKS.map((g) => ({ ...g, skills: shown.filter((s) => s.source === "builtin" && BUILTIN[s.name]?.[0] === g.id).sort((a, b) => ORDER.indexOf(a.name) - ORDER.indexOf(b.name)) })),
    { id: "other", label: "More built-in skills", icon: <IconMoreSkills />, tone: "ai" as const, skills: shown.filter((s) => s.source === "builtin" && !BUILTIN[s.name]) },
  ].filter((g) => g.skills.length);
  return (
    <section className="resources" aria-label="Skills">
      <div className="resource-head">
        <h2>{builtinOnly ? "Built-in skills" : "Skills"} <span className="resource-head__count">{skills.data.length}</span></h2>
        <span className="resource-head__hint"><IconSessions aria-hidden="true" />Use slash commands in AI chat</span>
        <ResourceSearch label="Search skills" value={q} onChange={setQ} />
      </div>
      {shown.length ? (
        <div className="skill-groups">
          {groups.map((g) => (
            <section key={g.id} className="skill-group" aria-label={g.label}>
              <h3 className="skill-group__title" data-tone={g.tone}>{g.icon}{g.label}</h3>
              <ul className="skill-tasks">{g.skills.map((skill) => <SkillRow key={skill.source + skill.name} skill={skill} />)}</ul>
            </section>
          ))}
        </div>
      ) : <p className="resource-note">No skills match “{q.trim()}”.</p>}
    </section>
  );
}
