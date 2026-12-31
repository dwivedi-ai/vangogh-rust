import { Menu, MenuContent, MenuItem, MenuLabel, MenuRadioGroup, MenuRadioItem, MenuSeparator, MenuTrigger } from "@vangogh/ui";
import { IconChevronDown, IconClose, IconScope, IconScopeSelection } from "@vangogh/ui/icons";
import { plural } from "../../lib/text";
import type { ContextChip } from "./chips";
import type { ScopeChoice } from "./composerImages";
import { SCOPE_LABEL } from "./skills";
import type { SkillInfo } from "../../api";

/** The effective target the next request may change, named the way the person sees it. */
export function scopeLabel(choice: ScopeChoice, attached: readonly Pick<ContextChip, "label">[], selection: number, remember = false, selectedName?: string): string {
  if (choice === "personal") return "Personal default";
  if (choice === "file") return "This file";
  if (choice === "page") return "This page";
  // One selected layer is named, so the person sees exactly what may change.
  if (choice === "selection") return selection === 1 && selectedName ? selectedName : selection ? `Selection (${selection})` : "Selection";
  if (attached.length === 1) return attached[0]!.label;
  if (attached.length) return plural(attached.length, "layer");
  return remember ? "Whole project" : "Whole file";
}

/** Scope chip and its "Canvas edits" menu. Removing the last attachment widens to the
 * whole file at once; the chip then names it, so the change is never silent. */
export function ScopeMenu({ choice, chips, selection, selectedName, remember, skill, onChoose, onRemove }: {
  choice: ScopeChoice;
  chips: readonly ContextChip[];
  selection: number;
  /** The name of the one selected layer, if exactly one is selected. */
  selectedName?: string;
  remember: boolean;
  /** A slash skill fixes its own scope. */
  skill?: Pick<SkillInfo, "name" | "scope">;
  onChoose: (choice: ScopeChoice) => void;
  onRemove: (ids: readonly string[]) => void;
}) {
  if (skill) {
    return (
      <span className="composer__scope u-truncate" title={`/${skill.name} sets the scope for canvas edits`}>
        <IconScope aria-hidden />{SCOPE_LABEL[skill.scope]}
      </span>
    );
  }
  const attached = chips.filter((c) => c.nodeId);
  const label = scopeLabel(choice, attached, selection, remember, selectedName);
  const whole = remember ? "Whole project" : "Whole file";
  const removable = choice === "attached" && attached.length > 0;
  return (
    <span className="composer__scope" data-removable={removable || undefined}>
      <Menu>
        <MenuTrigger asChild>
          <button type="button" className="composer__scope-trigger"
            aria-label={`${remember ? "Decision scope" : "What the AI may change on the canvas"}: ${label}`}>
            {choice === "selection" ? <IconScopeSelection aria-hidden /> : <IconScope aria-hidden />}
            <span className="u-truncate">{label}</span>
            {!removable && <IconChevronDown aria-hidden />}
          </button>
        </MenuTrigger>
        <MenuContent align="start" side="top" className="composer-menu">
          <MenuLabel>{remember ? "Decision applies to" : "Canvas edits"}</MenuLabel>
          <MenuRadioGroup value={choice === "attached" && !attached.length ? "whole" : choice} onValueChange={(v) => {
            if (v !== "whole") return onChoose(v as ScopeChoice);
            if (attached.length) onRemove(attached.map((c) => c.id));
            onChoose("attached");
          }}>
            {attached.length > 0 && <MenuRadioItem value="attached" hint="Attached">{scopeLabel("attached", attached, 0)}</MenuRadioItem>}
            <MenuRadioItem value="selection" disabled={!selection}>{scopeLabel("selection", [], selection, false, selectedName)}</MenuRadioItem>
            <MenuRadioItem value="page">This page</MenuRadioItem>
            {remember && <MenuRadioItem value="file">This file</MenuRadioItem>}
            <MenuRadioItem value="whole">{whole}</MenuRadioItem>
            {remember && <MenuRadioItem value="personal" hint="Review first">Personal default</MenuRadioItem>}
          </MenuRadioGroup>
          {attached.length > 1 && <>
            <MenuSeparator />
            {attached.map((c) => (
              <MenuItem key={c.id} icon={<IconClose />} onSelect={() => onRemove([c.id])}>Remove {c.label}</MenuItem>
            ))}
          </>}
        </MenuContent>
      </Menu>
      {removable && (
        <button type="button" className="composer__scope-remove"
          aria-label={attached.length === 1 ? `Remove ${attached[0]!.label}` : "Remove attached layers"}
          onClick={() => onRemove(attached.map((c) => c.id))}>
          <IconClose aria-hidden />
        </button>
      )}
    </span>
  );
}
