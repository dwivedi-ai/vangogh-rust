"""Run a batch of research prompts through claude-adapter and log every result to JSONL.

    uv run claude-adapter serve                      # in another terminal
    uv run python examples/research_log.py prompts.txt --out results.jsonl --model claude-sonnet-5

prompts.txt holds one prompt per line, or one JSON object per line:
    {"id": "q1", "prompt": "…", "system": "…", "follow_up": "…"}

Each record keeps what you need to trust and reuse the result later: the full
response, usage, stop reason, latency, and the adapter's headers (the CLI
session id, plus anything emulated, ignored or warned about).

Limits on metered requests:
* requests run one at a time, with an optional --delay between them;
* re-running the same command skips prompts already logged, so an
  interrupted batch resumes instead of starting over;
* on a 429 (usage limit, or paid extra usage) it stops and tells you when to resume.

Continue any logged conversation later by sending its history back unchanged,
or with the header  x-claude-adapter-session: <session_id from the record>.
"""

import argparse
import hashlib
import json
import sys
import time
from datetime import datetime, timezone
from pathlib import Path

import anthropic

ADAPTER_HEADERS = ("x-claude-adapter-session-id", "x-claude-adapter-warning", "x-claude-adapter-emulated", "x-claude-adapter-ignored")


def load_prompts(path: Path) -> list[dict]:
    items = []
    for n, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        item = json.loads(line) if line.startswith("{") else {"prompt": line}
        item.setdefault("id", hashlib.sha256(item["prompt"].encode()).hexdigest()[:12])
        items.append(item)
    return items


def done_ids(out: Path) -> set[str]:
    if not out.exists():
        return set()
    ids = set()
    for line in out.read_text(encoding="utf-8").splitlines():
        record = json.loads(line)
        if not record.get("error"):
            ids.add(record["id"])
    return ids


def ask(client: anthropic.Anthropic, args: argparse.Namespace, messages: list[dict], system: str | None) -> dict:
    kwargs = {"model": args.model, "max_tokens": args.max_tokens, "messages": messages}
    if system:
        kwargs["system"] = system
    if args.effort:
        kwargs["output_config"] = {"effort": args.effort}
    started = time.monotonic()
    raw = client.messages.with_raw_response.create(**kwargs)
    message = raw.parse()
    return {
        "response": message.model_dump(mode="json"),
        "text": "".join(b.text for b in message.content if b.type == "text"),
        "latency_s": round(time.monotonic() - started, 2),
        "adapter": {h.removeprefix("x-claude-adapter-"): raw.headers[h] for h in ADAPTER_HEADERS if h in raw.headers},
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("prompts", type=Path, help="text file: one prompt per line, or JSON objects per line")
    parser.add_argument("--out", type=Path, default=Path("results.jsonl"))
    parser.add_argument("--model", default="claude-sonnet-5")
    parser.add_argument("--max-tokens", type=int, default=2000)
    parser.add_argument("--effort", choices=["low", "medium", "high", "xhigh", "max"])
    parser.add_argument("--system", help="system prompt for prompts that don't set their own")
    parser.add_argument("--delay", type=float, default=0.0, help="seconds to wait between requests")
    parser.add_argument("--base-url", default="http://127.0.0.1:8787")
    args = parser.parse_args()

    client = anthropic.Anthropic(base_url=args.base_url, api_key="unused-by-adapter", max_retries=0)
    prompts = load_prompts(args.prompts)
    skip = done_ids(args.out)
    todo = [p for p in prompts if p["id"] not in skip]
    print(f"{len(prompts)} prompts, {len(prompts) - len(todo)} already logged, {len(todo)} to run -> {args.out}")

    with args.out.open("a", encoding="utf-8") as out:
        for i, item in enumerate(todo, 1):
            system = item.get("system") or args.system
            record = {"id": item["id"], "time": datetime.now(timezone.utc).isoformat(), "model": args.model,
                      "effort": args.effort, "system": system, "prompt": item["prompt"], "turns": []}
            messages = [{"role": "user", "content": item["prompt"]}]
            try:
                questions = [item["prompt"]] + ([item["follow_up"]] if item.get("follow_up") else [])
                for n, question in enumerate(questions):
                    if n:
                        messages.append({"role": "user", "content": question})
                    turn = ask(client, args, messages, system)
                    record["turns"].append({"question": question, **turn})
                    # Send the reply back unchanged so the adapter can continue this conversation.
                    messages.append({"role": "assistant", "content": turn["response"]["content"]})
            except anthropic.RateLimitError as exc:
                retry = exc.response.headers.get("retry-after")
                print(f"\nStopped: {exc.message}" + (f" (retry after ~{int(retry) // 60} min)" if retry else ""))
                print("Re-run the same command later; finished prompts are skipped.")
                sys.exit(2)
            except anthropic.APIError as exc:
                record["error"] = f"{type(exc).__name__}: {getattr(exc, 'message', exc)}"
            out.write(json.dumps(record, ensure_ascii=False) + "\n")
            out.flush()

            last = record["turns"][-1] if record["turns"] else {}
            warn = (last.get("adapter") or {}).get("warning")
            status = record.get("error") or f"{last['response']['usage']['output_tokens']} tokens, {last['latency_s']}s"
            print(f"[{i}/{len(todo)}] {item['id']}: {status}" + (f"  (warning: {warn})" if warn else ""))
            if args.delay and i < len(todo):
                time.sleep(args.delay)


if __name__ == "__main__":
    main()
