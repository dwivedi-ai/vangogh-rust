import { emptyDecisions, record, text, type RequestView } from "./requestTypes";

// The Claude bridge normalizes AskUserQuestion and MCP elicitation to these
// same wire formats. Each adapter opts in through its own presenter.
export const elicitation = "mcpServer/elicitation/request";
export const decline = { label: "Decline", result: { action: "decline", content: null, _meta: null } };

export function questionRequest(method: string, p: Record<string, unknown>, agent: string): RequestView | undefined {
  const base = emptyDecisions("question");
  if (method === elicitation) {
    const server = text(p.serverName) ?? "the MCP server";
    if (p.mode === "url") {
      return {
        ...base, icon: "question", title: `Respond to ${server}?`, literal: text(p.url),
        consequence: `${text(p.message) ? `${p.message} ` : ""}Open the address yourself if you trust it, then confirm. vanGogh never opens it.`,
        lead: [decline, { label: "I opened the URL", result: { action: "accept", content: null, _meta: null } }],
      };
    }
    if (p.mode === "form") {
      return {
        ...base, icon: "question", title: `Respond to ${server}?`, literal: `MCP · ${server}`,
        consequence: `${text(p.message) ? `${p.message} ` : ""}Sends these form values to ${server} once.`,
        lead: [decline], form: "mcp-form",
      };
    }
  }
  if (method === "item/tool/requestUserInput") {
    const questions = Array.isArray(p.questions) ? p.questions : [];
    const only = questions.length === 1 && record(questions[0]) ? questions[0] : null;
    return {
      ...base,
      icon: only?.isSecret ? "secret" : "question",
      title: only && text(only.question) ? String(only.question) : `${agent} has ${questions.length || "some"} questions`,
      literal: null,
      consequence: only?.isSecret ? `The answer is masked here and sent to ${agent} once.` : `Send these answers to ${agent} for this request.`,
      form: "questions",
    };
  }
}

export type Question = { id: string; question: string; isSecret?: boolean; multiSelect?: boolean; options?: { label: string; description?: string }[] | null };
function isQuestion(q: unknown): q is Question {
  return record(q) && typeof q.id === "string" && typeof q.question === "string" &&
    (q.options == null || (Array.isArray(q.options) && q.options.every((o) => record(o) && typeof o.label === "string" && (o.description == null || typeof o.description === "string"))));
}

export function questionsFor(params: unknown) {
  const questions = record(params) ? params.questions : null;
  return Array.isArray(questions) && questions.length && questions.every(isQuestion) ? questions : null;
}

export const formReply = (content: unknown) => ({ action: "accept", content, _meta: null });
export const answersFor = (questions: readonly Question[], values: (q: Question) => string[]) => ({
  answers: Object.fromEntries(questions.map((q) => [q.id, { answers: values(q) }])),
});
