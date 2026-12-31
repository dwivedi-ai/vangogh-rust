import { useRef, type KeyboardEvent } from "react";

/**
 * Blur and key handling of a text field that commits its draft when it loses focus (Enter blurs)
 * and cancels on Esc. Esc must not commit: `blur()` runs `onBlur` synchronously, inside the
 * current render's closure that still holds the typed draft, so the cancel is noted in a ref for
 * the duration of that blur rather than in state.
 */
export function useCommitField({ commit, cancel }: { commit: () => void; cancel: () => void }) {
  const cancelling = useRef(false);
  return {
    onBlur: () => {
      if (!cancelling.current) commit();
    },
    onKeyDown: (e: KeyboardEvent<HTMLInputElement>) => {
      if (e.key === "Enter") e.currentTarget.blur();
      else if (e.key === "Escape") {
        // The field's Esc: it cancels the edit, and nothing else (no deselect, no closing popover).
        e.stopPropagation();
        cancel();
        cancelling.current = true;
        e.currentTarget.blur();
        cancelling.current = false;
      }
    },
  };
}
