"""Explicitly start the installed CLI's own sign-in. Never inspect its output or callback."""

import asyncio
import os
import subprocess
import sys

from .config import subprocess_env
from .discovery import Executable
from .errors import AdapterError

TIMEOUT = 180
DESKTOP_ENV = ("DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS", "XDG_CURRENT_DESKTOP",
               "XDG_SESSION_TYPE", "XDG_SESSION_DESKTOP", "DESKTOP_SESSION")


class NativeLogin:
    def __init__(self, discovery):
        self.discovery = discovery
        self.task: asyncio.Task | None = None
        self.error: str | None = None

    @property
    def pending(self) -> bool:
        return self.task is not None and not self.task.done()

    async def start(self, runner) -> None:
        if sys.platform.startswith("linux") and not (os.getenv("DISPLAY") or os.getenv("WAYLAND_DISPLAY")):
            raise AdapterError(409, "Open vanGogh on a desktop where Claude Code can open your browser.")
        binary = Executable.find(runner.settings)
        auth, _ = await self.discovery.status(refresh=True)
        if not binary or not auth.get("canLogin"):
            raise AdapterError(409, "Check your installed Claude Code and current sign-in in Settings.")
        self.discovery.verify(binary, None)
        if self.pending or runner.turns or runner.waiting_tool_calls:
            raise AdapterError(409, "Claude Code is busy. Finish or cancel its current task.")
        self.error = None
        self.task = asyncio.create_task(self._wait(binary))

    async def _wait(self, binary: Executable) -> None:
        env = subprocess_env()
        env.update({k: os.environ[k] for k in DESKTOP_ENV if k in os.environ})
        try:
            self.discovery.verify(binary, None)
            with subprocess.Popen(
                [binary.path, "auth", "login", "--claudeai"], cwd=self.discovery.settings.work_dir, env=env,
                stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True,
            ) as cli:
                try:
                    async with asyncio.timeout(TIMEOUT):
                        while cli.poll() is None:
                            await asyncio.sleep(0.2)
                    if cli.returncode:
                        self.error = "Claude Code sign-in did not complete. Check its browser access and try again."
                finally:
                    if cli.poll() is None:
                        # The browser belongs to the user, not to the bridge.
                        cli.kill()
                        await asyncio.to_thread(cli.wait)
        except TimeoutError:
            self.error = "Claude Code sign-in expired. Try again from a desktop with browser access."
        except (OSError, AdapterError):
            self.error = "Could not start Claude Code sign-in. Check the installation and try again."
        finally:
            self.discovery.invalidate()

    async def cancel(self) -> None:
        if self.pending:
            self.task.cancel()
            await asyncio.gather(self.task, return_exceptions=True)
