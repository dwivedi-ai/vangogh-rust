"""Correlate Claude's stream with actual calls to our private MCP server.

In a native project a model's tool_use is only a proposal. A hook, policy or
user may reject it before the MCP server is ever invoked. Only the socket
request supplies the operation that vanGogh may execute.
"""

import asyncio
import contextlib
import json
from dataclasses import dataclass

from .translate import Plan


@dataclass
class ClientCall:
    block: dict
    reply: asyncio.Future


def _error(message: str) -> dict:
    return {"isError": True, "content": [{"type": "text", "text": message}]}


class ToolChannel:
    def __init__(self, plan: Plan, lines: asyncio.Queue, timeout: float):
        self._plan, self._lines, self._timeout = plan, lines, timeout
        self._announced: dict[str, tuple[str, bool, dict]] = {}
        self._replies: dict[str, asyncio.Future] = {}
        self._changed = asyncio.Event()
        self._streaming = False
        self._server: asyncio.Server | None = None
        self._tasks: set[asyncio.Task] = set()
        self.awaiting: list[dict] = []

    async def start(self, path: str, limit: int) -> None:
        self._server = await asyncio.start_unix_server(self._serve, path=path, limit=limit)

    async def close(self) -> None:
        if self._server:
            self._server.close()
        tasks = list(self._tasks)
        for task in tasks:
            task.cancel()
        await asyncio.gather(*tasks, return_exceptions=True)
        if self._server:
            await self._server.wait_closed()

    def observe(self, line: dict) -> None:
        delegated = bool(line.get("parent_tool_use_id"))
        kind = line.get("type")
        if kind == "stream_event":
            event = line.get("event") or {}
            if not delegated and event.get("type") == "message_start":
                self._streaming = True
            if not delegated and event.get("type") == "message_stop":
                self._streaming = False
                self._changed.set()
            blocks = [event.get("content_block")]
        elif kind in ("assistant", "user"):
            blocks = (line.get("message") or {}).get("content") or []
        else:
            return
        for block in blocks:
            if not isinstance(block, dict):
                continue
            if kind == "user":
                self._announced.pop(block.get("tool_use_id"), None)
                continue
            key, name = block.get("id"), block.get("name")
            prefix = self._plan.client_prefix
            if (block.get("type") == "tool_use" and isinstance(key, str) and key
                    and isinstance(name, str) and name.startswith(prefix)):
                if key not in self._announced and len(self._announced) >= 256:
                    raise ValueError("Too many unresolved design calls")
                self._announced[key] = (name[len(prefix):], delegated, block.get("input") or {})
                self._changed.set()

    def _match(self, name: str, arguments: dict) -> str | None:
        if self._plan.project:
            matches = [key for key, (tool, _, args) in self._announced.items()
                       if tool == name and args == arguments and key not in self._replies]
            return matches[0] if len(matches) == 1 else None
        for block in self.awaiting:
            if block["name"] == name and block.get("input") == arguments and block["id"] not in self._replies:
                return block["id"]
        return None

    def _reply(self, key: str) -> asyncio.Future:
        if key not in self._replies:
            self._replies[key] = asyncio.get_running_loop().create_future()
        return self._replies[key]

    async def _call(self, request: dict) -> dict:
        name, arguments = request.get("name"), request.get("arguments") or {}
        if not isinstance(arguments, dict) or not any(tool["name"] == name for tool in self._plan.client_tools):
            return _error("Unrecognized tool or arguments")
        key = request.get("tool_use_id") or self._match(name, arguments)
        if not isinstance(key, str) or not key:
            return _error("Could not identify this tool call")
        if self._plan.project and key in self._replies:
            return _error("Duplicate tool call")
        future = self._reply(key)
        try:
            if self._plan.project:
                # Socket and stdout are independent. Wait for the matching CLI
                # announcement and a message boundary before emitting the call.
                while self._streaming or key not in self._announced:
                    self._changed.clear()
                    await self._changed.wait()
                expected, delegated, _ = self._announced.pop(key)
                if expected != name or (delegated and name == "finish"):
                    return _error("This tool is unavailable for this call. Return to the parent.")
                block = {"type": "tool_use", "name": name, "id": key, "input": arguments}
                await self._lines.put(ClientCall(block, future))
            return await future
        finally:
            self._replies.pop(key, None)

    async def _serve(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        if len(self._tasks) >= 64:
            writer.close()
            return
        task = asyncio.current_task()
        self._tasks.add(task)
        try:
            try:
                async with asyncio.timeout(self._timeout):
                    request = json.loads(await reader.readline())
                    result = await self._call(request) if isinstance(request, dict) else _error("Malformed tool call")
            except TimeoutError:
                result = _error("No matching tool result in time")
            except ValueError:
                result = _error("Malformed tool call")
            writer.write((json.dumps(result) + "\n").encode())
            await writer.drain()
        except ConnectionError:
            pass  # The CLI went away while its tool was running.
        finally:
            writer.close()
            with contextlib.suppress(ConnectionError, TimeoutError):
                await asyncio.wait_for(writer.wait_closed(), .5)
            self._tasks.discard(task)

    def deliver(self, results: dict[str, dict]) -> None:
        for key, result in results.items():
            future = self._reply(key)
            if not future.done():
                future.set_result(result)
        self.awaiting = []
