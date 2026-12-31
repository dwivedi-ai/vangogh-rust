from claude_adapter.events import MessageAccumulator, StreamTranslator, events_from_message


def se(event):
    return {"type": "stream_event", "event": event}


START = se({"type": "message_start", "message": {
    "id": "msg_1", "type": "message", "role": "assistant", "model": "m", "content": [],
    "stop_reason": None, "stop_sequence": None, "container": None,
    "usage": {"input_tokens": 3, "output_tokens": 1, "inference_geo": "x"},
}})


def text_events(*chunks, stop_reason="end_turn"):
    lines = [START, se({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})]
    lines += [se({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": c}}) for c in chunks]
    lines += [
        se({"type": "content_block_stop", "index": 0}),
        se({"type": "message_delta", "delta": {"stop_reason": stop_reason, "stop_sequence": None, "stop_details": None}, "usage": {"output_tokens": 9}}),
        se({"type": "message_stop"}),
    ]
    return lines


def run(translator, lines):
    out = []
    for line in lines:
        out += translator.feed(line)
    return out


def accumulate(events):
    acc = MessageAccumulator()
    for e in events:
        acc.feed(e)
    return acc.message


def test_passthrough_cleans_cli_fields():
    t = StreamTranslator()
    events = run(t, text_events("Hel", "lo"))
    assert t.done
    msg = accumulate(events)
    assert msg == {
        "id": "msg_1", "type": "message", "role": "assistant", "model": "m",
        "content": [{"type": "text", "text": "Hello"}], "stop_reason": "end_turn", "stop_sequence": None,
        "usage": {"input_tokens": 3, "output_tokens": 9},
    }


def test_second_message_is_never_forwarded():
    t = StreamTranslator()
    events = run(t, text_events("a", stop_reason="max_tokens") + text_events("b"))
    assert accumulate(events)["content"][0]["text"] == "a"
    assert accumulate(events)["stop_reason"] == "max_tokens"


def test_tool_names_are_unprefixed():
    t = StreamTranslator()
    lines = [
        START,
        se({"type": "content_block_start", "index": 0, "content_block": {
            "type": "tool_use", "id": "toolu_1", "name": "mcp__client__lookup", "input": {}, "caller": {"type": "direct"}}}),
        se({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": '{"q": 1}'}}),
        se({"type": "content_block_stop", "index": 0}),
        se({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 4}}),
        se({"type": "message_stop"}),
    ]
    msg = accumulate(run(t, lines))
    assert msg["content"] == [{"type": "tool_use", "id": "toolu_1", "name": "lookup", "input": {"q": 1}}]
    assert msg["stop_reason"] == "tool_use"


def test_stop_sequence_split_across_deltas():
    t = StreamTranslator(stop_sequences=["END", "zzz"])
    events = run(t, text_events("1\n2\nE", "N", "D\n3"))
    assert t.done
    msg = accumulate(events)
    assert msg["content"][0]["text"] == "1\n2\n"
    assert (msg["stop_reason"], msg["stop_sequence"]) == ("stop_sequence", "END")
    assert events[-1] == {"type": "message_stop"}


def test_stop_sequence_not_hit_flushes_held_text():
    t = StreamTranslator(stop_sequences=["NEVER"])
    msg = accumulate(run(t, text_events("abc", "defgh")))
    assert msg["content"][0]["text"] == "abcdefgh" and msg["stop_reason"] == "end_turn"


def test_structured_output_mode():
    t = StreamTranslator(structured=True)
    lines = [
        START,
        se({"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "id": "t", "name": "StructuredOutput", "input": {}}}),
        se({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": '{"a": 1}'}}),
        se({"type": "content_block_stop", "index": 0}),
        se({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 5}}),
        se({"type": "message_stop"}),
    ]
    assert run(t, lines) == []  # buffered until the CLI has validated the output
    events = t.feed({"type": "result", "is_error": False, "structured_output": {"a": 1}})
    msg = accumulate(events)
    assert msg["content"] == [{"type": "text", "text": '{"a": 1}'}]
    assert msg["stop_reason"] == "end_turn" and msg["usage"]["output_tokens"] == 5


def test_error_result_maps_status():
    t = StreamTranslator()
    t.feed({"type": "assistant", "is_api_error_message": True, "error": "model_not_found", "message": {}})
    t.feed({"type": "result", "is_error": True, "result": "bad model", "api_error_status": 404})
    assert t.done and t.error.status == 404 and t.error.error_type == "not_found_error"
    assert "model_not_found" in t.error.message
    assert t.error.body()["error"]["origin"] == "claude_api"


def test_no_response_is_an_error():
    t = StreamTranslator()
    t.feed({"type": "result", "is_error": False, "num_turns": 0, "result": "/model isn't available"})
    assert t.error.status == 500
    assert t.error.body()["error"]["origin"] == "adapter"


def test_events_from_message_round_trips():
    msg = {
        "id": "m", "type": "message", "role": "assistant", "model": "x",
        "content": [
            {"type": "thinking", "thinking": "hmm", "signature": "sig"},
            {"type": "text", "text": "hi"},
            {"type": "tool_use", "id": "t", "name": "n", "input": {"k": [1, 2]}},
        ],
        "stop_reason": "tool_use", "stop_sequence": None, "usage": {"input_tokens": 1, "output_tokens": 2},
    }
    assert accumulate(events_from_message(msg)) == msg


def test_invalid_tool_input_json_is_kept_not_fatal():
    """Fine-grained tool streaming can produce invalid JSON: the reply still completes."""
    acc = MessageAccumulator()
    acc.feed(START["event"])
    acc.feed({"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "id": "t1", "name": "f", "input": {}}})
    acc.feed({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": '{"path": "M5 12", "stroke": '}})
    acc.feed({"type": "content_block_stop", "index": 0})
    acc.feed({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 5}})
    assert acc.message["content"][0]["input"] == {"INVALID_JSON": '{"path": "M5 12", "stroke": '}
    assert acc.message["stop_reason"] == "tool_use"
