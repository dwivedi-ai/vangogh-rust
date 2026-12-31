import { Menu, MenuContent, MenuItem, MenuLabel, MenuRadioGroup, MenuRadioItem, MenuSeparator, MenuTrigger } from "@vangogh/ui";
import { IconChevronDown, IconDirections } from "@vangogh/ui/icons";
import { create } from "zustand";
import { useAiPolicy } from "../../api/queries";
import { useApp, type AiMode } from "../../state/app";
import { requestedMode } from "./runs";

/** A one-request choice per prompt surface. Settings owns the saved default;
 * picking a mode here never changes it or another composer. In memory only. */
export const useModeOverride = create<{
  modes: Record<string, AiMode>;
  pick: (surface: string, mode: AiMode, fallback: AiMode) => void;
  /** After a send, the surface returns to the saved default. */
  reset: (surface: string) => void;
}>()((set) => ({
  modes: {},
  pick: (surface, mode, fallback) => set((s) => {
    const modes = { ...s.modes };
    if (mode === fallback) delete modes[surface];
    else modes[surface] = mode;
    return { modes };
  }),
  reset: (surface) => set((s) => {
    if (!(surface in s.modes)) return s;
    const modes = { ...s.modes };
    delete modes[surface];
    return { modes };
  }),
}));

/** Both prompt surfaces submit the policy-adjusted mode that is visible at send time. */
export function useCanvasMode(projectId: string | null, surface: string) {
  const applyAllowed = useAiPolicy(projectId).data?.allowApply !== false;
  const saved = requestedMode(useApp(s => s.aiMode), applyAllowed);
  const picked = useModeOverride(s => s.modes[surface]);
  const mode = requestedMode(picked ?? saved, applyAllowed);
  return { applyAllowed, mode, saved, surface };
}

/** The trigger reads "Apply once" when it differs from the saved default (Settings ▸ AI). */
export function modeLabel(mode: AiMode, saved: AiMode) {
  const name = mode === "apply" ? "Apply" : "Suggest";
  return mode === saved ? name : `${name} once`;
}

/** "Edit mode" menu shared by the session composer and Quick Prompt. Two directions
 * (Suggest only, about twice the usage) sits under the modes when the surface offers it. */
export function ModeMenu({ mode, saved, applyAllowed, surface, directions }: ReturnType<typeof useCanvasMode> & {
  directions?: { disabled: boolean; start: () => void };
}) {
  const pick = useModeOverride(s => s.pick);
  const label = modeLabel(mode, saved);
  return (
    <Menu>
      <MenuTrigger asChild>
        <button type="button" className="composer__mode" data-mode={mode} aria-label={`Mode: ${label}`}>
          <span className="u-truncate">{label}</span><IconChevronDown aria-hidden />
        </button>
      </MenuTrigger>
      <MenuContent align="end" side="top" className="composer-menu">
        <MenuLabel>Edit mode</MenuLabel>
        <MenuRadioGroup value={mode} onValueChange={(next) => pick(surface, next as AiMode, saved)}>
          <MenuRadioItem value="suggest" hint={saved === "suggest" ? "Review first" : "Review first · this request"}>{modeLabel("suggest", saved)}</MenuRadioItem>
          <MenuRadioItem value="apply" disabled={!applyAllowed} className="composer-menu__apply"
            hint={!applyAllowed ? "Off in this project" : saved === "apply" ? "Commit at run end" : "Commit at run end · this request"}>
            {modeLabel("apply", saved)}
          </MenuRadioItem>
        </MenuRadioGroup>
        {directions && <>
          <MenuSeparator />
          <MenuItem icon={<IconDirections />} disabled={directions.disabled} hint="≈ 2× usage" className="composer-menu__cost" onSelect={directions.start}>
            Try 2 directions
          </MenuItem>
        </>}
      </MenuContent>
    </Menu>
  );
}
