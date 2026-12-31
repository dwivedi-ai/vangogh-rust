import { emptyDecisions, record, text, type RequestView } from "./requestTypes";
import { questionRequest } from "./questionRequests";

export function claudeRequest(method: string, params: unknown, agent: string): RequestView | undefined {
  const p = record(params) ? params : {};
  const base = emptyDecisions("permission");
  if (method === "claude/projectTrust") {
    const path = text(p.path);
    return {
      ...base,
      icon: "trust",
      title: "Trust this project?",
      literal: path,
      consequence: `${text(p.message) ? `${p.message}. ` : ""}Claude Code may load project instructions, settings, hooks and integrations for this run. Hooks can execute commands. Only continue if you trust this folder.`,
      warning: path ? undefined : "The project path is missing. Decline this request.",
      lead: [{ label: "Decline", result: { decision: "decline" } }, ...(path ? [{ label: "Trust for this run", result: { decision: "accept" } }] : [])],
    };
  }
  if (method === "claude/canUseTool") {
    const tool = text(p.tool_name);
    const input = record(p.input) ? p.input : null;
    const plan = tool === "ExitPlanMode";
    const target = input && (text(input.file_path) ?? text(input.path) ?? text(input.command) ?? text(input.url));
    const valid = !!tool && !!input;
    const blocked = text(p.blocked_path);
    return {
      ...base,
      icon: plan ? "plan" : "tool",
      title: plan ? "Leave plan mode?" : tool ? `Allow ${tool} once?` : "Allow Claude Code to use this tool once?",
      literal: plan ? (input && text(input.plan)) : [tool, target].filter(Boolean).join(" · ") || null,
      consequence: plan ? "Claude Code may start implementing the plan. This only approves leaving plan mode."
        : [text(p.decision_reason), blocked && `Blocked path: ${blocked}.`, "Claude Code can use this tool once."].filter(Boolean).join(" "),
      warning: valid ? undefined : "Missing the tool name or its input. Decline this request.",
      lead: [{ label: "Decline", result: { decision: "decline" } }, ...(valid ? [{ label: plan ? "Approve plan" : "Allow once", result: { decision: "accept" } }] : [])],
    };
  }
  return questionRequest(method, p, agent);
}
