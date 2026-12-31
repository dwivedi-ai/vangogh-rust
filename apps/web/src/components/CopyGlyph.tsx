import type { ReactNode } from "react";
import { IconCheck, IconCopy } from "@vangogh/ui/icons";

/**
 * The icon of a copy control: it turns into a check in place while `copied`, and a polite live
 * region says "Copied" once. Pair with `useCopy` (lib/useCopy.ts); the label beside it can switch
 * to "Copied" too. The two glyphs share one slot so nothing shifts.
 */
export function CopyGlyph({ copied, icon = <IconCopy /> }: { copied: boolean; icon?: ReactNode }) {
  return (
    <span className="copy-glyph" data-copied={copied || undefined} aria-hidden="true">
      <span className="copy-glyph__rest">{icon}</span>
      <span className="copy-glyph__done"><IconCheck /></span>
    </span>
  );
}

/** Announce a successful copy to assistive technology without moving focus. */
export function CopiedAnnouncement({ copied }: { copied: boolean }) {
  return <span className="u-sr-only" role="status" aria-live="polite">{copied ? "Copied" : ""}</span>;
}
