import { overlayMetrics } from "@vangogh/ui";
import type { Node, NodeId } from "@vangogh/engine";
import { Popover, PopoverAnchor, PopoverContent } from "@vangogh/ui";
import { cloneElement, useState, type ReactElement, type ReactNode } from "react";
import { run, runAsOneStep } from "../doc/actions";
import { docSnapshot, useDoc } from "../doc/useFileSync";
import { VariablePicker } from "./VariablePicker";
import { activeModes, bindableField, leafOf, type BindableField } from "./variables";

/*
 * Binding a variable to a property field (Figma § 8): the field shows the bound variable as a
 * chip (leaf name; full path in the tooltip), "=" or the hover hexagon opens the picker of
 * variables its type and scope allow, Detach keeps the resolved value. One command each
 * (`variable.bind` / `variable.unbind`); a typed number replaces the binding (the edit command
 * unbinds, D29).
 */

interface Binding {
  paths: readonly string[];
  ids: readonly NodeId[];
  field: BindableField | null;
  /** The bound variable when every layer has the same one; "mixed" when they differ. */
  variable: NodeId | "mixed" | null;
  open: boolean;
  setOpen: (open: boolean) => void;
  /** Props for `NumberInput` (or any field showing a chip). */
  fieldProps: { token?: string; tokenTitle?: string; onDetach?: () => void; onApplyVariable?: () => void };
  bind: (variable: NodeId) => void;
  detach: () => void;
}

export function unbindVariable(ids: readonly NodeId[], path: string | readonly string[]) {
  return run({ command: "variable.unbind", args: { ids: [...ids], paths: typeof path === "string" ? [path] : [...path] } });
}

/**
 * The binding of `path` on the selected layers (null field: it can't take a variable there).
 * Several paths are one field (horizontal padding = left + right): bound together, one step.
 */
export function useBinding(nodes: readonly Node[], path: string | readonly string[]): Binding {
  const [open, setOpen] = useState(false);
  const paths = typeof path === "string" ? [path] : path;
  const ids = nodes.map((n) => n.id);
  const fields = nodes.flatMap((n) => paths.map((p) => bindableField(n.kind, p)));
  const field = fields.length && fields.every((f) => f && f.type === fields[0]!.type) ? fields[0]! : null;
  const bound = nodes.flatMap((n) => paths.map((p) => n.boundVariables?.[p] ?? null));
  const variable = bound.some((b) => b) ? (bound.every((b) => b === bound[0]) ? bound[0]! : "mixed") : null;
  const name = useDoc((s) => (variable && variable !== "mixed" ? (s.doc?.get(variable)?.name ?? null) : null));
  const detach = () => void unbindVariable(ids, paths);
  const bind = (v: NodeId) => {
    setOpen(false);
    void runAsOneStep(paths.map((p) => ({ command: "variable.bind", args: { ids: [...ids], path: p, variable: v } })));
  };
  const fieldProps: Binding["fieldProps"] = !field
    ? {}
    : variable
      ? { token: variable === "mixed" ? "Mixed" : name ? leafOf(name) : "Missing variable", tokenTitle: variable === "mixed" ? "Different variables" : (name ?? undefined), onDetach: detach, onApplyVariable: () => setOpen(true) }
      : { onApplyVariable: () => setOpen(true) };
  return { paths, ids, field, variable, open, setOpen, fieldProps, bind, detach };
}

/** A number field that takes a variable at `path`: the chip, "=", the hexagon and the picker. */
export function Bindable({ nodes, path, children }: { nodes: readonly Node[]; path: string | readonly string[]; children: ReactElement<Binding["fieldProps"]> }) {
  const binding = useBinding(nodes, path);
  return <BindingAnchor binding={binding}>{cloneElement(children, binding.fieldProps)}</BindingAnchor>;
}

/** Wraps a field: the variable picker opens anchored to it. */
export function BindingAnchor({ binding, children }: { binding: Binding; children: ReactNode }) {
  if (!binding.field) return <>{children}</>;
  const doc = docSnapshot().doc;
  const modes = doc ? activeModes(doc, binding.ids[0] ?? null) : {};
  return (
    <Popover open={binding.open} onOpenChange={binding.setOpen}>
      <PopoverAnchor asChild>
        <div className="binding-anchor">{children}</div>
      </PopoverAnchor>
      <PopoverContent className="vpick-pop" side="left" align="start" sideOffset={overlayMetrics.inspector} onOpenAutoFocus={(e) => e.preventDefault()}>
        <VariablePicker type={binding.field.type} field={binding.field} current={binding.variable === "mixed" ? null : binding.variable} modes={modes} onPick={binding.bind} onClose={() => binding.setOpen(false)} />
      </PopoverContent>
    </Popover>
  );
}
