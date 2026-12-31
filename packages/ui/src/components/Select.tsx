import { IconChevronDown } from "../icons";
import { useState, type ReactNode } from "react";
import { Menu, MenuContent, MenuLabel, MenuRadioGroup, MenuRadioItem, MenuSearch, MenuSeparator, MenuTrigger } from "./Menu";
import { OverflowText } from "./Tooltip";

export interface SelectOption<T extends string = string> {
  value: T;
  label: string;
  hint?: ReactNode;
  disabled?: boolean;
}

export interface SelectProps<T extends string = string> {
  value: T;
  options: SelectOption<T>[];
  onChange: (value: T) => void;
  ariaLabel: string;
  variant?: "field" | "chip" | "ghost";
  /** Extra items rendered under the options (e.g. actions). */
  footer?: ReactNode;
  align?: "start" | "center" | "end";
  className?: string;
  menuClassName?: string;
  leading?: ReactNode;
  /** Unavailable: disabled ink, no menu. */
  disabled?: boolean;
  /** A pinned search over the options (M-01: data lists of menuMetrics.searchAt items or more). */
  searchable?: boolean;
}

/** Case-insensitive match on everything a row says, its hidden text included. */
const matches = (o: SelectOption, q: string) => `${o.label} ${typeof o.hint === "string" ? o.hint : ""} ${o.value}`.toLowerCase().includes(q);

export function Select<T extends string = string>({ value, options, onChange, ariaLabel, variant = "field", footer, align = "start", className, menuClassName, leading, disabled, searchable }: SelectProps<T>) {
  const current = options.find((o) => o.value === value);
  const [query, setQuery] = useState("");
  const q = searchable ? query.trim().toLowerCase() : "";
  const shown = q ? options.filter((o) => matches(o, q)) : options;
  return (
    <Menu onOpenChange={(open) => { if (!open) setQuery(""); }}>
      <MenuTrigger asChild disabled={disabled}>
        <button type="button" className={["bui-select", className].filter(Boolean).join(" ")} data-variant={variant} aria-label={`${ariaLabel}: ${current?.label ?? value}`} disabled={disabled}>
          {leading}
          <span className="u-truncate">{current?.label ?? value}</span>
          <IconChevronDown />
        </button>
      </MenuTrigger>
      <MenuContent
        align={align}
        className={menuClassName}
        header={searchable ? <MenuSearch value={query} onChange={setQuery} placeholder={`Find ${ariaLabel.toLowerCase()}`} label={`Find ${ariaLabel.toLowerCase()}`} /> : undefined}
      >
        <MenuRadioGroup value={value} onValueChange={(v) => onChange(v as T)}>
          {shown.map((o) => (
            <MenuRadioItem key={o.value} value={o.value} hint={o.hint} disabled={o.disabled}>
              {/* M-01 §6: a long option (a project name) ends in an ellipsis and shows whole after the tooltip delay. */}
              <OverflowText text={o.label} />
            </MenuRadioItem>
          ))}
        </MenuRadioGroup>
        {q && !shown.length ? <MenuLabel>No matches for “{query.trim()}”</MenuLabel> : null}
        {footer ? (
          <>
            <MenuSeparator />
            {footer}
          </>
        ) : null}
      </MenuContent>
    </Menu>
  );
}
