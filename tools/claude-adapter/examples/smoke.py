"""End-to-end smoke test against a running adapter, using the official Anthropic SDK.

    uv run claude-adapter serve          # in another terminal
    uv run python examples/smoke.py [model] [check ...]
    CLAUDE_ADAPTER_URL=http://127.0.0.1:8788 uv run python examples/smoke.py   # another port

Each check makes one or two real (small) requests billed to the selected provider.
"""

import base64
import json
import struct
import sys
import zlib

import os

import anthropic

MODEL = sys.argv[1] if len(sys.argv) > 1 else "claude-haiku-4-5-20251001"
BASE_URL = os.getenv("CLAUDE_ADAPTER_URL", "http://127.0.0.1:8787")
client = anthropic.Anthropic(base_url=BASE_URL, api_key="unused-by-adapter")

WEATHER_TOOL = {
    "name": "get_weather",
    "description": "Get the current weather for a city.",
    "input_schema": {"type": "object", "properties": {"city": {"type": "string"}}, "required": ["city"]},
}


def blue_png() -> str:
    w = h = 24
    raw = b"".join(b"\x00" + bytes([30, 90, 220]) * w for _ in range(h))

    def chunk(tag: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")
    return base64.b64encode(png).decode()


def check(name, fn):
    try:
        fn()
        print(f"PASS  {name}")
    except Exception as exc:  # noqa: BLE001
        print(f"FAIL  {name}: {type(exc).__name__}: {exc}")


def basic():
    msg = client.messages.create(model=MODEL, max_tokens=200, system="Answer in one short sentence.",
                                 messages=[{"role": "user", "content": "What is the capital of France?"}])
    assert msg.stop_reason == "end_turn", msg.stop_reason
    assert "Paris" in msg.content[0].text, msg.content
    assert msg.usage.input_tokens > 0 and msg.usage.output_tokens > 0


def streaming():
    with client.messages.stream(model=MODEL, max_tokens=200,
                                messages=[{"role": "user", "content": "Count from 1 to 5, comma separated."}]) as stream:
        chunks = list(stream.text_stream)
        final = stream.get_final_message()
    assert len(chunks) >= 1 and "5" in "".join(chunks), chunks
    assert final.stop_reason == "end_turn"


def multi_turn():
    # The adapter continues conversations it produced (via the CLI's --resume/--fork-session).
    messages = [{"role": "user", "content": "My secret word is PELICAN. Invent a one-word codename for it and tell me the codename."}]
    first = client.messages.create(model=MODEL, max_tokens=300, messages=messages)
    messages += [{"role": "assistant", "content": first.content},
                 {"role": "user", "content": "Repeat my secret word and the codename you invented, nothing else."}]
    second = client.messages.create(model=MODEL, max_tokens=100, messages=messages)
    assert "PELICAN" in second.content[0].text, second.content


def history_not_produced_by_adapter():
    try:
        client.messages.create(model=MODEL, max_tokens=50, messages=[
            {"role": "user", "content": "hi"}, {"role": "assistant", "content": "fabricated"}, {"role": "user", "content": "?"}])
    except anthropic.BadRequestError as exc:
        assert "not produced by this claude-adapter" in str(exc)
    else:
        raise AssertionError("expected BadRequestError")


def explicit_session_and_listing():
    raw = client.messages.with_raw_response.create(model=MODEL, max_tokens=50,
                                                   messages=[{"role": "user", "content": "My favourite colour is teal. Reply 'ok'."}])
    session = raw.headers["x-claude-adapter-session-id"]
    follow = client.messages.create(model=MODEL, max_tokens=50, extra_headers={"x-claude-adapter-session": session},
                                    messages=[{"role": "user", "content": "What is my favourite colour? One word."}])
    assert "teal" in follow.content[0].text.lower(), follow.content
    import httpx
    listed = httpx.get(f"{BASE_URL}/v1/adapter/sessions").json()["data"]
    assert any(s["session_id"] == session for s in listed), listed[:3]


def tool_round_trip():
    messages = [{"role": "user", "content": "What's the weather in Paris right now?"}]
    first = client.messages.create(model=MODEL, max_tokens=500, tools=[WEATHER_TOOL], messages=messages)
    assert first.stop_reason == "tool_use", first.stop_reason
    call = next(b for b in first.content if b.type == "tool_use")
    assert call.name == "get_weather" and call.input.get("city"), call
    messages += [
        {"role": "assistant", "content": first.content},
        {"role": "user", "content": [{"type": "tool_result", "tool_use_id": call.id, "content": "14C, light rain"}]},
    ]
    second = client.messages.create(model=MODEL, max_tokens=500, tools=[WEATHER_TOOL], messages=messages)
    assert second.stop_reason == "end_turn", second.stop_reason
    assert "14" in second.content[-1].text, second.content


def tool_choice_forced():
    msg = client.messages.create(model=MODEL, max_tokens=300, tools=[WEATHER_TOOL],
                                 tool_choice={"type": "tool", "name": "get_weather"},
                                 messages=[{"role": "user", "content": "Tell me about Tokyo."}])
    assert any(b.type == "tool_use" for b in msg.content), msg.content


def stop_sequence():
    msg = client.messages.create(model=MODEL, max_tokens=200, stop_sequences=["7"],
                                 messages=[{"role": "user", "content": "Count from 1 to 10, one number per line. No other text."}])
    assert msg.stop_reason == "stop_sequence" and msg.stop_sequence == "7", (msg.stop_reason, msg.stop_sequence)
    assert "6" in msg.content[0].text and "7" not in msg.content[0].text, msg.content[0].text


def max_tokens():
    msg = client.messages.create(model=MODEL, max_tokens=20,
                                 messages=[{"role": "user", "content": "Write a 300 word essay about rivers."}])
    assert msg.stop_reason == "max_tokens", msg.stop_reason
    assert msg.usage.output_tokens <= 25, msg.usage


def image():
    msg = client.messages.create(model=MODEL, max_tokens=50, messages=[{"role": "user", "content": [
        {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": blue_png()}},
        {"type": "text", "text": "What color is this square? One word."},
    ]}])
    assert "blue" in msg.content[0].text.lower(), msg.content


def structured_output():
    schema = {"type": "object", "properties": {"name": {"type": "string"}, "age": {"type": "integer"}},
              "required": ["name", "age"], "additionalProperties": False}
    msg = client.messages.create(model=MODEL, max_tokens=500, output_config={"format": {"type": "json_schema", "schema": schema}},
                                 messages=[{"role": "user", "content": "John Smith is 42 and lives in Boston."}])
    data = json.loads(msg.content[-1].text)
    assert data == {"name": "John Smith", "age": 42}, data


def thinking():
    # Newer models think adaptively (they may skip thinking on trivial prompts) and hide
    # the thinking text unless display="summarized" is requested, same as the API.
    msg = client.messages.create(model=MODEL, max_tokens=8000,
                                 thinking={"type": "enabled", "budget_tokens": 4000, "display": "summarized"},
                                 messages=[{"role": "user", "content": "How many distinct ways can you make 37 cents from 1, 5, 10 and 25 cent coins? Just the number."}])
    assert msg.content[0].type == "thinking" and msg.content[0].signature, [b.type for b in msg.content]
    assert "24" in msg.content[-1].text, msg.content[-1].text


def slash_text():
    # The CLI would run this as a slash command; the adapter makes sure it reaches the model.
    msg = client.messages.create(model=MODEL, max_tokens=50,
                                 messages=[{"role": "user", "content": "/compact is not a command here. What is 2+3? Reply with just the number."}])
    assert "5" in msg.content[0].text, msg.content


def errors():
    try:
        client.messages.create(model="claude-nonexistent-9", max_tokens=10, messages=[{"role": "user", "content": "hi"}])
    except anthropic.NotFoundError:
        pass
    else:
        raise AssertionError("expected NotFoundError")
    try:
        client.messages.create(model=MODEL, max_tokens=10, messages=[{"role": "assistant", "content": "hi"}])
    except anthropic.BadRequestError:
        pass
    else:
        raise AssertionError("expected BadRequestError")


def count_tokens():
    result = client.messages.count_tokens(model=MODEL, messages=[{"role": "user", "content": "Hello there"}])
    assert result.input_tokens > 0


def streaming_tool_use():
    with client.messages.stream(model=MODEL, max_tokens=500, tools=[WEATHER_TOOL],
                                messages=[{"role": "user", "content": "Weather in Oslo and in Lima? Use the tool for each."}]) as stream:
        final = stream.get_final_message()
    calls = [b for b in final.content if b.type == "tool_use"]
    assert final.stop_reason == "tool_use" and calls, final
    assert all(c.name == "get_weather" and c.input.get("city") for c in calls), calls


def thinking_tool_round_trip():
    kwargs = dict(model=MODEL, max_tokens=3000, tools=[WEATHER_TOOL], thinking={"type": "enabled", "budget_tokens": 1024})
    messages = [{"role": "user", "content": "Should I take an umbrella in Paris today?"}]
    first = client.messages.create(messages=messages, **kwargs)
    assert first.stop_reason == "tool_use", first.stop_reason
    call = next(b for b in first.content if b.type == "tool_use")
    messages += [
        {"role": "assistant", "content": first.content},
        {"role": "user", "content": [{"type": "tool_result", "tool_use_id": call.id, "content": "Heavy rain all day"}]},
    ]
    second = client.messages.create(messages=messages, **kwargs)
    assert second.stop_reason == "end_turn" and "umbrella" in second.content[-1].text.lower(), second.content


def system_blocks_and_cache_control():
    raw = client.messages.with_raw_response.create(
        model=MODEL, max_tokens=50, extra_body={"temperature": 0.2},
        system=[{"type": "text", "text": "Always answer in French.", "cache_control": {"type": "ephemeral"}}],
        messages=[{"role": "user", "content": "Say hello."}],
    )
    msg = raw.parse()
    ignored = raw.headers.get("x-claude-adapter-ignored", "")
    assert "temperature" in ignored and "cache_control" in ignored, ignored
    assert any(w in msg.content[0].text.lower() for w in ("bonjour", "salut")), msg.content


def parallel_requests():
    from concurrent.futures import ThreadPoolExecutor

    def ask(n):
        m = client.messages.create(model=MODEL, max_tokens=20, messages=[{"role": "user", "content": f"Reply with just the number {n}."}])
        return m.content[0].text.strip()

    with ThreadPoolExecutor(4) as pool:
        answers = list(pool.map(ask, [11, 22, 33, 44]))
    assert all(str(n) in a for n, a in zip([11, 22, 33, 44], answers)), answers


def prompt_caching_across_calls():
    """A growing conversation: later calls should read the earlier prefix from cache."""
    messages = [{"role": "user", "content": "Reference text:\n" + ("The quick brown fox jumps over the lazy dog. " * 400) + "\nReply 'ok'."}]
    reads = []
    for question in ("Which animal is lazy? One word.", "Which animal jumps? One word.", "What colour is the fox? One word."):
        msg = client.messages.create(model=MODEL, max_tokens=30, messages=messages)
        reads.append(msg.usage.cache_read_input_tokens or 0)
        messages += [{"role": "assistant", "content": msg.content}, {"role": "user", "content": question}]
    print(f"      cache_read_input_tokens per call: {reads}")
    assert reads[-1] > 1000, reads


CHECKS = [
    basic, streaming, multi_turn, history_not_produced_by_adapter, explicit_session_and_listing, tool_round_trip, streaming_tool_use, thinking_tool_round_trip, tool_choice_forced,
    stop_sequence, max_tokens, image, structured_output, thinking, slash_text, system_blocks_and_cache_control,
    errors, count_tokens, parallel_requests, prompt_caching_across_calls,
]

if __name__ == "__main__":
    only = set(sys.argv[2:])
    for fn in CHECKS:
        if not only or fn.__name__ in only:
            check(fn.__name__, fn)
