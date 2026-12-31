import { NumberInput, Select, Skeleton } from "@vangogh/ui";
import { IconPolicy } from "@vangogh/ui/icons";
import { ProjectGuidance } from "./ProjectGuidance";
import type { AiPolicy } from "../api";
import { errorMessage, useAiPolicy, useSetAiPolicy } from "../api/queries";
import { SettingsRow } from "./SettingsRow";

/** Project page → Settings: the project's AI policy (`.vangogh/config/ai-policy.json`, docs/16 § Safety). */
export function ProjectSettings({ projectId, readOnly = false }: { projectId: string; readOnly?: boolean }) {
  return <>
    <ProjectGuidance key={projectId} projectId={projectId} readOnly={readOnly} />
    <ProjectPolicy projectId={projectId} readOnly={readOnly} />
  </>;
}

function ProjectPolicy({ projectId, readOnly }: { projectId: string; readOnly: boolean }) {
  const policy = useAiPolicy(projectId);
  const save = useSetAiPolicy(projectId);
  const p = policy.data;
  const update = (patch: Partial<AiPolicy>) => save.mutate(patch);
  return (
    <section className="set-group project-settings" aria-label="AI policy">
      <h2 className="set-group__title"><IconPolicy data-tone="ai" aria-hidden="true" />AI policy</h2>
      {/* A plain group: the UA fieldset margin, padding and edge are reset at the source (app.css), so every
          label and control sits on the section's edges (Q-04 849:1). */}
      <fieldset className="set-group__body" disabled={readOnly}>
        {policy.isPending ? (
          <div className="set-row">
            <Skeleton width="60%" height="var(--ui-size-12)" />
          </div>
        ) : policy.isError ? (
          <div className="set-row u-muted">{errorMessage(policy.error)}</div>
        ) : (
          <>
            <SettingsRow label="Apply mode" desc="Allow canvas edits without a review. Each run is one undo step.">
              <Select
                ariaLabel="Apply mode"
                value={p!.allowApply ? "on" : "off"}
                onChange={(v) => update({ allowApply: v === "on" })}
                options={[
                  { value: "on", label: "Allowed" },
                  { value: "off", label: "Suggest only" },
                ]}
              />
            </SettingsRow>
            <SettingsRow label="What AI may change" desc="Set the widest canvas scope an agent can request.">
              <Select
                ariaLabel="What AI may change"
                value={p!.maxScope}
                onChange={(v) => update({ maxScope: v as AiPolicy["maxScope"] })}
                options={[
                  { value: "file", label: "Anything in a file" },
                  { value: "selection", label: "Only layers it's given" },
                ]}
              />
            </SettingsRow>
            <SettingsRow label="What AI may read" desc="Changing read access stops active runs. Staged edits stay available for review. New runs start with fresh context. Project styles and variables are shared.">
              <Select
                ariaLabel="What AI may read"
                value={p!.readScope ?? "file"}
                onChange={(v) => update({ readScope: v as AiPolicy["readScope"] })}
                options={[
                  { value: "file", label: "The whole file" },
                  { value: "pages", label: "The pages it works on" },
                  { value: "selection", label: "Only layers it's given" },
                ]}
              />
            </SettingsRow>
            <SettingsRow label="Web search" desc="Native tools and providers can still access the network when search is off.">
              <Select
                ariaLabel="Web search"
                value={p!.researchWeb === false ? "off" : "on"}
                onChange={(v) => update({ researchWeb: v === "on" })}
                options={[
                  { value: "on", label: "Allowed" },
                  { value: "off", label: "Off" },
                ]}
              />
            </SettingsRow>
            <SettingsRow label="Confirm deletions" desc="Suggestions that delete this many layers need an explicit accept. Removing a screen always does.">
              <NumberInput
                disabled={readOnly}
                className="set-number"
                label="≥"
                ariaLabel="Confirm deletes from"
                value={p!.confirmDeletesFrom}
                min={1}
                max={10000}
                step={1}
                precision={0}
                suffix="layers"
                onChange={(v) => v >= 1 && v !== p!.confirmDeletesFrom && update({ confirmDeletesFrom: Math.round(v) })}
              />
            </SettingsRow>
          </>
        )}
      </fieldset>
    </section>
  );
}
