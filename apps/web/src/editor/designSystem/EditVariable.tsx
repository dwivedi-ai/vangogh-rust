import type { NodeId, VariableScope } from "@vangogh/engine";
import { IconButton, Input, Menu, MenuContent, MenuItem, MenuTrigger, Tabs, TabsContent, TabsList, TabsTrigger, useCommitField } from "@vangogh/ui";
import { IconClose, IconMinus, IconPhone, IconPlus, IconWeb } from "@vangogh/ui/icons";
import { useEffect, useState } from "react";
import { useDoc } from "../doc/useFileSync";
import * as cmd from "./variableCommands";
import { SCOPE_OPTIONS, scopeChecked, TYPE_LABEL, toggleScope } from "./variables";

/*
 * Edit variable (Figma: hover a row ▸ Edit variable): name, description, code syntax per
 * platform (Web / Android / iOS, at most one each), Hide from publishing, and the Scope tab —
 * which pickers offer the variable. Each field commits on Enter / blur as one command.
 */

const PLATFORMS = [
  { id: "web", label: "Web", placeholder: "var(--color-bg)" },
  { id: "android", label: "Android", placeholder: "colorBg" },
  { id: "ios", label: "iOS", placeholder: "Color.bg" },
] as const;

type Platform = (typeof PLATFORMS)[number]["id"];

function CommitText({ label, value, placeholder, multiline, onCommit, autoFocus }: { label: string; value: string; placeholder?: string; multiline?: boolean; onCommit: (v: string) => void; autoFocus?: boolean }) {
  const [draft, setDraft] = useState<string | null>(null);
  const commit = () => {
    const d = draft;
    setDraft(null);
    if (d !== null && d.trim() !== value) onCommit(d.trim());
  };
  const field = useCommitField({ commit, cancel: () => setDraft(null) });
  const common = {
    "aria-label": label,
    value: draft ?? value,
    placeholder,
    spellCheck: false,
    autoFocus,
    onBlur: field.onBlur,
  };
  return multiline ? (
    <textarea
      className="vedit__textarea"
      rows={2}
      {...common}
      onChange={(e) => setDraft(e.target.value)}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === "Enter" && !e.shiftKey) {
          e.preventDefault();
          e.currentTarget.blur();
        } else if (e.key === "Escape") field.onKeyDown(e as unknown as React.KeyboardEvent<HTMLInputElement>);
      }}
    />
  ) : (
    <Input {...common} onChange={(e) => setDraft(e.target.value)} onKeyDown={(e) => (e.stopPropagation(), field.onKeyDown(e))} />
  );
}

export function EditVariable({ id, onClose }: { id: NodeId; onClose: () => void }) {
  const node = useDoc((s) => s.doc?.get(id));
  const [shown, setShown] = useState<readonly Platform[]>([]);
  // Checkboxes answer at once; the document catches up with the command (then this clears).
  const [pending, setPending] = useState<{ scopes?: VariableScope[]; hidden?: boolean }>({});
  const real = node?.variable;
  useEffect(() => setPending({}), [real?.scopes, real?.hiddenFromPublishing]);
  if (!node?.variable) return null;
  const v = { ...node.variable, scopes: pending.scopes ?? node.variable.scopes, hiddenFromPublishing: pending.hidden ?? node.variable.hiddenFromPublishing };
  const syntax = v.codeSyntax ?? {};
  const platforms = PLATFORMS.filter((p) => syntax[p.id] !== undefined || shown.includes(p.id));
  const options = SCOPE_OPTIONS[v.resolvedType];
  const all = v.scopes.includes("allScopes");
  const setScopes = (scope: VariableScope, on: boolean) => {
    const next = toggleScope(v.resolvedType, v.scopes, scope, on);
    setPending((p) => ({ ...p, scopes: next }));
    void cmd.setScopes([id], next);
  };

  return (
    <div className="vedit" role="dialog" aria-label="Edit variable" onKeyDown={(e) => e.key === "Escape" && (e.stopPropagation(), onClose())}>
      <div className="vedit__head">
        <span className="vedit__title">Edit variable</span>
        <span className="vedit__type">{TYPE_LABEL[v.resolvedType]}</span>
        <IconButton label="Close" icon={<IconClose />} size="sm" tooltip={false} onClick={onClose} />
      </div>
      <Tabs defaultValue="variable">
        <TabsList aria-label="Edit variable tabs">
          <TabsTrigger value="variable">Variable</TabsTrigger>
          <TabsTrigger value="scope">Scope</TabsTrigger>
        </TabsList>
        <TabsContent value="variable" className="vedit__body">
          <label className="vedit__label">Name</label>
          <CommitText key={`n:${node.name}`} label="Name" value={node.name} onCommit={(name) => name && void cmd.renameVariable(id, name)} />
          <label className="vedit__label">Description</label>
          <CommitText key={`d:${v.description ?? ""}`} label="Description" value={v.description ?? ""} placeholder="What it's for" multiline onCommit={(d) => void cmd.setDescription(id, d)} />
          <div className="vedit__row">
            <span className="vedit__label">Code syntax</span>
            <Menu>
              <MenuTrigger asChild>
                <IconButton label="Add code syntax" icon={<IconPlus />} size="sm" disabled={platforms.length === PLATFORMS.length} />
              </MenuTrigger>
              <MenuContent align="end">
                {PLATFORMS.filter((p) => !platforms.includes(p)).map((p) => (
                  <MenuItem key={p.id} icon={p.id === "web" ? <IconWeb /> : <IconPhone />} onSelect={() => setShown((s) => [...s, p.id])}>
                    {p.label}
                  </MenuItem>
                ))}
              </MenuContent>
            </Menu>
          </div>
          {platforms.map((p) => (
            <div key={p.id} className="vedit__syntax">
              <span className="vedit__platform">{p.label}</span>
              <CommitText
                key={`${p.id}:${syntax[p.id] ?? ""}`}
                label={`${p.label} code syntax`}
                value={syntax[p.id] ?? ""}
                placeholder={p.placeholder}
                autoFocus={syntax[p.id] === undefined}
                onCommit={(s) => {
                  if (s) void cmd.setCodeSyntax(id, p.id, s);
                }}
              />
              <IconButton
                label={`Remove ${p.label} code syntax`}
                icon={<IconMinus />}
                size="sm"
                tooltip={false}
                onClick={() => {
                  setShown((s) => s.filter((x) => x !== p.id));
                  if (syntax[p.id] !== undefined) void cmd.setCodeSyntax(id, p.id, "");
                }}
              />
            </div>
          ))}
          <label className="vedit__check">
            <input type="checkbox" checked={!!v.hiddenFromPublishing} onChange={(e) => {
                const hidden = e.currentTarget.checked;
                setPending((p) => ({ ...p, hidden }));
                void cmd.setHidden([id], hidden);
              }} />
            Hide from publishing
          </label>
        </TabsContent>
        <TabsContent value="scope" className="vedit__body">
          {options.length ? (
            <>
              <label className="vedit__check">
                <input type="checkbox" checked={all} onChange={(e) => setScopes("allScopes", e.currentTarget.checked)} />
                Show in all supported properties
              </label>
              <div className="vedit__scopes" data-all={all || undefined}>
                {options.map((o) => (
                  <label key={o.scope} className="vedit__check" data-sub={o.sub || undefined}>
                    <input type="checkbox" checked={scopeChecked(v.scopes, o.scope)} onChange={(e) => setScopes(o.scope, e.currentTarget.checked)} />
                    {o.label}
                  </label>
                ))}
              </div>
              {v.scopes.length === 0 ? <p className="vedit__note">Offered nowhere: pickers won't list it.</p> : null}
            </>
          ) : (
            <p className="vedit__note">Boolean variables apply to layer visibility and component properties; they have no scopes.</p>
          )}
        </TabsContent>
      </Tabs>
    </div>
  );
}
