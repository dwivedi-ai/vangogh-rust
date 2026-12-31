"""``claude-adapter`` command: serve | status."""

import argparse
import asyncio
import json
import os
import sys

from .config import ConfigurationError, Settings
from .runner import ClaudeRunner


def _serve(args: argparse.Namespace) -> None:
    import uvicorn

    from .server import create_app

    settings = Settings()
    settings.host = args.host or settings.host
    settings.port = args.port or settings.port
    if settings.host not in ("127.0.0.1", "localhost", "::1") and not settings.api_key:
        sys.exit(
            "Refusing to listen on a non-loopback address without CLAUDE_ADAPTER_API_KEY. "
            "Keep this adapter local and private."
        )
    # Do not wait indefinitely for an outstanding permission prompt before
    # lifespan cleanup can stop each CLI process group.
    server = uvicorn.Server(uvicorn.Config(create_app(settings), host=settings.host, port=settings.port,
                                           log_level=args.log_level, timeout_graceful_shutdown=1))
    asyncio.run(_serve_managed(server))


async def _serve_managed(server) -> None:
    # The Rust server owns the sole writer of this pipe. It closes even
    # when a crash prevents normal shutdown and the CLI is parked at MCP.
    if os.name != "posix" or os.getenv("CLAUDE_ADAPTER_WATCH_STDIN") != "1":
        await server.serve()
        return
    loop = asyncio.get_running_loop()
    fd = sys.stdin.fileno()

    def parent_disconnected() -> None:
        if not os.read(fd, 4096):
            loop.remove_reader(fd)
            server.should_exit = True

    loop.add_reader(fd, parent_disconnected)
    try:
        await server.serve()
    finally:
        loop.remove_reader(fd)


def _status(_: argparse.Namespace) -> None:
    settings = Settings()
    runner = ClaudeRunner(settings)
    settings.work_dir.mkdir(parents=True, exist_ok=True)
    status, _ = asyncio.run(runner.discovery.status())
    print(json.dumps(status, indent=2))
    if not status["programmatic"]:
        sys.exit(1)


def main() -> None:
    parser = argparse.ArgumentParser(prog="claude-adapter", description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    serve = sub.add_parser("serve", help="run the local API server")
    serve.add_argument("--host")
    serve.add_argument("--port", type=int)
    serve.add_argument("--log-level", default="info")
    serve.set_defaults(func=_serve)
    sub.add_parser("status", help="show Claude Code auth status").set_defaults(func=_status)
    args = parser.parse_args()
    try:
        args.func(args)
    except ConfigurationError as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()
