"""Collect the notices of the normal Rust dependencies in the release archive.

Run from the repository root after building the native and WebAssembly targets.
The Cargo graph is authoritative. Include nested upstream notices, and retain
only one copy of identical text across platforms and crate versions.
"""
from collections import defaultdict
from hashlib import sha256
import json
from pathlib import Path
import re
from subprocess import check_output


def cargo(subcommand, *args):
    return check_output(["cargo", subcommand, "--locked", "--color", "never", *args], text=True)


host = next(line.split()[1] for line in check_output(["rustc", "-vV"], text=True).splitlines()
            if line.startswith("host:"))
targets = {
    host: ("-p", "vangogh-server", "-p", "vangogh-mcp", "--features", "vangogh-server/bundled-web"),
    "wasm32-unknown-emscripten": ("-p", "vangogh-wasm"),
    "wasm32-unknown-unknown": ("-p", "vangogh-layout-web"),
}
filters = [arg for target in targets for arg in ("--filter-platform", target)]
metadata = json.loads(cargo("metadata", "--format-version=1", *filters))
packages = {(p["name"], "v" + p["version"]): p for p in metadata["packages"]}
graph = defaultdict(list)
for target, args in targets.items():
    tree = cargo("tree", "--prefix", "none", "-e", "normal,no-proc-macro", "--target", target, *args)
    for key in {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}:
        if packages[key]["source"]:
            graph[key].append(target)

# Registry archives for these crates omit their repository-level license.
# Both files are exact copies of /LICENSE at the revision in .cargo_vcs_info.json.
upstream = {
    "b7f043e0b1e2a850e702245de811f01df1f6b0ff": "4b33ed5b329a3a79eb1243fd91373c68b0ae0b9df7503bfc50d0c5253adf1b9a",
    "7182ad8289596097235406b715fa04506443b4ad": "db7f7f8e7236a2d0b41b855b2501b7b913caebbcda6ce498637a304ad1706ce1",
}
notice_name = re.compile(r"^(?:unlicen[sc]e|licen[sc]e|copying|notices?|copyright)(?:$|[._-])", re.I)


def notices(package):
    root = Path(package["manifest_path"]).parent
    if package["name"] in {"skia-bindings", "skia-safe", "ts-rs"}:
        rev = json.loads((root / ".cargo_vcs_info.json").read_text())["git"]["sha1"]
        name = "ts-rs" if package["name"] == "ts-rs" else "rust-skia"
        raw = (Path(__file__).parent / "licenses" / (name + ".txt")).read_bytes()
        if sha256(raw).hexdigest() != upstream.get(rev):
            raise ValueError(f"Review {name}'s repository license at revision {rev} before packaging")
        yield package["repository"] + "/blob/" + rev + "/LICENSE", raw.decode()
    for path in sorted(root.rglob("*")):
        if not (notice_name.match(path.name) or path.parent.name == "LICENSE-THIRD-PARTY"
                or path.name in {"FTL.TXT", "README.ijg"}):
            continue
        if path.is_file() and path.resolve().is_relative_to(root):
            yield path.relative_to(root).as_posix(), path.read_text(encoding="utf-8")


print("vanGogh | Rust dependencies")
print("Cargo.lock SHA-256", sha256(Path("Cargo.lock").read_bytes()).hexdigest())
print("Normal dependencies of the server, MCP connector, browser renderer and layout engine.")
print("Build, test and proc-macro dependencies are excluded. Optional upstream notices are retained.")
print("Identical notices appear once with the list of crates that supplied them.\n")
texts = defaultdict(list)
for key in sorted(graph):
    package = packages[key]
    label = " ".join(key)
    entries = list(notices(package))
    if not entries or not package["license"]:
        raise ValueError("Review missing license information for " + label)
    print(label, package["license"], ", ".join(graph[key]), sep=" | ")
    for origin, body in entries:
        texts[body].append(label + " | " + origin)
for body, origins in texts.items():
    print("\n" + "=" * 72)
    print(*origins, sep="\n")
    print("-" * 72 + "\n")
    print(body, end="" if body.endswith("\n") else "\n")
