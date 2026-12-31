import { useCallback, useEffect, useRef, useState } from "react";
import { toast } from "@vangogh/ui";
import { errorMessage } from "../api/queries/cache";

/** How long a copy control shows its confirmation before returning to rest. */
const COPIED_MS = 1600;

/**
 * Copy text with the confirmation in place: `copied` turns true for {@link COPIED_MS}, so the
 * control that was pressed can swap its icon and label. Only a failure raises a message, since it
 * needs the person's attention (they must copy by hand).
 */
export function useCopy(failure = "Couldn’t copy") {
  const [copied, setCopied] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const copy = useCallback(
    async (text: string) => {
      try {
        await navigator.clipboard.writeText(text);
        clearTimeout(timer.current);
        setCopied(true);
        timer.current = setTimeout(() => setCopied(false), COPIED_MS);
        return true;
      } catch (err) {
        toast({ tone: "danger", title: failure, description: errorMessage(err) });
        return false;
      }
    },
    [failure],
  );
  return { copied, copy };
}
