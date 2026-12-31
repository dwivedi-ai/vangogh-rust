"""Delayed storage must not prevent the supervised editor from responding."""

import os
import subprocess
import sys
import threading
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import pytest

from claude_adapter import managed_index
from claude_adapter.errors import AdapterError
from claude_adapter.managed_index import ManagedIndex
from claude_adapter.session_index import SessionIndex
from test_cancel import wait_until
from test_local import BODY, SESSION, TURN, personal


@pytest.mark.parametrize("operation", ["check", "record", "binding", "forget_session"])
def test_blocked_managed_storage_leaves_the_event_loop_responsive(personal, monkeypatch, operation):
    client, index = personal.client, personal.client.app.state.runner.index
    headers = dict(personal.headers)
    if operation in ("binding", "forget_session"):
        index.record([], "missing-session", "test", project=personal.project)
        headers["x-claude-adapter-session"] = "missing-session"
    blocked, release = threading.Event(), threading.Event()
    original = getattr(index, operation)

    def delayed(*args, **kwargs):
        blocked.set()
        assert release.wait(120)
        return original(*args, **kwargs)

    monkeypatch.setattr(index, operation, delayed)
    with ThreadPoolExecutor(max_workers=2) as pool:
        task = (pool.submit(client.get, SESSION, headers=headers) if operation == "binding"
                else pool.submit(client.post, TURN, headers=headers, json=BODY))
        try:
            assert blocked.wait(60)
            assert pool.submit(client.get, "/health").result(timeout=60).json() == {"ok": True}
            assert not task.done()
        finally:
            release.set()
        response = task.result(timeout=60)
    if operation == "forget_session":
        assert response.status_code == 404 and index.count() == 0
    else:
        assert response.is_success


def test_cancel_and_shutdown_retire_pending_lookups_before_trust_or_launch(personal, monkeypatch):
    client = personal.client
    runner = client.app.state.runner
    blocked, release, done = threading.Event(), threading.Event(), threading.Event()
    checks = []

    def paused():
        checks.append(1)
        blocked.set()
        try:
            assert release.wait(120)
        finally:
            done.set()

    monkeypatch.setattr(runner.index, "check", paused)
    tag = "vangogh-run:queued"
    headers = {**personal.headers, "x-claude-adapter-tag": tag}
    with ThreadPoolExecutor(max_workers=2) as pool:
        try:
            first = pool.submit(client.post, TURN, headers=personal.headers, json=BODY)
            assert blocked.wait(60)
            second = pool.submit(client.post, TURN, headers=headers, json=BODY)
            wait_until(lambda: len(runner.turns) == 2)
            cancelled = client.post("/v1/adapter/cancel", headers=headers, json={"tag": tag})
            assert cancelled.json() == {"cancelled": 1}
            assert second.result(timeout=60).status_code == 499
            client.portal.call(runner.shutdown)
            assert first.result(timeout=60).status_code == 499
            assert not runner.turns
        finally:
            release.set()
            assert done.wait(60)
    assert checks == [1] and not personal.calls()


def test_new_file_during_import_is_not_overwritten(tmp_path, monkeypatch):
    index = ManagedIndex(tmp_path / "sessions.sqlite3", "local")
    create = managed_index._create

    def collision(staged, legacy):
        create(staged, legacy)
        index.path.write_bytes(b"unrelated")

    monkeypatch.setattr(managed_index, "_create", collision)
    with pytest.raises(AdapterError):
        index.record([], "A", "test", project=tmp_path)
    assert index.path.read_bytes() == b"unrelated"


def test_atomic_import_survives_interruption_after_publication(tmp_path, monkeypatch):
    legacy = SessionIndex(tmp_path / "sessions.json", provider="local")
    legacy.record([], "A", "test", project=tmp_path)
    index = ManagedIndex(tmp_path / "sessions.sqlite3", "local")
    rename = os.rename

    def interrupted(src, dst):
        rename(src, dst)
        assert index.path.stat().st_nlink == 1
        raise OSError("interruption")

    monkeypatch.setattr(os, "rename", interrupted)
    with pytest.raises(AdapterError):
        index.count()
    assert index.binding("A", tmp_path) == (True, True)
    index.forget_session("A")
    index.path.unlink()
    assert index.count() == 0


def test_standalone_service_can_start_without_python_sqlite(tmp_path):
    script = """
import sys
from pathlib import Path
sys.modules["sqlite3"] = None
sys.path.insert(0, sys.argv[1])
from claude_adapter.config import Settings
from claude_adapter.server import create_app
app = create_app(Settings(data_dir=Path.cwd()))
index = app.state.runner.index
index.record([], "A", "test")
assert index.sessions() == {"A": None}
"""
    src = Path(__file__).resolve().parents[1] / "src"
    subprocess.run([sys.executable, "-IBc", script, str(src)], env={"HOME": str(tmp_path)},
                   cwd=tmp_path, check=True, timeout=60)
