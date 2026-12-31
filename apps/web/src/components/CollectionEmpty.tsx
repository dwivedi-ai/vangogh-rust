import type { ReactNode } from "react";
import { Link, type LinkProps } from "../navigation";

/**
 * An empty collection (S-02b § 6): one sentence and the first useful action, no decorative panel
 * or icon. A filtered collection with no matches is not empty: it keeps its controls and offers
 * Clear search instead.
 */
export function CollectionEmpty({ children, action }: { children: ReactNode; action?: ReactNode }) {
  return (
    <div className="collection-empty">
      <p>{children}</p>
      {action ?? null}
    </div>
  );
}

/** An empty state's action when it goes somewhere: a link drawn as a secondary button. */
export function LinkButton({ children, ...link }: LinkProps & { children: ReactNode }) {
  return (
    <Link {...link} className="bui-btn" data-variant="secondary" data-size="md">
      {children}
    </Link>
  );
}
