"""Private CLI session ownership. Standalone Messages still uses sessions.json."""

import contextlib
import hashlib
import json
import os
import re
import sqlite3
import stat
import tempfile
from pathlib import Path
from typing import NamedTuple

from .errors import AdapterError
from .legacy_index import legacy_entries
from .session_index import fingerprint, index_lock, profile_digest


class Resume(NamedTuple):
    session_id: str
    note: bool


def _digest(value: str) -> bytes:
    return hashlib.sha256(value.encode()).digest()


def _key(messages: list[dict], project: Path | None, tag: str | None) -> bytes:
    return _digest(json.dumps([str(project) if project else None, tag, fingerprint(messages)]))


def _import(path: Path):
    with path.open(encoding="utf-8") as stream:
        for key, entry in legacy_entries(stream):
            if not re.match(r"^[0-9a-f]{64}:", key):
                # v1 standalone entries have no proof of native profile.
                continue
            scope, raw = key.split(":", 1)
            project, tag, fp = json.loads(raw)
            if (not isinstance(project, str) or not project or project != entry.project or tag != entry.tag
                    or not re.fullmatch(r"[0-9a-f]{64}", fp) or not re.fullmatch(r"[!-~]{1,512}", entry.session_id)):
                raise ValueError
            yield bytes.fromhex(scope), entry.session_id, _digest(project), _digest(raw), bool(entry.note)


_INSERT = "INSERT INTO handles VALUES (?,?,?,?,?)"
_FORMAT = 0x56474301  # VGC, schema 1


def _create(path: Path, legacy: Path | None) -> None:
    path.touch(mode=0o600, exist_ok=False)
    with contextlib.closing(sqlite3.connect(path)) as db, db:
        db.execute("BEGIN")
        db.execute(f"PRAGMA application_id={_FORMAT}")
        db.execute("""CREATE TABLE handles (
            profile BLOB NOT NULL, handle TEXT NOT NULL, project BLOB NOT NULL,
            exchange BLOB NOT NULL, diverged INTEGER NOT NULL, UNIQUE(profile, handle))""")
        db.execute("CREATE INDEX continuation ON handles(profile, exchange)")
        if legacy:
            db.executemany(_INSERT, _import(legacy))


class ManagedIndex:
    def __init__(self, path: Path, provider: str):
        self.path = path
        self._legacy = path.with_suffix(".json")
        self._migrated = path.with_suffix(".v1-imported")
        self._scope = profile_digest(provider)
        self.error: str | None = None

    def _prepare(self, write: bool) -> bool:
        parent = self.path.parent
        if self.path.is_symlink() or self._migrated.is_symlink():
            raise ValueError
        if parent.exists() and (not parent.stat().st_mode & 0o222 or not os.access(parent, os.W_OK)):
            raise PermissionError
        if not self.path.exists():
            with index_lock(parent):
                if not self.path.exists():
                    migrate = not self._migrated.exists() and self._legacy.exists()
                    if not write and not migrate:
                        return False
                    if migrate and (self._legacy.is_symlink() or not self._legacy.is_file()):
                        raise ValueError
                    with tempfile.TemporaryDirectory(dir=parent) as tmp:
                        staged = Path(tmp) / self.path.name
                        _create(staged, self._legacy if migrate else None)
                        # All publishers take index_lock. A single rename keeps
                        # even a crash immediately after publication at nlink=1.
                        if self.path.exists() or self.path.is_symlink():
                            raise FileExistsError
                        os.rename(staged, self.path)
        metadata = self.path.lstat()
        if (not stat.S_ISREG(metadata.st_mode) or metadata.st_nlink != 1 or metadata.st_size < 100
                or not metadata.st_mode & 0o222 or not os.access(self.path, os.W_OK)):
            raise ValueError
        return True

    @contextlib.contextmanager
    def _open(self, write: bool = False):
        # Scope every connection to one operation, so a reset directory or
        # replacement database cannot keep a stale grant alive.
        try:
            if not self._prepare(write):
                yield None
            else:
                uri = self.path.absolute().as_uri() + "?mode=rw"
                with contextlib.closing(sqlite3.connect(uri, uri=True, timeout=1)) as db, db:
                    db.execute("PRAGMA trusted_schema=OFF")
                    if db.execute("PRAGMA application_id").fetchone() != (_FORMAT,):
                        raise ValueError
                    # A validated import is one-way. Even removing the database
                    # must not resurrect a forgotten handle from the rollback copy.
                    if not self._migrated.exists() and self._legacy.exists():
                        self._migrated.touch(mode=0o600)
                    yield db
            self.error = None
        except (sqlite3.Error, OSError, ValueError, TypeError, RecursionError) as exc:
            self.error = ("Claude's local session index is unavailable. Check free space, permissions and "
                          "the adapter data directory. Restore a known good index or select a new directory.")
            raise AdapterError(503, self.error) from exc

    def check(self) -> None:
        with self._open() as db:
            if db is not None:
                db.execute("SELECT profile, handle, project, exchange, diverged FROM handles LIMIT 0")

    def count(self) -> int:
        with self._open() as db:
            return db.execute("SELECT count(*) FROM handles WHERE profile=?", (self._scope,)).fetchone()[0] if db else 0

    def binding(self, handle: str, project: Path | None) -> tuple[bool, bool]:
        with self._open() as db:
            row = db and db.execute("SELECT project FROM handles WHERE profile=? AND handle=?",
                                    (self._scope, handle)).fetchone()
            owner = _digest(str(project)) if project else b""
            return row is not None, row == (owner,)

    def lookup(self, messages: list[dict], project: Path | None = None, tag: str | None = None) -> Resume | None:
        with self._open() as db:
            row = db and db.execute("SELECT handle, diverged FROM handles WHERE profile=? AND exchange=? "
                                    "ORDER BY rowid DESC LIMIT 1", (self._scope, _key(messages, project, tag))).fetchone()
            return Resume(row[0], bool(row[1])) if row else None

    def record(self, messages: list[dict], session_id: str, model: str, note: str | None = None,
               tag: str | None = None, project: Path | None = None) -> None:
        if not isinstance(session_id, str) or not re.fullmatch(r"[!-~]{1,512}", session_id):
            raise AdapterError(502, "Claude Code returned an invalid session handle.")
        with self._open(write=True) as db:
            db.execute(_INSERT, (self._scope, session_id, _digest(str(project)) if project else b"",
                                 _key(messages, project, tag), bool(note)))

    def forget_session(self, session_id: str) -> None:
        with self._open() as db:
            if db is not None:
                db.execute("DELETE FROM handles WHERE profile=? AND handle=?", (self._scope, session_id))
