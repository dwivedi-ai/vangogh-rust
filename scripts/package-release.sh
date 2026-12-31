#!/usr/bin/env bash
# Called after build-release.sh has verified and compiled the editor.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${VANGOGH_WEB_DIST:?Build the editor with scripts/build-release.sh first}"
target=${CARGO_TARGET_DIR:-target}/release
release=${VANGOGH_RELEASE_DIR:-$target}
mkdir -p "$release"
staging=$(mktemp -d "$release/package.XXXXXXXX")
trap 'rm -rf "$staging"' EXIT
name="vangogh-$(rustc -vV | awk '/^host:/ {print $2}')"
out="$staging/$name"
adapter=tools/claude-adapter
mkdir -p "$out"/{scripts,licenses}
mkdir -p "$out/bin" "$out/tools/vangogh-lens" "$out/node_modules"
cp "$target/vangogh-server" "$out/bin/"
cp "$target/vangogh-mcp" LICENSE NOTICE "$out"
cp tools/vangogh-lens/lens.mjs "$out/tools/vangogh-lens/"
cp -R "$(realpath apps/web/node_modules/playwright-core)" "$out/node_modules/playwright-core"
cat > "$out/vangogh-server" <<'SH'
#!/bin/sh
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
export VANGOGH_LENS_DRIVER="${VANGOGH_LENS_DRIVER:-$root/tools/vangogh-lens/lens.mjs}"
exec "$root/bin/vangogh-server" "$@"
SH
chmod +x "$out/vangogh-server"
cp -R scripts/native-agent.mjs scripts/adapters "$out/scripts"
bash scripts/package-bridge.sh "$out/$adapter"
cp packages/ui/src/fonts/OFL-LICENSE.txt "$out/licenses/ui-fonts.txt"
cp crates/vangogh-render/fonts/OFL-LICENSE.txt "$out/licenses/renderer-fonts.txt"
cp "$VANGOGH_WEB_DIST/.vite/license.md" "$out/licenses/web.md"
python3 -I -B scripts/release-notices.py > "$out/licenses/rust.txt"
cp docs/local-release.md "$out/README.md"
cat > "$out/package.json" <<'JSON'
{"name":"vangogh","private":true,"scripts":{"native-agent":"node scripts/native-agent.mjs --mcp ./vangogh-mcp"}}
JSON
tar -C "$staging" -czf "$staging/$name.tar.gz" "$name"
(cd "$staging" && shasum -a 256 "$name.tar.gz" > "$name.tar.gz.sha256")
mv "$staging/$name.tar.gz" "$staging/$name.tar.gz.sha256" "$release/"
echo "Built $release/$name.tar.gz"
