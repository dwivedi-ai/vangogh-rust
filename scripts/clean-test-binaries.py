"""Reclaim Cargo's local debug test executables without discarding compiled dependencies."""

import argparse
import re
from pathlib import Path


def test_binaries(debug):
    # Match only Cargo test fingerprints in this checkout. If Cargo changes the
    # naming convention, skip unknown files rather than guessing from their size.
    for marker in (debug / ".fingerprint").glob("vangogh-*/test-*.json"):
        suffix = marker.parent.name.rsplit("-", 1)[-1]
        target = re.fullmatch(r"test-(?:lib|bin|integration-test)-([\w-]+)", marker.stem)
        if not target or not re.fullmatch(r"[a-f0-9]{16}", suffix):
            continue
        name = target[1].replace("-", "_")
        binary = debug / "deps" / f"{name}-{suffix}"
        if binary.is_symlink() or not binary.is_file() or not binary.with_suffix(".d").is_file():
            continue
        info = binary.stat()
        if info.st_nlink == 1 and info.st_mode & 0o111:
            yield binary


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dry-run", action="store_true", help="only report reclaimable space")
    args = parser.parse_args()
    debug = Path(__file__).resolve().parents[1] / "target" / "debug"
    if any(p.is_symlink() for p in (debug.parent, debug, debug / "deps", debug / ".fingerprint")):
        parser.error("skipping linked build directories")
    files = set(test_binaries(debug))
    size = sum(p.stat().st_size for p in files)
    if not args.dry_run:
        for p in files:
            p.unlink()
    print(f"{'Found' if args.dry_run else 'Removed'} {len(files)} Rust test binaries ({size / 2**30:.2f} GiB)")
