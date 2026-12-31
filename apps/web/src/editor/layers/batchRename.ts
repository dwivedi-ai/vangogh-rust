/*
 * Batch rename (P3.8, Figma's ⌘R on several layers): "Rename to" with $& (the current name) and
 * $n / $nn / $nnn (a number counting up from "start", zero-padded); with "Match" set, only that
 * text inside each name is replaced. Layers are numbered top to bottom as the panel lists them.
 */

interface RenameRule {
  /** Text to find in each name (empty = rename the whole name). */
  match: string;
  /** The new name, or what replaces the match. */
  to: string;
  start: number;
}

/** "$n", "$nn"… → the number, zero-padded to the count of n's; "$&" → the current name. */
function expand(template: string, current: string, n: number): string {
  return template.replace(/\$(n+)|\$&/g, (_tok, ns: string | undefined) => (ns ? String(n).padStart(ns.length, "0") : current));
}

export function renamed(names: readonly string[], rule: RenameRule): string[] {
  return names.map((name, i) => {
    const n = rule.start + i;
    if (rule.match) return name.split(rule.match).join(expand(rule.to, rule.match, n));
    return expand(rule.to, name, n);
  });
}
