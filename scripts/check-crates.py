"""Check internal dependencies and integration test discovery without compiling."""

import json
import re
import subprocess
import tempfile
from pathlib import Path

# Allowed direct workspace dependencies. Tests may use fixtures from other layers.
FOUNDATION = {"geometry", "schema", "tokens", "layout"}
MODEL = FOUNDATION | {"doc"}
RULES = {
    "geometry": set(),
    "schema": {"geometry"},
    "layout": set(),
    "tokens": set(),
    "doc": FOUNDATION,
    "io": MODEL,
    "render": MODEL,
    "lint": MODEL,
    "codegen": MODEL,
    "commands": MODEL | {"render"},
    "capture": MODEL | {"render", "io"},
    "runtime": set(),
    "adapters": {"runtime"},
    "ai": MODEL | {"runtime", "render", "commands", "io", "lint", "codegen"},
    "versions": set(),
    "store": MODEL | {"io"},
    "layout-web": MODEL,
    "wasm": MODEL | {"render"},
}
# Entry points can compose libraries, but cannot depend on one another.
APPS = {"server", "cli", "mcp", "bench"}


def violations(packages):
    names = {p["name"]: p["name"].removeprefix("vangogh-") for p in packages}
    for package in packages:
        name = names[package["name"]]
        if name not in RULES and name not in APPS:
            yield f"Assign {name} a role in scripts/check-crates.py"
            continue
        allowed = RULES.get(name, set(RULES) - {"adapters"} if name not in {"server", "cli"} else RULES.keys())
        for dep in package["dependencies"]:
            target = names.get(dep["name"])
            if target and dep["kind"] != "dev" and target not in allowed:
                yield f"Unexpected workspace dependency {name} -> {target}"


def missing_tests(packages):
    # Cargo discovers tests/integration/main.rs, but silently skips unregistered siblings.
    for package in packages:
        root = Path(package["manifest_path"]).parent / "tests" / "integration"
        if not root.is_dir():
            continue
        entry = root / "main.rs"
        if not any("test" in t["kind"] and Path(t["src_path"]) == entry for t in package["targets"]):
            yield f"Cargo does not discover {entry}"
            continue
        declarations = set(entry.read_text().splitlines())
        for suite in root.glob("*.rs"):
            if suite != entry and f"mod {suite.stem};" not in declarations:
                yield f"Register {suite.name} in {entry}"
        for seeds in root.parent.glob("*.proptest-regressions"):
            if (root / f"{seeds.stem}.rs").is_file() and not seeds.with_suffix(".rs").exists():
                yield f"Move {seeds} to tests/proptest-regressions/{seeds.stem}.txt for the grouped suite"


ROOT = Path(__file__).resolve().parents[1]

# Cargo enforces the library boundary. Also check composition-only dependencies
# in application targets and native protocol dispatch in browser source.
NATIVE = re.compile(
    r"vangogh_adapters::|codex|claude|anthropic|chatgpt|openai|sonnet|haiku|gpt-[0-9]"
    r"|item/(?:commandExecution|permissions|tool|fileChange)/|mcpServer/elicitation"
    r"|app-server|x-claude-adapter|web_search_tool_result|web_fetch_tool_result"
    r"|\b(?:WebSearch|WebFetch|AskUserQuestion|MultiEdit|server_tool_use|(?-i:cache_control))\b"
    r"|native\.(?:fileChange|webSearch|commandExecution|collabAgentToolCall|Write|Edit|MultiEdit)",
    re.I,
)
# Agent-specific code belongs in the adapters, and in the composition roots that install them.
AGENT_CODE = (
    "crates/vangogh-adapters/",
    "apps/web/src/adapters/",
    "crates/vangogh-server/src/adapters/startup.rs",
    "crates/vangogh-cli/src/adapters.rs",
)
SOURCE = {".rs", ".ts", ".tsx", ".js", ".mjs", ".css"}
# `#[cfg(test)] mod name;`: the module's file and folder are test code.
TEST_MODULE = re.compile(r"^#\[cfg\(test\)\]\s*(?:#\[[^\]]*\]\s*)*mod (\w+);", re.M)


def test_modules(path, source):
    base = path.parent if path.name in {"lib.rs", "main.rs", "mod.rs"} else path.with_suffix("")
    for name in TEST_MODULE.findall(source):
        yield base / f"{name}.rs"
        yield base / name


def adapter_leaks(root=ROOT):
    sources = [*sorted((root / "crates").glob("*/src")), root / "apps/web/src", root / "apps/desktop/src"]
    files = [p for src in sources if src.is_dir() for p in sorted(src.rglob("*")) if p.suffix in SOURCE]
    tests = {m for p in files if p.suffix == ".rs" for m in test_modules(p, p.read_text())}
    for path in files:
        name = path.relative_to(root).as_posix()
        if name.startswith(AGENT_CODE) or any(t == path or t in path.parents for t in tests):
            continue
        if {"__tests__", "generated"} & set(path.parts) or path.stem.endswith((".test", ".spec")):
            continue
        source = path.read_text()
        if path.suffix == ".rs":
            # Remove only top-level test modules. Production items after a
            # test module are still checked, with original line numbers.
            source = re.sub(
                r"^#\[cfg\(test\)\]\s*mod \w+\s*\{.*?^\}",
                lambda m: "\n" * m.group().count("\n"),
                source, flags=re.M | re.S,
            )
        for number, line in enumerate(source.splitlines(), 1):
            if line.lstrip().startswith(("//", "/*", "*")):
                continue
            if match := NATIVE.search(line):
                yield f"{name}:{number} move {match[0]} into an agent adapter"


def check_the_check():
    """The boundary check finds a leak anywhere outside the adapters and their tests."""
    tree = {
        "crates/vangogh-server/src/ai/adapters/claude.rs": "pub fn start() { spawn(\"claude-adapter\") }\n",
        "crates/vangogh-server/src/sessions.rs": "#[cfg(test)]\nmod checks;\nmod plain;\n",
        "crates/vangogh-server/src/sessions/checks.rs": "const ID: &str = \"codex\";\n",
        "crates/vangogh-server/src/sessions/checks/more.rs": "const ID: &str = \"codex\";\n",
        "crates/vangogh-server/src/sessions/plain.rs": "const ID: &str = \"codex\";\n",
        "crates/vangogh-server/src/lib.rs": "pub fn f() {}\n#[cfg(test)]\nmod tests {\n    const A: &str = \"sonnet\";\n}\n",
        "crates/vangogh-server/src/adapters/startup.rs": "use vangogh_adapters::codex;\n",
        "crates/vangogh-adapters/src/lib.rs": "pub mod codex;\n",
        "apps/web/src/adapters/codex.ts": "export const id = 'codex';\n",
        "apps/web/src/components/Receipt.tsx": "const files = tool === 'native.fileChange';\n",
    }
    with tempfile.TemporaryDirectory() as scratch:
        root = Path(scratch)
        for name, text in tree.items():
            (root / name).parent.mkdir(parents=True, exist_ok=True)
            (root / name).write_text(text)
        found = {leak.split(":")[0] for leak in adapter_leaks(root)}
    expected = {
        "crates/vangogh-server/src/ai/adapters/claude.rs",
        "crates/vangogh-server/src/sessions/plain.rs",
        "apps/web/src/components/Receipt.tsx",
    }
    if found != expected:
        raise SystemExit(f"check-crates.py misses or invents leaks: found {sorted(found)}, expected {sorted(expected)}")


if __name__ == "__main__":
    metadata = subprocess.check_output(
        ["cargo", "metadata", "--locked", "--offline", "--no-deps", "--format-version=1"],
        cwd=Path(__file__).resolve().parents[1],
    )
    packages = json.loads(metadata)["packages"]
    check_the_check()
    problems = [*violations(packages), *missing_tests(packages), *adapter_leaks()]
    if problems:
        raise SystemExit("\n".join(problems))
    print(f"Checked {len(packages)} Rust workspace crates and the agent adapter boundary")
