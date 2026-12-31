import { Badge, Button, IconButton, toast } from "@vangogh/ui";
import { IconChevronDown, IconCopy, IconPencil, IconTrash } from "@vangogh/ui/icons";
import { useMemo, useState } from "react";
import { confirmAction } from "./ConfirmDialog";
import { useApp } from "../state/app";
import { MORE_ICON, TOOLS } from "../toolbar/tools";
import { allToolbarSets, checkCustomSet, customCopy, DEFAULT_TOOLBAR_SET, toolsInSet, type ToolbarSet } from "../toolbar/toolbar";

/*
 * Settings → Toolbar (TODO P1.4.6): pick the editor's toolbar set (built-in or custom), and make
 * custom sets by copying one and editing its JSON (validated live, same rules as built-ins).
 */

/** The set's buttons in order, as the toolbar draws them (dropdowns show their first tool). */
function Preview({ set }: { set: ToolbarSet }) {
  return (
    <span className="tbset__preview" aria-hidden="true">
      {set.groups.map((g, i) =>
        g.kind === "separator" ? (
          <span key={i} className="tbset__sep" />
        ) : (
          <span key={i} className="tbset__tool" data-accent={g.kind === "single" ? g.accent : undefined}>
            {g.kind === "overflow" ? MORE_ICON : TOOLS[g.items[0]].icon}
            {g.kind === "dropdown" ? <IconChevronDown className="tbset__chev" /> : null}
          </span>
        ),
      )}
    </span>
  );
}

export function ToolbarSettings() {
  const active = useApp((s) => s.toolbarSet);
  const custom = useApp((s) => s.customToolbars);
  const { setToolbarSet, setCustomToolbars } = useApp.getState();
  const sets = useMemo(() => allToolbarSets(custom), [custom]);
  const activeId = sets.some((s) => s.set.id === active) ? active : DEFAULT_TOOLBAR_SET;
  // Which custom entry is being edited (index into `custom`, or "new" for an unsaved copy).
  const [editing, setEditing] = useState<{ index: number | "new"; text: string } | null>(null);

  const customIndex = (id: string) =>
    custom.findIndex((t) => {
      try {
        return (JSON.parse(t) as { id?: unknown }).id === id;
      } catch {
        return false;
      }
    });
  const otherIds = (except?: string) => sets.map((s) => s.set.id).filter((id) => id !== except);
  const editingId = editing && editing.index !== "new" ? sets.find((s) => s.custom && customIndex(s.set.id) === editing.index)?.set.id : undefined;
  const check = editing ? checkCustomSet(editing.text, otherIds(editingId)) : null;

  const save = () => {
    if (!editing || !check?.ok) return;
    const next = [...custom];
    if (editing.index === "new") next.push(editing.text);
    else next[editing.index] = editing.text;
    setCustomToolbars(next);
    if (editing.index === "new" || active === editingId) setToolbarSet(check.set.id);
    setEditing(null);
    toast({ tone: "success", title: `Saved “${check.set.name}”`, description: "It's your toolbar now." });
  };

  const remove = async (set: ToolbarSet) => {
    const ok = await confirmAction({ title: `Delete “${set.name}”?`, description: "The toolbar set is removed from this browser.", confirmLabel: "Delete", tone: "danger" });
    if (!ok) return;
    setCustomToolbars(custom.filter((_, i) => i !== customIndex(set.id)));
    if (active === set.id) setToolbarSet(DEFAULT_TOOLBAR_SET);
    setEditing(null);
  };

  return (
    <>
      <section className="set-group" aria-label="Toolbar set">
        <h3 className="set-group__title">Toolbar set</h3>
        <div className="set-group__body" role="radiogroup" aria-label="Toolbar set">
          {sets.map(({ set, custom: isCustom }) => (
            <label key={set.id} className="tbset" data-active={set.id === activeId || undefined}>
              <input type="radio" name="toolbar-set" className="tbset__radio" checked={set.id === activeId} onChange={() => setToolbarSet(set.id)} />
              <span className="tbset__text">
                <span className="tbset__name">
                  {set.name}
                  {isCustom ? <Badge>Custom</Badge> : null}
                  {set.id === DEFAULT_TOOLBAR_SET ? <Badge>Default</Badge> : null}
                </span>
                <span className="tbset__desc">
                  {set.description ? `${set.description} · ` : ""}
                  {toolsInSet(set).length} tools
                </span>
                <Preview set={set} />
              </span>
              <span className="tbset__actions">
                <IconButton
                  label="Duplicate as a custom set"
                  icon={<IconCopy />}
                  size="sm"
                  onClick={(e) => {
                    e.preventDefault();
                    setEditing({ index: "new", text: customCopy(set, sets.map((s) => s.set.id)) });
                  }}
                />
                {isCustom ? (
                  <>
                    <IconButton
                      label="Edit"
                      icon={<IconPencil />}
                      size="sm"
                      onClick={(e) => {
                        e.preventDefault();
                        const i = customIndex(set.id);
                        setEditing({ index: i, text: custom[i]! });
                      }}
                    />
                    <IconButton
                      label="Delete"
                      icon={<IconTrash />}
                      size="sm"
                      onClick={(e) => {
                        e.preventDefault();
                        void remove(set);
                      }}
                    />
                  </>
                ) : null}
              </span>
            </label>
          ))}
        </div>
      </section>

      {editing ? (
        <section className="set-group" aria-label="Custom toolbar set">
          <h3 className="set-group__title">{editing.index === "new" ? "New custom set" : "Edit custom set"}</h3>
          <div className="set-group__body tbedit">
            <p className="u-muted tbedit__help">
              Groups are <code>single</code>, <code>dropdown</code>, <code>overflow</code> or <code>separator</code>; tools are listed in Settings → Keyboard.
              Saved in this browser.
            </p>
            <textarea
              className="tbedit__json u-mono"
              aria-label="Toolbar set JSON"
              spellCheck={false}
              value={editing.text}
              rows={Math.min(24, editing.text.split("\n").length + 1)}
              onChange={(e) => setEditing({ ...editing, text: e.target.value })}
              onKeyDown={(e) => {
                if ((e.metaKey || e.ctrlKey) && e.key === "s") {
                  e.preventDefault();
                  save();
                }
              }}
            />
            {check && !check.ok ? (
              <ul className="tbedit__errors" aria-live="polite">
                {check.errors.map((m) => (
                  <li key={m}>{m}</li>
                ))}
              </ul>
            ) : check?.ok ? (
              <div className="tbedit__ok" aria-live="polite">
                <Preview set={check.set} />
              </div>
            ) : null}
            <div className="tbedit__bar">
              <Button variant="ghost" onClick={() => setEditing(null)}>
                Cancel
              </Button>
              <Button variant="primary" disabled={!check?.ok} onClick={save}>
                {editing.index === "new" ? "Save and use" : "Save"}
              </Button>
            </div>
          </div>
        </section>
      ) : null}
    </>
  );
}
