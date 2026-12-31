import { overlayMetrics } from "@vangogh/ui";
import type { ComponentPropertyValue, DocMirror, Node, NodeId } from "@vangogh/engine";
import { IconButton, Input, Popover, PopoverAnchor, PopoverContent, Select, useCommitField } from "@vangogh/ui";
import { IconInstance, IconPlus } from "@vangogh/ui/icons";
import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { useOptimistic } from "./useOptimistic";
import { run } from "../doc/actions";
import { docSnapshot, useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";
import { exposedInstances, instanceProperties, mainLabel, propertyOwner, slotCount, toggleValues, type InstanceProperty } from "./properties";
import { SwapPicker } from "./SwapPicker";

/*
 * An instance's property controls (Figma § 2), in the definitions' order with variants first: a
 * variant dropdown (no icon), a True/False variant as a toggle, a boolean toggle, a text field
 * (commits on Enter or blur), an instance-swap dropdown (instance icon, preferred values first).
 * Hovering a row highlights the layer it drives. A slot shows how many layers it holds (an orange
 * note when that breaks its limits — guidance, never a block) and + Add instances (the picker opens
 * on the preferred ones). Exposed nested instances follow as their own groups. Each change is one
 * command, one undo step.
 */

function set(id: NodeId, key: string, value: ComponentPropertyValue) {
  return run({ command: "instance.setProperties", args: { id, properties: { [key]: value } } });
}

/** The layer of `instance` a property drives (its copy of the main's wired layer), for the hover highlight. */
function drivenLayer(doc: DocMirror, instance: NodeId, key: string): NodeId | null {
  const stack = [...doc.children(instance)];
  while (stack.length) {
    const id = stack.shift()!;
    const refs = doc.get(id)?.componentPropertyReferences;
    if (refs && Object.values(refs).includes(key)) return id;
    stack.push(...doc.children(id));
  }
  return null;
}

export function InstanceProperties({ instance }: { instance: Node }) {
  const props = useDoc((s) => (s.doc ? instanceProperties(s.doc, instance) : []), (a, b) => a.length === b.length && a.every((p, i) => p.key === b[i]!.key && p.value === b[i]!.value && p.def === b[i]!.def));
  const exposed = useDoc((s) => (s.doc ? exposedInstances(s.doc, instance.id) : []), (a, b) => a.length === b.length && a.every((n, i) => n === b[i]));
  if (!props.length && !exposed.length) return null;
  return (
    <div className="iprops">
      {props.map((p) => (
        <PropertyControl key={p.key} instance={instance.id} prop={p} />
      ))}
      {exposed.map((n) => (
        <div key={n.id} className="iprops__nested">
          <div className="iprops__nested-name">
            <IconInstance />
            <span className="u-truncate">{n.name}</span>
          </div>
          <InstanceProperties instance={n} />
        </div>
      ))}
    </div>
  );
}

function PropertyControl({ instance, prop }: { instance: NodeId; prop: InstanceProperty }) {
  const rowRef = useRef<HTMLDivElement>(null);
  // Native enter/leave (the DOM's tree): React's follow portals, so a picker opened from the row
  // would count as the row, and closing it under the pointer would leave the highlight on.
  useEffect(() => {
    const el = rowRef.current;
    if (!el) return;
    const driven = () => {
      const doc = docSnapshot().doc;
      return doc ? drivenLayer(doc, instance, prop.key) : null;
    };
    const enter = () => useEditor.getState().setHover(driven(), true);
    // Only its own highlight: the pointer may already be over something else.
    const leave = () => {
      const { hover, setHover } = useEditor.getState();
      if (hover !== null && hover === driven()) setHover(null);
    };
    el.addEventListener("mouseenter", enter);
    el.addEventListener("mouseleave", leave);
    return () => {
      el.removeEventListener("mouseenter", enter);
      el.removeEventListener("mouseleave", leave);
      leave();
    };
  }, [instance, prop.key]);
  return (
    <div ref={rowRef} className="prop-row iprops__row">
      <span className="prop-label u-truncate" title={prop.name}>
        {prop.name}
      </span>
      <Control instance={instance} prop={prop} />
    </div>
  );
}

function Control({ instance, prop }: { instance: NodeId; prop: InstanceProperty }) {
  const t = prop.def.type;
  const [shown, show] = useOptimistic(prop.value);
  if (t === "variant") {
    const toggle = toggleValues(prop.options);
    if (toggle)
      return (
        <label className="iprops__toggle">
          <input
            type="checkbox"
            role="switch"
            aria-label={prop.name}
            checked={shown === toggle.on}
            onChange={(e) => {
              const v = e.currentTarget.checked ? toggle.on : toggle.off;
              show(v, set(instance, prop.key, v));
            }}
          />
          <span>{String(shown ?? "")}</span>
        </label>
      );
    const value = typeof prop.value === "string" ? prop.value : "";
    return (
      <Select<string>
        ariaLabel={prop.name}
        value={value}
        onChange={(v) => v !== value && void set(instance, prop.key, v)}
        options={[...(prop.options.includes(value) ? [] : [{ value, label: value || "—", disabled: true }]), ...prop.options.map((o) => ({ value: o, label: o }))]}
      />
    );
  }
  if (t === "boolean")
    return (
      <label className="iprops__toggle">
        <input
          type="checkbox"
          role="switch"
          aria-label={prop.name}
          checked={shown === true}
          onChange={(e) => {
            const v = e.currentTarget.checked;
            show(v, set(instance, prop.key, v));
          }}
        />
        <span>{shown === true ? "True" : "False"}</span>
      </label>
    );
  if (t === "text") return <TextControl instance={instance} prop={prop} />;
  if (t === "instanceSwap") return <SwapControl instance={instance} prop={prop} />;
  return <SlotControl instance={instance} prop={prop} />;
}

function SlotControl({ instance, prop }: { instance: NodeId; prop: InstanceProperty }) {
  const [open, setOpen] = useState(false);
  const slot = useDoc((s) => (s.doc ? drivenLayer(s.doc, instance, prop.key) : null));
  const count = useDoc((s) => (slot && s.doc ? s.doc.children(slot).length : 0));
  const settings = prop.def.slotSettings ?? {};
  const note = slotCount(count, settings);
  const preferred = prop.def.preferredValues ?? [];
  const add = (component: NodeId) => {
    const doc = docSnapshot().doc;
    const s = slot ? doc?.get(slot) : undefined;
    if (!s) return;
    // At the end of an auto-layout slot; top-left in a plain one.
    void run({ command: "instance.create", args: { component, parent: s.id, ...(s.autoLayout ? { position: doc!.children(s.id).length } : { x: 0, y: 0 }) } });
  };
  // Not its own component (an instance can't hold itself), nor, when the slot says so, anything but the preferred ones.
  const exclude = (id: NodeId) => {
    const doc = docSnapshot().doc;
    const own = doc?.get(instance)?.instance?.componentId;
    if (!doc || !own) return false;
    const ownOwner = propertyOwner(doc, own)?.id;
    return propertyOwner(doc, id)?.id === ownOwner || (!!settings.allowPreferredValuesOnly && !preferred.some((p) => p.key === id));
  };
  return (
    <div className="iprops__slot">
      <span className="iprops__slot-count u-truncate" data-breach={note.breach || undefined} title={note.title}>
        {note.label}
      </span>
      <Popover open={open} onOpenChange={setOpen}>
        <PopoverAnchor asChild>
          <IconButton label="Add instances" icon={<IconPlus />} size="sm" disabled={!slot} onClick={() => setOpen(true)} />
        </PopoverAnchor>
        <PopoverContent className="vpick-pop" side="left" align="start" sideOffset={overlayMetrics.inspector} onOpenAutoFocus={(e) => e.preventDefault()}>
          <SwapPicker title="Add instances" current={null} preferred={preferred} exclude={exclude} onPick={add} onClose={() => setOpen(false)} />
        </PopoverContent>
      </Popover>
    </div>
  );
}

function TextControl({ instance, prop }: { instance: NodeId; prop: InstanceProperty }) {
  const value = typeof prop.value === "string" ? prop.value : "";
  const [draft, setDraft] = useState<string | null>(null);
  const commit = () => {
    const d = draft;
    setDraft(null);
    if (d !== null && d !== value) void set(instance, prop.key, d);
  };
  const field = useCommitField({ commit, cancel: () => setDraft(null) });
  return <Input aria-label={prop.name} value={draft ?? value} onChange={(e) => setDraft(e.target.value)} onBlur={field.onBlur} onKeyDown={(e: KeyboardEvent<HTMLInputElement>) => (e.stopPropagation(), field.onKeyDown(e))} />;
}

function SwapControl({ instance, prop }: { instance: NodeId; prop: InstanceProperty }) {
  const [open, setOpen] = useState(false);
  const current = typeof prop.value === "string" ? prop.value : null;
  const name = useDoc((s) => {
    const m = current ? s.doc?.get(current) : undefined;
    return m && s.doc ? mainLabel(s.doc, m).label : "None";
  });
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverAnchor asChild>
        <button type="button" className="props__chooser" aria-label={`${prop.name}: ${name}`} onClick={() => setOpen(true)}>
          <IconInstance />
          <span className="u-truncate">{name}</span>
        </button>
      </PopoverAnchor>
      <PopoverContent className="vpick-pop" side="left" align="start" sideOffset={overlayMetrics.inspector} onOpenAutoFocus={(e) => e.preventDefault()}>
        <SwapPicker
          title={prop.name}
          current={current}
          preferred={prop.def.preferredValues ?? []}
          onPick={(id) => {
            setOpen(false);
            void set(instance, prop.key, id);
          }}
          onClose={() => setOpen(false)}
        />
      </PopoverContent>
    </Popover>
  );
}
