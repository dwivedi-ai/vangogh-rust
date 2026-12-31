import { IconCheck } from "@vangogh/ui/icons";
import { useRef, type ReactNode } from "react";
import { rovingIndex } from "./roving";

interface Choice<T extends string> {
  value: T;
  label: string;
  /** A small picture of the choice, drawn in its own theme. */
  sample: ReactNode;
}

/**
 * A radio group of picture samples (Settings ▸ Appearance, Atelier 562:1). One tab stop; the
 * arrow keys, Home and End move and select, as a native radio group does.
 */
export function ChoiceSamples<T extends string>({ label, value, choices, onChange, className }: {
  label: string; value: T; choices: readonly Choice<T>[]; onChange: (value: T) => void; className?: string;
}) {
  const refs = useRef<(HTMLButtonElement | null)[]>([]);
  const current = Math.max(0, choices.findIndex((c) => c.value === value));
  return (
    <div role="radiogroup" aria-label={label} className={["choice-samples", className].filter(Boolean).join(" ")}>
      {choices.map((c, i) => {
        const checked = i === current;
        return (
          <button
            key={c.value}
            ref={(el) => void (refs.current[i] = el)}
            type="button"
            role="radio"
            aria-checked={checked}
            tabIndex={checked ? 0 : -1}
            className="choice-sample"
            onClick={() => onChange(c.value)}
            onKeyDown={(e) => {
              const next = rovingIndex(i, e.key, choices.length);
              if (next === null) return;
              e.preventDefault();
              onChange(choices[next]!.value);
              refs.current[next]?.focus();
            }}
          >
            <span className="choice-sample__picture" aria-hidden="true">{c.sample}</span>
            <span className="choice-sample__label">
              {c.label}
              {checked ? <IconCheck aria-hidden="true" /> : null}
            </span>
          </button>
        );
      })}
    </div>
  );
}
