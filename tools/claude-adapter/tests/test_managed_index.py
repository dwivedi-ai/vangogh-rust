"""Private branch ownership and migration. No real accounts or projects."""

import json
import os
from concurrent.futures import ThreadPoolExecutor

import pytest
from fastapi.testclient import TestClient

from claude_adapter.errors import AdapterError
from claude_adapter.managed_index import ManagedIndex
from claude_adapter.server import create_app
from claude_adapter.session_index import SessionIndex
from test_server import make_env

MESSAGES = [{"role": "user", "content": "PRIVATE prompt"}]


@pytest.fixture
def paths(tmp_path, monkeypatch):
    monkeypatch.setenv("CLAUDE_CONFIG_DIR", str(tmp_path / "PRIVATE profile"))
    return tmp_path / "sessions.sqlite3", tmp_path / "sessions.json", tmp_path / "PRIVATE Été#?"


def test_import_keeps_scoped_forks_and_leaves_standalone_history_in_place(paths, monkeypatch):
    db, legacy, project = paths
    SessionIndex(legacy).record(MESSAGES, "standalone", "test")
    for provider in ("local", "api"):
        index = SessionIndex(legacy, provider=provider)
        for tag in ("PRIVATE a", "PRIVATE b"):
            index.record(MESSAGES, provider + tag[-1], "PRIVATE model", note="PRIVATE note", project=project, tag=tag)
    before = legacy.read_bytes()
    current = ManagedIndex(db, "local")
    assert current.count() == 2
    assert current.binding("standalone", None) == (False, False)
    assert current.binding("apia", project) == (False, False)
    assert current.binding("locala", project) == (True, True)
    assert current.binding("locala", project.parent) == (True, False)
    assert current.lookup(MESSAGES, project, "PRIVATE a") == ("locala", True)
    assert current.lookup(MESSAGES, project, "PRIVATE b") == ("localb", True)
    assert current.lookup(MESSAGES, project, "C") is None
    assert db.stat().st_mode & 0o777 == 0o600
    assert b"PRIVATE" not in db.read_bytes()
    assert ManagedIndex(db, "api").binding("apia", project) == (True, True)
    monkeypatch.setenv("CLAUDE_CONFIG_DIR", str(project))
    assert ManagedIndex(db, "local").count() == 0
    current.forget_session("locala")
    assert current.binding("locala", project) == (False, False)
    db.rename(db.with_suffix(".old"))
    assert current.count() == 0
    current.record(MESSAGES, "new", "test", project=project)
    assert current.count() == 1 and current.binding("locala", project) == (False, False)
    assert legacy.read_bytes() == before
    assert SessionIndex(legacy).lookup(MESSAGES).session_id == "standalone"


def test_bad_legacy_record_after_valid_data_rolls_back_entire_import(paths):
    db, legacy, project = paths
    SessionIndex(legacy, provider="local").record(MESSAGES, "A", "m", project=project)
    original = legacy.read_bytes()
    broken = original[:-2] + b', "corrupt": {"test":"PRIVATE"}}}'
    legacy.write_bytes(broken)
    index = ManagedIndex(db, "local")
    with pytest.raises(AdapterError) as failure:
        index.count()
    assert failure.value.status == 503 and "PRIVATE" not in failure.value.message
    assert legacy.read_bytes() == broken and set(db.parent.iterdir()) == {legacy}
    legacy.write_bytes(original)
    assert index.count() == 1 and not index.error


def test_concurrent_import_preserves_all_branches_and_isolates_credentials(paths):
    db, legacy, project = paths
    initial = SessionIndex(legacy, provider="local")
    initial.record(MESSAGES, "old", "test", project=project)
    entries = json.loads(legacy.read_text())
    entries["conversations"][next(iter(entries["conversations"]))]["preview"] = "PRIVATE" * 3000
    legacy.write_text(json.dumps(entries))

    def append(handle):
        index = ManagedIndex(db, "local")
        index.record(MESSAGES, handle, "PRIVATE", tag=handle, project=project)

    with ThreadPoolExecutor(max_workers=2) as pool:
        list(pool.map(append, ["A", "B"]))
    index = ManagedIndex(db, "local")
    assert index.count() == 3
    assert index.lookup(MESSAGES, project, "A") == ("A", False)
    assert index.lookup(MESSAGES, project, "B") == ("B", False)
    assert b"PRIVATE" not in db.read_bytes()


@pytest.mark.parametrize("damage", ["readonly", "symlink", "empty", "corrupt"])
def test_unusable_database_does_not_reset_or_authorize(paths, damage):
    db, _, project = paths
    index = ManagedIndex(db, "local")
    index.record(MESSAGES, "A", "test", project=project)
    if damage == "readonly":
        db.chmod(0o400)
    elif damage == "symlink":
        db.symlink_to(db.rename(db.with_suffix(".target")))
    else:
        db.write_bytes(b"" if damage == "empty" else b"damaged" * 50)
    saved = db.read_bytes()
    with pytest.raises(AdapterError):
        index.record(MESSAGES, "B", "test", project=project)
    with pytest.raises(AdapterError):
        index.binding("A", project)
    assert db.read_bytes() == saved


def test_replaced_database_is_observed_between_preflight_and_submission(paths):
    db, _, project = paths
    index = ManagedIndex(db, "local")
    index.record(MESSAGES, "A", "test", project=project)
    assert index.binding("A", project) == (True, True)
    replacement = ManagedIndex(db.with_name("other.sqlite3"), "local")
    replacement.record(MESSAGES, "A", "test", project=project.parent)
    os.replace(replacement.path, db)
    assert index.binding("A", project) == (True, False)
    assert index.lookup(MESSAGES, project) is None
    assert set(db.parent.iterdir()) == {db}


def test_private_metered_transport_does_not_expose_standalone_services(tmp_path, monkeypatch):
    env = make_env(tmp_path, monkeypatch, api_key="private", instance="public")
    with TestClient(create_app(env.settings)) as client:
        paths = {route.path for route in client.app.routes}
        assert "/v1/messages" in paths and "/v1/adapter/session" in paths
        assert paths.isdisjoint({"/v1/adapter/sessions", "/v1/adapter/sessions/{session_id}/messages",
                                 "/v1/messages/count_tokens", "/openapi.json"})
        assert not env.calls()
