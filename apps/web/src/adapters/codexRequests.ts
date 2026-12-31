import { emptyDecisions, record, text, type Decision, type RequestView } from "./requestTypes";
import { decline, elicitation, questionRequest } from "./questionRequests";

const LABELS: Record<string, string> = { decline: "Decline", cancel: "Cancel turn", accept: "Allow once", acceptForSession: "Allow for this session" };
const UNDO = "Canvas Undo won’t reverse its effects.";

function changePaths(changes: unknown): string | null {
  if (!Array.isArray(changes)) return record(changes) ? Object.keys(changes).join(", ") || null : null;
  const paths = changes.map((c) => (record(c) ? text(c.path) : null)).filter(Boolean);
  return paths.length ? paths.join(", ") : null;
}

function offeredDecisions(p: Record<string, unknown>, agent: string) {
  const offered: unknown[] = Array.isArray(p.availableDecisions) ? p.availableDecisions : ["decline", "accept", "acceptForSession", "cancel"];
  const decision = (d: string): Decision => ({ label: LABELS[d]!, result: { decision: d } });
  return {
    attention: "permission" as const,
    lead: ["decline", "accept"].filter((d) => offered.includes(d)).map(decision),
    more: ["acceptForSession", "cancel"].filter((d) => offered.includes(d)).map(decision),
    unusual: offered.filter((d) => typeof d !== "string" || !Object.hasOwn(LABELS, d)).map((details) => ({
      details, result: { decision: details },
      consequence: `This can change how ${agent} handles future commands or network access. Check the requested rule before applying it.`,
    })),
  };
}

export function codexRequest(method: string, params: unknown, agent: string): RequestView | undefined {
  const p = record(params) ? params : {};
  const base = emptyDecisions("permission");
  const { threadId: _t, turnId: _u, itemId: _i, startedAtMs: _s, ...operation } = p;
  const hasDetails = Object.values(operation).some((v) => v != null);

  if (method === "item/commandExecution/requestApproval") {
    const stdin = p.kind === "writeStdin";
    const where = text(p.cwd);
    return {
      ...offeredDecisions(p, agent),
      icon: "command",
      title: stdin ? "Send input to the running command?" : "Run this command?",
      literal: text(p.command),
      consequence: stdin ? "Sends this input to a running process. Canvas Undo can’t take it back."
        : `${text(p.reason) ? `${p.reason} ` : ""}${where ? `Runs in ${where}. ` : ""}${UNDO}`,
      warning: hasDetails ? undefined : `${agent} supplied no operation details. Decline if you cannot verify this request.`,
    };
  }
  if (method === "item/fileChange/requestApproval") {
    const offered = offeredDecisions(p, agent);
    const paths = changePaths(p.changes);
    const missing = !p.changes && hasDetails;
    return {
      ...offered,
      icon: "file",
      title: missing ? "File changes missing" : "Allow these file changes?",
      literal: paths ?? text(p.grantRoot),
      consequence: missing ? `${agent} didn’t include the patch. Decline if you can’t verify what will change.`
        : `${text(p.reason) ? `${p.reason} ` : ""}Changes files on disk. Canvas Undo won’t restore them.`,
      warning: missing ? `${agent} did not include the file changes. Decline if you cannot verify this request.`
        : hasDetails ? undefined : `${agent} supplied no operation details. Decline if you cannot verify this request.`,
      // Lead with the refusal; keep the offered grants under a disclosure.
      ...(missing ? { lead: offered.lead.filter((d) => d.label === "Decline"), more: [...offered.lead.filter((d) => d.label !== "Decline"), ...offered.more], hideMore: true } : {}),
    };
  }
  if (method === "item/permissions/requestApproval" && record(p.permissions)) {
    const permissions = Object.fromEntries(Object.entries(p.permissions).filter(([, v]) => v != null));
    const names = Object.entries(permissions).map(([k, v]) => record(v) && v.enabled === true ? `${k} · enabled` : k);
    return {
      ...base,
      icon: "permission",
      title: "Grant these permissions?",
      literal: names.join(", ") || null,
      consequence: text(p.reason) ?? `${agent} gets these permissions for the grant you choose.`,
      lead: [
        { label: "Decline", result: { permissions: {}, scope: "turn" } },
        { label: "Allow for this turn", result: { permissions, scope: "turn" } },
      ],
      more: [{ label: "Allow for this session", result: { permissions, scope: "session" } }],
      custom: true,
    };
  }
  if (method === "applyPatchApproval" || method === "execCommandApproval") {
    return {
      ...base,
      icon: method === "applyPatchApproval" ? "file" : "command",
      title: method === "applyPatchApproval" ? "Allow these file changes?" : "Run this command?",
      literal: Array.isArray(p.command) ? p.command.join(" ") : changePaths(p.changes) ?? text(p.command),
      consequence: UNDO,
      lead: [
        { label: "Decline", result: { decision: { denied: { rejection: "Declined by user" } } } },
        { label: "Allow once", result: { decision: "approved" } },
      ],
      custom: true,
    };
  }
  if (method === elicitation && p.mode === "openai/userVerification") {
    return {
      ...emptyDecisions("question"), icon: "secret", title: "Verify your identity?", literal: text(p.title),
      consequence: "Identity verification requires a supported Codex client.", lead: [decline],
    };
  }
  if (method === "account/chatgptAuthTokens/refresh" || method === "attestation/generate") {
    return {
      ...base, icon: "secret", title: `${agent} needs verification`, literal: null,
      consequence: "Codex requires verification in a supported client. Stop the run and sign in through Codex. Never paste credentials here.",
      form: "none",
    };
  }
  return questionRequest(method, p, agent);
}
