import { useEffect, useState } from "react";

/**
 * A toggle answers at once: it shows `v` while `done` (the command) is in flight, then the
 * document's value again — the new one, or the old one if the command failed.
 */
export function useOptimistic<T>(value: T): [T, (v: T, done: Promise<unknown>) => void] {
  const [pending, setPending] = useState<{ v: T } | null>(null);
  useEffect(() => setPending(null), [value]);
  return [
    pending ? pending.v : value,
    (v, done) => {
      const mine = { v };
      setPending(mine);
      void done.finally(() => setPending((p) => (p === mine ? null : p)));
    },
  ];
}
