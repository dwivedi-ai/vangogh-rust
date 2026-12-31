import pytest

from claude_adapter.errors import AdapterError
from claude_adapter.session_index import SessionIndex, fingerprint


def test_fingerprint_ignores_sdk_serialisation_noise():
    sent = [
        {"role": "user", "content": "hi"},
        {"role": "assistant", "content": [{"type": "text", "text": "hello"},
                                          {"type": "tool_use", "id": "t", "name": "n", "input": {"a": 1, "b": 2}}]},
    ]
    echoed = [
        {"role": "user", "content": [{"type": "text", "text": "hi", "cache_control": {"type": "ephemeral"}}]},
        {"role": "assistant", "content": [{"type": "text", "text": "hello", "citations": None},
                                          {"type": "tool_use", "input": {"b": 2, "a": 1}, "name": "n", "id": "t"}]},
    ]
    assert fingerprint(sent) == fingerprint(echoed)


def test_fingerprint_detects_real_changes():
    base = [{"role": "user", "content": "hi"}, {"role": "assistant", "content": "hello"}]
    edited = [{"role": "user", "content": "hi"}, {"role": "assistant", "content": "hello!"}]
    assert fingerprint(base) != fingerprint(edited)


def test_tool_pictures_identify_nothing():
    """A client may leave out the pictures of earlier tool results: the CLI has them already."""
    picture = {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "cGl4ZWxz"}}

    def asked(*content, attached=()):
        return [
            {"role": "user", "content": [{"type": "text", "text": "hi"}, *attached]},
            {"role": "assistant", "content": [{"type": "tool_use", "id": "t", "name": "look", "input": {}}]},
            {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t", "content": list(content)}]},
        ]

    text = {"type": "text", "text": "a snapshot"}
    assert fingerprint(asked(text, picture)) == fingerprint(asked(text))
    assert fingerprint(asked(text, picture)) != fingerprint(asked({"type": "text", "text": "another"}, picture))
    assert fingerprint(asked(text)) != fingerprint(asked(text, attached=[picture])), "what a person attached counts"


def test_thinking_matched_by_signature_only():
    a = [{"role": "assistant", "content": [{"type": "thinking", "thinking": "", "signature": "sig"}]}]
    b = [{"role": "assistant", "content": [{"type": "thinking", "thinking": "summary text", "signature": "sig"}]}]
    assert fingerprint(a) == fingerprint(b)


def test_index_persists(tmp_path):
    path = tmp_path / "sessions.json"
    conv = [{"role": "user", "content": "q"}, {"role": "assistant", "content": "a"}]
    SessionIndex(path).record(conv, "sess-1", "m", note="n")
    reloaded = SessionIndex(path)
    entry = reloaded.lookup(conv)
    assert entry.session_id == "sess-1" and entry.note == "n" and entry.preview == "q"
    reloaded.forget_session("sess-1")
    assert SessionIndex(path).lookup(conv) is None


def test_identical_project_exchanges_require_original_run(tmp_path):
    path = tmp_path / "sessions.json"
    conversation = [{"role": "user", "content": "Hi"}, {"role": "assistant", "content": "Done"}]
    index = SessionIndex(path)
    for tag in ("A", "B"):
        index.record(conversation, f"session-{tag}", "model", tag=tag, project=tmp_path)
    restarted = SessionIndex(path)
    assert restarted.lookup(conversation, tmp_path, "A").session_id == "session-A"
    assert restarted.lookup(conversation, tmp_path, "B").session_id == "session-B"
    assert restarted.lookup(conversation, tmp_path, "C") is None
    assert restarted.lookup(conversation, tmp_path / "elsewhere", "A") is None
    assert restarted.lookup(conversation) is None


def test_two_adapter_instances_keep_each_others_sessions_and_no_project_prompt(tmp_path):
    path = tmp_path / "sessions.json"
    first, second = SessionIndex(path), SessionIndex(path)
    messages = [{"role": "user", "content": "PRIVATE"}]
    first.record(messages, "A", "sonnet", tag="a", project=tmp_path)
    second.record(messages, "B", "sonnet", tag="b", project=tmp_path)
    assert "PRIVATE" not in path.read_text()
    assert first.sessions() == second.sessions() == {"A": str(tmp_path), "B": str(tmp_path)}
    assert path.stat().st_mode & 0o777 == 0o600
    first.forget_session("A")
    assert second.sessions() == {"B": str(tmp_path)}


@pytest.mark.parametrize("broken", ["[", "{}", '{"version":1,"conversations":{"/":{"oops":"PRIVATE"}}}'])
def test_damaged_index_is_preserved_and_never_grants_a_session(tmp_path, broken):
    path = tmp_path / "sessions.json"
    index = SessionIndex(path)
    path.write_text(broken)
    with pytest.raises(AdapterError, match="unreadable"):
        index.record([], "A", "sonnet")
    with pytest.raises(AdapterError, match="unreadable"):
        index.sessions()
    assert path.read_text() == broken
    path.write_text('{"version":1,"conversations":{}}')
    assert index.sessions() == {} and not index.error


def test_interrupted_index_write_keeps_previous_file_and_cleans_temp(tmp_path, monkeypatch):
    path = tmp_path / "sessions.json"
    index = SessionIndex(path)
    index.record([], "A", "sonnet")
    original = path.read_bytes()

    def disk_full(*_):
        raise OSError("no space")

    monkeypatch.setattr("claude_adapter.storage.os.replace", disk_full)
    with pytest.raises(AdapterError, match="free space"):
        index.record([], "B", "sonnet")
    assert index.sessions() == {"A": None} and path.read_bytes() == original
    assert list(tmp_path.iterdir()) == [path]
