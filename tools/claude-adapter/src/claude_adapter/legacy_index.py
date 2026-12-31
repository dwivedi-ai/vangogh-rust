"""One-time streaming import of the v1 session map. Never rewrite the original."""

import json
from collections.abc import Iterator
from typing import TextIO

from .session_index import Entry


def legacy_entries(stream: TextIO) -> Iterator[tuple[str, Entry]]:
    # v1 is a single JSON object, not JSON lines. Decode only one key or
    # record at a time, including when the old index spans many megabytes.
    decoder = json.JSONDecoder()
    buffer = ""

    def fill() -> bool:
        nonlocal buffer
        if len(buffer) > 1 << 20:
            raise ValueError("oversized session entry")
        chunk = stream.read(8192)
        buffer = (buffer + chunk).lstrip()
        return bool(chunk)

    def take(token: str) -> bool:
        nonlocal buffer
        while not buffer and fill():
            pass
        if not buffer.startswith(token):
            return False
        buffer = buffer[len(token):].lstrip()
        return True

    def value():
        nonlocal buffer
        while True:
            try:
                item, end = decoder.raw_decode(buffer)
                buffer = buffer[end:].lstrip()
                return item
            except json.JSONDecodeError:
                if not fill():
                    raise

    def keys() -> Iterator[str]:
        if not take("{"):
            raise ValueError
        if take("}"):
            return
        while True:
            key = value()
            if not isinstance(key, str) or not take(":"):
                raise ValueError
            yield key
            if take("}"):
                return
            if not take(","):
                raise ValueError

    required = {"version", "conversations"}
    for key in keys():
        if key not in required:
            raise ValueError
        required.remove(key)
        if key == "conversations":
            for fingerprint in keys():
                yield fingerprint, Entry(**value())
        elif value() != 1:
            raise ValueError
    if required or buffer:
        raise ValueError
    while fill():
        if buffer:
            raise ValueError
