import { IconButton } from "@vangogh/ui";
import { IconClose, IconReturn } from "@vangogh/ui/icons";
import { returnToInstance, useReturnTo } from "./componentActions";

/** After Go to main component: a pill at the top of the canvas goes back to the instance (Figma's Return to instance). */
export function ReturnToInstance() {
  const from = useReturnTo((s) => s.from);
  if (!from?.length) return null;
  return (
    <div className="ds-return" data-overlay role="region" aria-label="Return to instance">
      <button type="button" className="ds-return__btn" onClick={returnToInstance}>
        <IconReturn aria-hidden />
        Return to instance
      </button>
      <IconButton label="Dismiss" icon={<IconClose />} size="sm" tooltip={false} onClick={() => useReturnTo.getState().set(null)} />
    </div>
  );
}
