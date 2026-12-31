import { overlayMetrics } from "@vangogh/ui";
import type { NodeId, VersionInfo } from "@vangogh/engine";
import { Button, Popover, PopoverAnchor, PopoverContent, Spinner } from "@vangogh/ui";
import { IconDevices } from "@vangogh/ui/icons";
import { useState } from "react";
import { errorMessage, useScreenRestorePlan } from "../../api/queries";
import { plural } from "../../lib/text";
import { componentOptIn, layersChanged, restoreScreen } from "../versions/history";

/*
 * "Restore this screen" (D33) in the version preview: the screen selected on the earlier version
 * comes back on its own. First what it changes (from the server's dry run), then one row per
 * component the screen uses whose design changed since — unticked: today's components stay
 * unless the person asks (Decision Kit: nothing pre-selected), and each row says what else it
 * would change ("used on 12 other screens"). Cancel and Restore carry equal weight.
 */
export function RestoreScreen({ fileId, version, screen, name }: { fileId: string; version: VersionInfo; screen: NodeId; name: string }) {
  const [open, setOpen] = useState(false);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverAnchor asChild>
        <Button variant="secondary" size="sm" icon={<IconDevices />} onClick={() => setOpen(true)} title={`Restore only “${name}” from this version`}>
          Restore this screen
        </Button>
      </PopoverAnchor>
      <PopoverContent className="rs-pop" side="bottom" align="end" sideOffset={overlayMetrics.edge}>
        {open ? <Plan fileId={fileId} version={version} screen={screen} name={name} onClose={() => setOpen(false)} /> : null}
      </PopoverContent>
    </Popover>
  );
}

function Plan({ fileId, version, screen, name, onClose }: { fileId: string; version: VersionInfo; screen: NodeId; name: string; onClose: () => void }) {
  const plan = useScreenRestorePlan(fileId, version.id, screen);
  const [picked, setPicked] = useState<ReadonlySet<NodeId>>(new Set());
  const [busy, setBusy] = useState(false);
  const p = plan.data;
  const n = p ? layersChanged(p.layers) : 0;
  return (
    <div className="rs" role="dialog" aria-label={`Restore “${name}”`}>
      <p className="rs__title u-truncate">Restore “{name}”</p>
      {plan.isPending ? (
        <p className="rs__line">
          <Spinner label="Working out what changes" /> Working out what changes…
        </p>
      ) : plan.isError ? (
        <p className="rs__line" data-tone="failed">{errorMessage(plan.error)}</p>
      ) : (
        <>
          <p className="rs__line">
            {!p!.exists ? `Brings the screen back (deleted since): ${plural(n, "layer")}.` : n ? `${plural(n, "layer")} on this screen ${n === 1 ? "goes" : "go"} back to this version.` : "This screen already is like this version."}
          </p>
          {p!.components.length ? (
            <fieldset className="rs__components">
              <legend className="rs__note">Its components keep today's design. Restore one too, and every screen using it changes:</legend>
              {p!.components.map((c) => {
                const o = componentOptIn(c);
                return (
                  <label key={c.id} className="rs__opt">
                    <input
                      type="checkbox"
                      checked={picked.has(c.id)}
                      onChange={(e) => {
                        const next = new Set(picked);
                        if (e.currentTarget.checked) next.add(c.id);
                        else next.delete(c.id);
                        setPicked(next);
                      }}
                    />
                    <span className="rs__opt-text">
                      <span className="u-truncate">{o.label}</span>
                      <span className="rs__opt-detail">{o.detail}</span>
                    </span>
                  </label>
                );
              })}
            </fieldset>
          ) : null}
        </>
      )}
      <div className="rs__actions">
        <Button variant="secondary" size="sm" onClick={onClose}>
          Cancel
        </Button>
        <Button
          variant="primary"
          size="sm"
          loading={busy}
          disabled={!p || (n === 0 && picked.size === 0)}
          onClick={async () => {
            setBusy(true);
            const ok = await restoreScreen(fileId, version, screen, name, [...picked]);
            setBusy(false);
            if (ok) onClose();
          }}
        >
          Restore screen
        </Button>
      </div>
    </div>
  );
}
