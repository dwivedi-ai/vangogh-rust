"""MCP server that exposes an API request's client tools to the Claude Code CLI.

The CLI launches this over stdio (MCP's standard transport) via ``--mcp-config``.
It advertises the request's tool definitions, so the model emits real
``tool_use`` blocks. When the CLI calls a tool, this server does not run
anything: it forwards the call to the adapter over a private Unix socket and
waits. The adapter returns ``stop_reason: "tool_use"`` to the API client, and
when the client's next request carries the ``tool_result``, the adapter
answers the socket. This server hands the result back to the CLI, which then
continues the turn by itself.

No dependencies, so it starts fast.
Usage: ``python mcp_stub.py <tools.json> <socket path>``
"""

import json
import socket
import sys
import threading

_write_lock = threading.Lock()
_slots = threading.BoundedSemaphore(64)


def _reply(msg_id, result=None, error=None) -> None:
    msg = {"jsonrpc": "2.0", "id": msg_id}
    if error is not None:
        msg["error"] = error
    else:
        msg["result"] = result
    with _write_lock:
        sys.stdout.write(json.dumps(msg) + "\n")
        sys.stdout.flush()


def _call(sock_path: str, msg_id, params: dict) -> None:
    try:
        try:
            answer = _ask_adapter(sock_path, params)
        except (OSError, ValueError):
            answer = {"content": [{"type": "text", "text": "claude-adapter unavailable"}], "isError": True}
        _reply(msg_id, answer)
    finally:
        _slots.release()


def _ask_adapter(sock_path: str, params: dict) -> dict:
    meta = params.get("_meta") or {}
    request = {
        # Claude Code passes the tool_use id here (not documented; the adapter
        # falls back to matching on name + arguments when it is missing).
        "tool_use_id": meta.get("claudecode/toolUseId"),
        "name": params.get("name"),
        "arguments": params.get("arguments") or {},
    }
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as conn:
        conn.connect(sock_path)
        conn.sendall((json.dumps(request) + "\n").encode())
        buf = bytearray()
        while not buf.endswith(b"\n"):
            chunk = conn.recv(65536)
            if not chunk:
                break
            buf.extend(chunk)
            if len(buf) > 96 * 1024 * 1024:
                raise ValueError("Oversized tool result")
    if not buf.strip():
        return {"content": [{"type": "text", "text": "claude-adapter: no tool result was provided"}], "isError": True}
    return json.loads(buf)


def main() -> None:
    with open(sys.argv[1], encoding="utf-8") as f:
        tools = json.load(f)
    sock_path = sys.argv[2]
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            req = json.loads(line)
        except json.JSONDecodeError:
            continue
        method, msg_id = req.get("method"), req.get("id")
        if msg_id is None:
            continue  # notification
        if method == "initialize":
            params = req.get("params") or {}
            _reply(msg_id, {
                "protocolVersion": params.get("protocolVersion", "2025-06-18"),
                "capabilities": {"tools": {"listChanged": False}},
                "serverInfo": {"name": "claude-adapter-client-tools", "version": "2"},
            })
        elif method == "tools/list":
            _reply(msg_id, {"tools": [
                {"name": t["name"], "description": t.get("description", ""), "inputSchema": t["input_schema"]}
                for t in tools
            ]})
        elif method == "tools/call":
            # Parallel tool calls wait independently; keep answering pings meanwhile.
            if _slots.acquire(blocking=False):
                threading.Thread(target=_call, args=(sock_path, msg_id, req.get("params") or {}), daemon=True).start()
            else:
                _reply(msg_id, error={"code": -32000, "message": "Too many simultaneous design tools"})
        elif method == "ping":
            _reply(msg_id, {})
        else:
            _reply(msg_id, error={"code": -32601, "message": f"Method not found: {method}"})


if __name__ == "__main__":
    main()
