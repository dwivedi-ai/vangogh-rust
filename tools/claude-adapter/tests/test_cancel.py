"""Stopping requests: POST /v1/adapter/cancel and client disconnects.

Cancelling needs real concurrency and real connections (TestClient buffers whole
responses), so most of these tests run the app on a real uvicorn server in a thread.
The fake ``claude``'s "slow" scenario streams one chunk and then keeps generating
for two minutes, recording its pid, so a test can tell whether the process was stopped.
"""

import asyncio
import concurrent.futures
import base64
import contextlib
import http.client
import json
import os
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

import httpx
import pytest
import uvicorn
from fastapi.testclient import TestClient

from claude_adapter.discovery import _capture
from claude_adapter.server import create_app
from test_server import BODY, WEATHER, make_env

TAG = "x-claude-adapter-tag"
HANG = 60  # seconds: only ends a hang, so a busy machine doesn't fail a test


def begin(url: str, body: dict, headers: dict | None = None, path="/v1/messages") -> http.client.HTTPConnection:
    """Send a request without waiting for its answer; ``.close()`` hangs up, as a client that goes away does."""
    connection = http.client.HTTPConnection(url.removeprefix("http://"), timeout=HANG)
    connection.request("POST", path, json.dumps(body), {"content-type": "application/json", **(headers or {})})
    return connection


@contextlib.contextmanager
def serve(app):
    """Run the app on a real loopback server; yields its base URL."""
    sock = socket.socket()
    sock.bind(("127.0.0.1", 0))
    server = uvicorn.Server(uvicorn.Config(app, log_level="warning"))
    thread = threading.Thread(target=server.run, kwargs={"sockets": [sock]}, daemon=True)
    thread.start()
    deadline = time.time() + HANG
    while not server.started:
        assert time.time() < deadline, "server did not start"
        time.sleep(0.02)
    try:
        yield f"http://127.0.0.1:{sock.getsockname()[1]}"
    finally:
        server.should_exit = True
        thread.join(10)
        sock.close()


@pytest.fixture
def scratch(monkeypatch):
    """A short private temp dir for the adapter's per-process dirs, so tests can see leftovers."""
    path = tempfile.mkdtemp(prefix="cat-", dir="/tmp")
    monkeypatch.setattr(tempfile, "tempdir", path)
    yield Path(path)
    shutil.rmtree(path, ignore_errors=True)


@pytest.fixture
def live(tmp_path, monkeypatch, scratch):
    e = make_env(tmp_path, monkeypatch, max_concurrency=1)
    e.home = tmp_path / "home"
    e.scratch = scratch
    e.app = create_app(e.settings)
    with serve(e.app) as url:
        e.url = url
        yield e


def pids(e) -> list[int]:
    path = e.home / "pids.jsonl"
    return [json.loads(line)["pid"] for line in path.read_text().splitlines()] if path.exists() else []


def gone(pid: int) -> bool:
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return True
    return False


def wait_until(check, timeout=HANG, what="condition"):
    deadline = time.time() + timeout
    while not check():
        assert time.time() < deadline, f"timed out waiting for {what}"
        time.sleep(0.05)


@pytest.mark.parametrize("outcome", ["success", "error", "cancel"])
def test_discovery_stops_private_helpers_on_every_exit(tmp_path, outcome):
    # A helper that closes the captured descriptors is invisible to a probe
    # waiting for EOF. Keep it in the CLI's group as a real regression case.
    child = tmp_path / "child"
    script = "sleep 300 >/dev/null 2>&1 & echo $! > child; "
    script += {"success": "printf done", "error": "exit 9", "cancel": "wait"}[outcome]

    async def exercise():
        probe = asyncio.create_task(_capture("/bin/sh", "-c", script, cwd=tmp_path, env={"PATH": os.defpath}))
        if outcome == "cancel":
            async with asyncio.timeout(HANG):
                while not child.exists() or not child.read_text().strip():
                    await asyncio.sleep(0.01)
            probe.cancel()
            with pytest.raises(asyncio.CancelledError):
                await probe
        else:
            assert await probe == ((0, b"done") if outcome == "success" else (9, b""))

    asyncio.run(exercise())
    pid = int(child.read_text())
    wait_until(lambda: gone(pid), what="discovery helper cleanup")


def status(e) -> dict:
    return httpx.get(f"{e.url}/v1/adapter/status").json()


def stopped_cleanly(e, pid: int) -> None:
    wait_until(lambda: gone(pid), what=f"CLI process {pid} to exit")
    wait_until(lambda: not any(e.scratch.iterdir()), what="the process's temp dir to be removed")
    wait_until(lambda: status(e)["requests_in_flight"] == 0, what="the request to end")
    assert not (e.home / "slow_finished").exists()  # it never got to finish generating


def sse_events(lines) -> list[dict]:
    return [json.loads(line[6:]) for line in lines if line.startswith("data: ")]


# -- POST /v1/adapter/cancel ---------------------------------------------------------------------

def test_cancel_stops_a_generating_stream(live):
    live.scenario("slow")
    body = {**BODY, "stream": True}
    with httpx.stream("POST", f"{live.url}/v1/messages", json=body, headers={TAG: "run-1"}, timeout=HANG) as r:
        assert r.status_code == 200 and r.headers[TAG] == "run-1"
        lines = r.iter_lines()
        seen = [next(lines)]
        while not any('"content_block_delta"' in line for line in seen):
            seen.append(next(lines))
        assert httpx.post(f"{live.url}/v1/adapter/cancel", json={"tag": "other"}).json() == {"cancelled": 0}
        assert httpx.post(f"{live.url}/v1/adapter/cancel", json={"tag": "run-1"}).json() == {"cancelled": 1}
        seen.extend(lines)  # the stream ends promptly
    error = sse_events(seen)[-1]
    assert error["type"] == "error" and error["error"]["type"] == "cancelled_error"
    stopped_cleanly(live, pids(live)[0])
    # The slot was released: the next request runs normally.
    live.scenario("text")
    assert httpx.post(f"{live.url}/v1/messages", json=BODY, timeout=HANG).status_code == 200


def announced_session(e) -> str:
    """The session id the CLI of the (only) request in flight announced."""
    runner = e.app.state.runner

    def session():
        turns = list(runner.turns)
        return turns and turns[0].proc and turns[0].proc.session_id

    wait_until(session, what="the CLI to announce its session")
    return session()


def test_cancel_by_session_id_stops_a_non_streaming_request(live):
    live.scenario("slow")
    with concurrent.futures.ThreadPoolExecutor() as pool:
        pending = pool.submit(httpx.post, f"{live.url}/v1/messages", json=BODY, timeout=HANG)
        session = announced_session(live)
        assert httpx.post(f"{live.url}/v1/adapter/cancel", json={"session_id": "not-this-one"}).json() == {"cancelled": 0}
        assert httpx.post(f"{live.url}/v1/adapter/cancel", json={"session_id": session}).json() == {"cancelled": 1}
        r = pending.result(timeout=HANG)
    assert r.status_code == 499 and r.json()["error"]["type"] == "cancelled_error"
    stopped_cleanly(live, pids(live)[0])


def test_cancel_drops_a_queued_request_and_matches_all_filters(live):
    live.scenario("slow")
    with concurrent.futures.ThreadPoolExecutor() as pool:
        first = pool.submit(httpx.post, f"{live.url}/v1/messages", json=BODY, headers={TAG: "a"}, timeout=HANG)
        wait_until(lambda: pids(live), what="the first CLI to start")
        queued = pool.submit(httpx.post, f"{live.url}/v1/messages", json={**BODY, "messages": [{"role": "user", "content": "2"}]},
                             headers={TAG: "b"}, timeout=HANG)
        wait_until(lambda: status(live)["requests_in_flight"] == 2, what="the second request to queue")
        # Both filters must match.
        assert httpx.post(f"{live.url}/v1/adapter/cancel", json={"tag": "b", "session_id": "nope"}).json() == {"cancelled": 0}
        assert httpx.post(f"{live.url}/v1/adapter/cancel", json={"tag": "b"}).json() == {"cancelled": 1}
        r = queued.result(timeout=HANG)  # answered at once, without waiting for a slot
        assert r.status_code == 499 and r.headers[TAG] == "b"
        assert len(pids(live)) == 1  # the queued request never started a CLI process
        assert not first.done()
        assert httpx.post(f"{live.url}/v1/adapter/cancel", json={"tag": "a"}).json() == {"cancelled": 1}
        assert first.result(timeout=HANG).status_code == 499
    stopped_cleanly(live, pids(live)[0])


def test_cancel_stops_a_process_waiting_in_a_tool_call(tmp_path, monkeypatch, scratch):
    e = make_env(tmp_path, monkeypatch)
    with TestClient(create_app(e.settings)) as client:
        e.scenario("tool_round_trip")
        body = {**BODY, "tools": [WEATHER]}
        first = client.post("/v1/messages", json=body, headers={TAG: "run-9"})
        assert first.json()["stop_reason"] == "tool_use"
        runner = client.app.state.runner
        proc = next(iter(set(runner._live.values())))
        pid = proc.proc.pid
        assert client.get("/v1/adapter/status").json()["waiting_tool_calls"] == 1

        assert client.post("/v1/adapter/cancel", json={"tag": "run-9"}).json() == {"cancelled": 1}
        assert client.get("/v1/adapter/status").json()["waiting_tool_calls"] == 0
        wait_until(lambda: gone(pid), what="the waiting CLI process to exit")
        assert not any(scratch.iterdir())  # its MCP socket dir is gone too
        messages = BODY["messages"] + [
            {"role": "assistant", "content": first.json()["content"]},
            {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": "late"}]},
        ]
        assert client.post("/v1/messages", json={**body, "messages": messages}).status_code == 409
        assert client.post("/v1/adapter/cancel", json={"tag": "run-9"}).json() == {"cancelled": 0}


def test_cancel_a_waiting_tool_call_by_session_id(env_client):
    e, client = env_client
    e.scenario("tool_round_trip")
    first = client.post("/v1/messages", json={**BODY, "tools": [WEATHER]})
    session = first.headers["x-claude-adapter-session-id"]
    assert client.post("/v1/adapter/cancel", json={"session_id": session}).json() == {"cancelled": 1}
    assert client.get("/v1/adapter/status").json()["waiting_tool_calls"] == 0


@pytest.fixture
def env_client(tmp_path, monkeypatch):
    e = make_env(tmp_path, monkeypatch)
    with TestClient(create_app(e.settings)) as client:
        yield e, client


@pytest.mark.parametrize("body, message", [
    ({}, "tag and/or a session_id"),
    ({"tag": None, "session_id": None}, "tag and/or a session_id"),
    ({"sessionId": "x"}, "unknown field(s): sessionId"),
    ({"tag": 5}, "tag: must be"),
    ({"tag": "x" * 201}, "tag: must be"),
    ({"session_id": ""}, "session_id: must be"),
    ([], "JSON object"),
])
def test_cancel_validation(env_client, body, message):
    _, client = env_client
    r = client.post("/v1/adapter/cancel", json=body)
    assert r.status_code == 400 and message in r.json()["error"]["message"]


# -- client disconnects ----------------------------------------------------------------------------

def test_disconnecting_mid_stream_stops_the_process(live):
    live.scenario("slow")
    with httpx.stream("POST", f"{live.url}/v1/messages", json={**BODY, "stream": True}, timeout=HANG) as r:
        lines = r.iter_lines()
        while '"content_block_delta"' not in next(lines):
            pass
    # Leaving the block closes the connection with the response half read.
    stopped_cleanly(live, pids(live)[0])


def test_disconnecting_from_a_non_streaming_request_stops_the_process(live):
    live.scenario("slow")
    request = begin(live.url, BODY)
    wait_until(lambda: pids(live), what="the CLI to start")
    request.close()
    stopped_cleanly(live, pids(live)[0])


def test_disconnecting_while_queued_never_starts_a_process(live):
    live.scenario("slow")
    with concurrent.futures.ThreadPoolExecutor() as pool:
        first = pool.submit(httpx.post, f"{live.url}/v1/messages", json=BODY, headers={TAG: "a"}, timeout=HANG)
        wait_until(lambda: pids(live), what="the first CLI to start")
        queued = begin(live.url, {**BODY, "stream": True, "messages": [{"role": "user", "content": "2"}]})
        wait_until(lambda: status(live)["requests_in_flight"] == 2, what="the second request to queue")
        queued.close()
        wait_until(lambda: status(live)["requests_in_flight"] == 1, what="the queued request to be dropped")
        assert httpx.post(f"{live.url}/v1/adapter/cancel", json={"tag": "a"}).json() == {"cancelled": 1}
        first.result(timeout=HANG)
    assert len(pids(live)) == 1
    stopped_cleanly(live, pids(live)[0])


@pytest.mark.parametrize("waiting", ["trust", "permission", "tool", "disconnected", "sigterm"])
def test_managed_adapter_stops_process_tree_and_discards_prompts(tmp_path, monkeypatch, scratch, waiting):
    """Real adapter and TCP requests with a simulated CLI, including a descendant that ignores TERM."""
    env = make_env(tmp_path, monkeypatch)
    env.scenario("tool_round_trip" if waiting == "tool" else "stubborn")
    project = tmp_path / "checkout"
    project.mkdir()
    home = tmp_path / "home"
    if waiting != "trust":
        (home / ".claude.json").write_text(json.dumps({"projects": {str(project): {"hasTrustDialogAccepted": True}}}))
    headers = {"x-api-key": "secret", "x-claude-adapter-project": base64.b64encode(bytes(project)).decode(),
               TAG: "managed", "x-claude-adapter-interactive": "1"}
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    base = f"http://127.0.0.1:{port}"
    child_env = dict(HOME=str(home), PATH=os.environ["PATH"], TMPDIR=str(scratch), PYTHONDONTWRITEBYTECODE="1",
                     PYTHONPATH=str(Path(__file__).resolve().parents[1] / "src"),
                     CLAUDE_ADAPTER_PROVIDER="anthropic", ANTHROPIC_API_KEY="fake-test-key",
                     CLAUDE_ADAPTER_CLAUDE_BIN=str(env.settings.claude_bin), CLAUDE_ADAPTER_API_KEY="secret",
                     CLAUDE_ADAPTER_WATCH_STDIN="1", CLAUDE_ADAPTER_DATA_DIR=str(env.settings.data_dir))
    adapter = subprocess.Popen([sys.executable, "-m", "claude_adapter.cli", "serve", "--port", str(port),
                                "--log-level", "warning"], stdin=subprocess.PIPE, env=child_env)
    try:
        with httpx.Client(base_url=base, headers=headers) as client, concurrent.futures.ThreadPoolExecutor() as pool:
            def healthy():
                assert adapter.poll() is None
                try:
                    return client.get("/health").is_success
                except httpx.ConnectError:
                    return False

            wait_until(healthy, what="adapter startup")
            body = {**BODY, "tools": [WEATHER], "stream": True}
            if waiting == "disconnected":
                request = begin(base, body, headers)
            else:
                post = pool.submit(client.post, "/v1/messages", json=body, timeout=HANG)
            if waiting == "tool":
                assert "tool_use" in post.result(timeout=HANG).text
                assert client.get("/v1/adapter/status").json()["waiting_tool_calls"] == 1
            else:
                wait_until(lambda: client.get("/v1/adapter/requests").json(), what="approval callback")
            if waiting == "sigterm":
                adapter.terminate()
            elif waiting == "disconnected":
                request.close()
                wait_until(lambda: not client.get("/v1/adapter/requests").json(), what="discarded callback")
                wait_until(lambda: not any(scratch.iterdir()), what="cleanup on disconnect")
            adapter.stdin.close()
            adapter.wait(timeout=HANG)
        if waiting == "trust":
            assert not (home / "leader").exists()
        elif waiting != "tool":
            for name in ("leader", "child-ready"):
                pid = int((home / name).read_text())
                wait_until(lambda: gone(pid), what=f"exit of {name}")
        assert not any(scratch.iterdir())
    finally:
        if adapter.poll() is None:
            adapter.terminate()
            adapter.wait(timeout=HANG)
