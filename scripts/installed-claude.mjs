// Script the model endpoint only. Claude Code must discover its own tools,
// obtain the user's decisions, call vanGogh over MCP and resume its session.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";

function stream(message, action, text) {
  const events = [];
  function send(type, data = {}) {
    events.push(`event: ${type}\ndata: ${JSON.stringify({ type, ...data })}\n\n`);
  }
  send("message_start", { message });
  send("content_block_start", { index: 0, content_block: action
    ? { type: "tool_use", name: action[0], id: `toolu_vg_${message.id}`, input: {} }
    : { type: "text", text: "" } });
  send("content_block_delta", { index: 0, delta: action
    ? { type: "input_json_delta", partial_json: JSON.stringify(action[1]) }
    : { type: "text_delta", text } });
  send("content_block_stop", { index: 0 });
  send("message_delta", { delta: { stop_reason: action ? "tool_use" : "end_turn", stop_sequence: null },
    usage: message.usage });
  send("message_stop");
  return events.join("");
}

// Native reminders and other content can follow the tool result.
function result(input, turn) {
  return input.messages.flatMap(message => message.content).find(
    block => block.type === "tool_result" && block.tool_use_id === `toolu_vg_msg_${turn}`);
}

export function createClaudeFixture(root, portable) {
  const cwd = join(root, "workspace", "Checkout");
  const checks = new Map();
  let turn = 0;
  let screen;

  function reply(input) {
    const message = { id: `msg_${turn}`, type: "message", role: "assistant", content: [],
      model: input.model, stop_reason: null, stop_sequence: null, usage: { input_tokens: 50, output_tokens: 10 } };
    if (!input.stream) {
      return JSON.stringify({ ...message, content: [{ type: "text", text: "Auxiliary reply" }], stop_reason: "end_turn" });
    }
    if (portable) {
      portable.push({ model: input.model, payload: JSON.stringify(input.messages) });
      return stream(message, null, `Private simulated reply ${++turn}`);
    }
    const prefix = JSON.stringify(input.system)?.match(/mcp__vg_[a-f0-9]{10}__/)?.[0];
    const tools = ["run_command", "markup_apply", "get_snapshot", "finish"].map(name => prefix + name);
    const prior = result(input, turn - 1);
    const payload = JSON.stringify(input.messages);
    checks.set("no implicit file reads " + turn, !payload.includes("VANGOGH-UNREQUESTED-FILE"));
    if (turn === 0 || turn === 8) {
      checks.set("quoted context " + turn, input.messages.flatMap(m => m.content).some(block =>
        block.type === "document" && block.source.media_type === "text/plain"
        && block.source.data.includes("@private.txt")));
      checks.set("native file mention " + turn, payload.includes(turn === 0 ? "VANGOGH-AUTHORED-BRIEF" : "VANGOGH-AUTHORED-REVIEW"));
    }
    switch (turn) {
      case 0:
        checks.set("project instructions", JSON.stringify(input).includes("VANGOGH-CLAUDE-PROJECT"));
        checks.set("model and effort", input.model.includes("sonnet") && input.output_config?.effort === "low");
        checks.set("private MCP namespace", !!prefix);
        break;
      case 1:
        checks.set("native read", JSON.stringify(prior?.content)?.includes("VANGOGH-CLAUDE-PROJECT"));
        break;
      case 2:
        checks.set("approved command", !!prior && !prior.is_error);
        break;
      case 3:
        checks.set("denied command", prior?.is_error === true);
        break;
      case 4:
        checks.set("MCP tool discovery", tools.every(name => input.tools.some(tool => tool.name === name)));
        break;
      case 5:
        screen = JSON.stringify(prior?.content)?.match(/created (\d+:\d+)/)?.[1];
        checks.set("editable screen creation", !!screen && !prior.is_error);
        break;
      case 6:
        checks.set("editable child creation", !prior?.is_error && /created \d+:\d+/.test(JSON.stringify(prior?.content)));
        break;
      case 7:
        checks.set("PNG feedback", Array.isArray(prior?.content) && prior.content.some(block =>
          block.type === "image" && block.source?.media_type === "image/png" && block.source.data?.startsWith("iVBOR")));
        break;
      case 8:
        checks.set("accepted finish", !!prior && !prior.is_error);
        checks.set("finish stopped generation", JSON.stringify(input.messages).includes("vanGogh design completed."));
        // The app never stores native tool output in the portable conversation.
        // Only a CLI resume can supply the earlier Read and Bash results here.
        checks.set("native session continuation", JSON.stringify(result(input, 0)?.content)?.includes("VANGOGH-CLAUDE-PROJECT")
          && result(input, 2)?.is_error === true && !!result(input, 7));
        break;
    }
    const actions = [
      ["Read", { file_path: join(cwd, "CLAUDE.md") }],
      ["Bash", { command: "printf 'approved' > granted.txt" }],
      ["Bash", { command: "printf 'denied' > denied.txt" }],
      ["ToolSearch", { query: "select:" + tools.join(",") }],
      [tools[0], { command: "frame_create", args: { device: "phone", name: "Payment" } }],
      [tools[1], { parent: screen, markup: '<Rect name="Receipt badge" x=24 y=64 w=120 h=40 fill="#177544" radius=8/>' }],
      [tools[2], { node: screen, marks: true }],
      [tools[3], { summary: "Added a receipt badge to the payment screen." }],
    ];
    const text = turn === 8 ? "Claude resumed the payment review." : "Unexpected additional turn.";
    return stream(message, actions[turn++], text);
  }

  function verify() {
    assert.equal(turn, 9, "expected eight tools and a resumed turn without another generation on finish");
    for (const [name, passed] of checks) assert(passed, "Claude fixture failed " + name);
    assert.equal(readFileSync(join(cwd, "granted.txt"), "utf8"), "approved");
    assert(!existsSync(join(cwd, "denied.txt")), "declined command ran");
  }
  return { reply, verify };
}
