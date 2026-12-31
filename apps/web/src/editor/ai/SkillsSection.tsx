import { Badge, Button, EmptyState, IconButton, Input, Menu, MenuContent, MenuItem, MenuSeparator, MenuTrigger, PanelHeader, ScrollArea, Skeleton, Tooltip, toast } from "@vangogh/ui";
import { IconAlert, IconArrowLeft, IconDuplicate, IconMore, IconPlay, IconPlus, IconSearch, IconSkill, IconTrash } from "@vangogh/ui/icons";
import { useEffect, useMemo, useRef, useState } from "react";
import { api, type SkillInfo, type SkillProblem } from "../../api";
import { errorMessage, useDeleteSkill, useSaveSkill, useSkill, useSkills } from "../../api/queries";
import { ConfirmDialog } from "../../components/ConfirmDialog";
import { askAi } from "./runs";
import { RESEARCH_SKILL, SCOPE_LABEL } from "./skills";
import { useEditor } from "../store";

/*
 * Skills panel (docs/16 § Skills, TODO P2.5.3): the project's skills by source, run on the
 * selection, read any SKILL.md, and write project skills with live validation. Built-in and user
 * skills are read-only here; "Duplicate to project" makes an editable copy.
 */

const SOURCE_LABEL: Record<SkillInfo["source"], string> = { project: "Project", user: "Yours", builtin: "Built-in" };

const TEMPLATE = `---
name: my-skill
description: One sentence about what this skill does.
scope: selection
mode: suggest
---
## Steps
1. Read the selection with get_outline.
2. …

## Rules
- Only change what the steps ask for.
`;

/** The frontmatter `name:` of a SKILL.md draft. */
const nameOf = (content: string) => /^name:\s*([^\s#]+)/m.exec(content)?.[1]?.trim() ?? "";

function useRunSkill() {
  const selection = useEditor((s) => s.selection);
  return {
    selection,
    reason: (s: SkillInfo) =>
      !s.valid
        ? "Fix the problems in this skill first"
        : s.load !== "manual"
          ? "It joins every design run by itself"
          : s.name === RESEARCH_SKILL
            ? "It runs as a research session"
            : s.scope !== "file" && !selection.length
              ? "Select layers to run it on"
              : null,
    run: (s: SkillInfo) => void askAi({ prompt: "", scope: selection, skill: s.name, skillScope: s.scope }),
  };
}

function SkillRow({ skill, onOpen }: { skill: SkillInfo; onOpen: () => void }) {
  const { reason, run } = useRunSkill();
  const blocked = reason(skill);
  return (
    <div className="skill-row" data-invalid={!skill.valid || undefined}>
      <button type="button" className="skill-row__main" onClick={onOpen} title={`Open /${skill.name}`}>
        {skill.valid ? <IconSkill className="skill-row__icon" /> : <IconAlert className="skill-row__icon skill-row__icon--bad" />}
        <span className="skill-row__text">
          <span className="skill-row__name u-mono">/{skill.name}</span>
          <span className="skill-row__desc">{skill.valid ? skill.description : (skill.problems[0]?.message ?? "Has problems")}</span>
        </span>
      </button>
      <Tooltip content={blocked ?? `Run /${skill.name} on the selection`}>
        <span className="skill-row__run">
          <IconButton label={`Run /${skill.name}`} tooltip={false} icon={<IconPlay />} size="sm" disabled={!!blocked} onClick={() => run(skill)} />
        </span>
      </Tooltip>
    </div>
  );
}

function ProblemList({ problems }: { problems: readonly SkillProblem[] }) {
  if (!problems.length) return null;
  return (
    <ul className="skill-problems" aria-label="Problems">
      {problems.map((p, i) => (
        <li key={i}>
          <IconAlert aria-hidden="true" />
          <span>
            {p.line ? <span className="u-mono skill-problems__line">Line {p.line}</span> : null}
            {p.message}
          </span>
        </li>
      ))}
    </ul>
  );
}

/** One skill (or a new one): its settings, a Run button and the SKILL.md editor. */
function SkillDetailView({ projectId, name, existing, onBack, onOpen }: { projectId: string; name: string | null; existing: SkillInfo[]; onBack: () => void; onOpen: (name: string) => void }) {
  const isNew = name === null;
  const q = useSkill(projectId, name);
  const save = useSaveSkill(projectId);
  const del = useDeleteSkill(projectId);
  const { reason, run } = useRunSkill();
  const [draft, setDraft] = useState<string | null>(null);
  const [problems, setProblems] = useState<SkillProblem[]>([]);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const area = useRef<HTMLTextAreaElement>(null);
  const skill = q.data;
  const editable = isNew || skill?.source === "project";
  const original = isNew ? TEMPLATE : (skill?.content ?? "");
  const content = draft ?? original;
  const dirty = isNew || (draft !== null && draft !== original);

  useEffect(() => setDraft(null), [name]);
  // Live validation while editing (debounced); saved skills show their stored problems.
  useEffect(() => {
    if (!editable) return setProblems(skill?.problems ?? []);
    let alive = true;
    const t = setTimeout(() => {
      api.validateSkill(content).then(
        (r) => alive && setProblems(r.problems),
        () => alive && setProblems([]),
      );
    }, 300);
    return () => {
      alive = false;
      clearTimeout(t);
    };
  }, [content, editable, skill?.problems]);

  const doSave = () => {
    const target = isNew ? nameOf(content) : name!;
    if (!target) return toast({ tone: "warning", title: "Give the skill a name", description: "Set `name:` in the frontmatter, e.g. name: tidy-spacing." });
    if (isNew && existing.some((s) => s.name === target && s.source === "project")) {
      return toast({ tone: "warning", title: `A project skill called /${target} already exists`, description: "Pick another name, or open it to edit." });
    }
    save.mutate(
      { name: target, content },
      {
        onSuccess: (d) => {
          setDraft(null);
          toast({ tone: "success", title: isNew ? `Created /${d.name}` : `Saved /${d.name}` });
          if (isNew) onOpen(d.name);
        },
        onError: (err) => toast({ tone: "danger", title: "Couldn't save the skill", description: errorMessage(err) }),
      },
    );
  };

  const duplicate = () => {
    if (!skill) return;
    const taken = new Set(existing.map((s) => s.name));
    let copy = `${skill.name}-copy`;
    for (let i = 2; taken.has(copy); i++) copy = `${skill.name}-copy-${i}`;
    save.mutate(
      { name: copy, content: skill.content.replace(/^name:.*$/m, `name: ${copy}`) },
      {
        onSuccess: (d) => {
          toast({ tone: "success", title: `Duplicated as /${d.name}`, description: "The copy lives in this project and can be edited." });
          onOpen(d.name);
        },
        onError: (err) => toast({ tone: "danger", title: "Couldn't duplicate the skill", description: errorMessage(err) }),
      },
    );
  };

  const title = isNew ? "New skill" : `/${name}`;
  const blocked = skill ? reason(skill) : "Save the skill first";
  return (
    <>
      <PanelHeader
        title={
          <span className="skill-head">
            <IconButton label="Back to skills" icon={<IconArrowLeft />} size="sm" onClick={onBack} />
            <span className="u-mono u-truncate">{title}</span>
          </span>
        }
        actions={
          skill ? (
            <Menu>
              <MenuTrigger asChild>
                <IconButton label="Skill actions" icon={<IconMore />} size="sm" />
              </MenuTrigger>
              <MenuContent align="end">
                <MenuItem icon={<IconDuplicate />} onSelect={duplicate}>Duplicate to project</MenuItem>
                {skill.source === "project" ? (
                  <>
                    <MenuSeparator />
                    <MenuItem icon={<IconTrash />} tone="danger" onSelect={() => setConfirmDelete(true)}>
                      Delete skill
                    </MenuItem>
                  </>
                ) : null}
              </MenuContent>
            </Menu>
          ) : null
        }
      />
      <ScrollArea>
        <div className="skill-detail">
          {!isNew && q.isLoading ? (
            <>
              <Skeleton width="70%" height="var(--ui-size-12)" />
              <Skeleton width="100%" height="var(--ui-size-180)" />
            </>
          ) : !isNew && q.isError ? (
            <EmptyState title="Couldn't open this skill" description={errorMessage(q.error)} action={<Button onClick={onBack}>Back</Button>} />
          ) : (
            <>
              {skill ? (
                <div className="skill-detail__meta">
                  <div className="skill-detail__badges">
                    <Badge tone={skill.source === "project" ? "scope" : "neutral"}>{SOURCE_LABEL[skill.source]}</Badge>
                    {skill.overrides ? <span className="u-muted">replaces the {SOURCE_LABEL[skill.overrides].toLowerCase()} one</span> : null}
                  </div>
                  {skill.valid ? <p className="skill-detail__desc">{skill.description}</p> : null}
                  {skill.valid ? (
                    <p className="skill-detail__facts">
                      {SCOPE_LABEL[skill.scope]} · {skill.tools ? (skill.tools.length ? `Tools: ${skill.tools.join(", ")}` : "Reads only, changes nothing") : "All design tools"}
                    </p>
                  ) : null}
                  <Tooltip content={blocked ?? `Run /${skill.name} on the selection`}>
                    <span className="skill-detail__run">
                      <Button variant="primary" size="sm" icon={<IconPlay />} disabled={!!blocked || dirty} onClick={() => run(skill)}>
                        Run on selection
                      </Button>
                    </span>
                  </Tooltip>
                </div>
              ) : (
                <p className="u-muted skill-detail__desc">
                  Write the skill below. It is saved in this project&apos;s <code className="u-mono">.vangogh/skills/</code> folder, named after <code className="u-mono">name:</code>.
                </p>
              )}
              <label className="skill-editor__label" htmlFor="skill-md">
                SKILL.md {editable ? null : <span className="u-muted">· read-only — duplicate it to make an editable copy</span>}
              </label>
              <textarea
                id="skill-md"
                ref={area}
                className="skill-editor"
                spellCheck={false}
                value={content}
                readOnly={!editable}
                rows={18}
                onChange={(e) => setDraft(e.target.value)}
                onKeyDown={(e) => {
                  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "s") {
                    e.preventDefault();
                    if (editable && dirty && !problems.length) doSave();
                  }
                  if (e.key === "Escape") {
                    // Leave the field: Tab indents here, so Esc (and Shift+Tab) are the way out.
                    e.preventDefault();
                    e.currentTarget.blur();
                  }
                  if (e.key === "Tab" && !e.shiftKey && !e.altKey && !e.metaKey && !e.ctrlKey && editable) {
                    // Indent instead of leaving the field (Markdown lists).
                    e.preventDefault();
                    const el = e.currentTarget;
                    const { selectionStart: a, selectionEnd: b } = el;
                    setDraft(content.slice(0, a) + "  " + content.slice(b));
                    requestAnimationFrame(() => el.setSelectionRange(a + 2, a + 2));
                  }
                }}
              />
              <ProblemList problems={problems} />
              {editable ? (
                <div className="skill-editor__bar">
                  {!isNew && dirty ? (
                    <Button variant="ghost" size="sm" onClick={() => setDraft(null)}>
                      Revert
                    </Button>
                  ) : null}
                  <Button variant="primary" size="sm" disabled={!dirty || problems.length > 0} loading={save.isPending} onClick={doSave}>
                    {isNew ? "Create skill" : "Save"}
                  </Button>
                </div>
              ) : null}
            </>
          )}
        </div>
      </ScrollArea>
      <ConfirmDialog
        open={confirmDelete}
        onOpenChange={setConfirmDelete}
        title={`Delete /${name}?`}
        description="Its SKILL.md is removed from this project's .vangogh/skills folder."
        confirmLabel="Delete skill"
        onConfirm={() => del.mutate(name!, { onSuccess: onBack })}
      />
    </>
  );
}

export function SkillsSection() {
  const projectId = useEditor((s) => s.projectId);
  const skills = useSkills(projectId);
  const [query, setQuery] = useState("");
  // null = the list; "" = a new skill; otherwise the open skill's name.
  const [open, setOpen] = useState<string | null>(null);
  const list = skills.data ?? [];
  const needle = query.trim().toLowerCase();
  const shown = useMemo(() => (needle ? list.filter((s) => `${s.name} ${s.description}`.toLowerCase().includes(needle)) : list), [list, needle]);

  if (projectId && open !== null) {
    return <SkillDetailView projectId={projectId} name={open || null} existing={list} onBack={() => setOpen(null)} onOpen={(n) => setOpen(n)} />;
  }
  const groups = (["project", "user", "builtin"] as const).map((src) => ({ src, items: shown.filter((s) => s.source === src) })).filter((g) => g.items.length);
  return (
    <>
      <PanelHeader title="Skills" actions={<IconButton label="New skill" icon={<IconPlus />} size="sm" disabled={!projectId} onClick={() => setOpen("")} />} />
      <div className="panel-search">
        <Input icon={<IconSearch />} placeholder="Search skills" aria-label="Search skills" value={query} onChange={(e) => setQuery(e.target.value)} />
      </div>
      <ScrollArea>
        <div className="skill-list">
          {skills.isLoading ? (
            [0, 1, 2, 3].map((i) => (
              <div key={i} className="skill-row skill-row--loading" aria-hidden="true">
                <Skeleton width="var(--ui-size-14)" height="var(--ui-size-14)" />
                <span className="skill-row__text">
                  <Skeleton width="45%" height="var(--ui-size-10)" />
                  <Skeleton width="85%" height="var(--ui-size-8)" />
                </span>
              </div>
            ))
          ) : skills.isError ? (
            <EmptyState title="Couldn't load skills" description={errorMessage(skills.error)} action={<Button onClick={() => void skills.refetch()}>Try again</Button>} />
          ) : !shown.length ? (
            <p className="list-note">No skills match “{query}”.</p>
          ) : (
            groups.map((g) => (
              <section key={g.src} aria-label={`${SOURCE_LABEL[g.src]} skills`}>
                <div className="list-label">{SOURCE_LABEL[g.src]}</div>
                {g.items.map((s) => (
                  <SkillRow key={s.name} skill={s} onOpen={() => setOpen(s.name)} />
                ))}
              </section>
            ))
          )}
          {skills.isSuccess && !list.some((s) => s.source === "project") && !needle ? (
            <p className="list-note">
              Project skills live in <code className="u-mono">.vangogh/skills/&lt;name&gt;/SKILL.md</code>. Press + to write one, or duplicate a built-in skill.
            </p>
          ) : null}
        </div>
      </ScrollArea>
    </>
  );
}
