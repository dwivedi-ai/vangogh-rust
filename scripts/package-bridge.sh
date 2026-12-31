#!/usr/bin/env bash
# Create an isolated, relocatable Claude bridge. Only the release builder
# needs uv, zstd and access to the verified Python distribution and wheels.
set -euo pipefail
cd "$(dirname "$0")/.."
dest=${1:?expected a fresh adapter destination}
host=$(rustc -vV | awk '/^host:/ {print $2}')
release=20261211
name="cpython-3.14.11+$release-$host-pgo+lto-full.tar.zst"
case "$host" in
  x86_64-unknown-linux-gnu) digest=7a2881c52b5e32cdf73351a6ae1b3ff582df06ad247aba712bb01604c96ae37f ;;
  aarch64-unknown-linux-gnu) digest=b3ef66d04de423f7d220ce347ade0a7b7fb87bb0b3a558df17c6e08ac5dcab72 ;;
  x86_64-apple-darwin) digest=ed1dc0d52ffa86d952ad58bf42b266b45d79808da6e21c3857b26c212ac7fcfe ;;
  aarch64-apple-darwin) digest=c88fd7744ea4bed98844996d84e43656545c247fe708ee040fdc57e93acff07e ;;
  *) echo "No verified bridge runtime for $host" >&2; exit 1 ;;
esac

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
archive=${VANGOGH_PYTHON_ARCHIVE:-"$tmp/$name"}
if [[ -z ${VANGOGH_PYTHON_ARCHIVE:-} ]]; then
  curl --fail --location --silent --show-error --retry 3 --max-time 300 \
    "https://github.com/astral-sh/python-build-standalone/releases/download/$release/$name" -o "$archive"
fi
[[ $(shasum -a 256 < "$archive" | awk '{print $1}') == "$digest" ]] || {
  echo "Unexpected SHA-256 for $name" >&2
  exit 1
}
# Include all upstream notices. Omit build tools, tests and the package
# manager. A fresh install must never contain a developer's environment.
zstd -dc "$archive" | tar -xf - -C "$tmp" --exclude='*/site-packages/*' --exclude='*/test' \
  --exclude='*/ensurepip' --exclude='*/idlelib' --exclude='*/tkinter' --exclude='*/turtledemo' \
  --exclude='*.a' --exclude='*/_tkinter.*' --exclude='*/__pycache__' python/licenses python/install/bin/python3.14 \
  python/install/lib/python3.14
src=tools/claude-adapter
mkdir "$dest"
cp "$src"/{README.md,LICENSE,pyproject.toml,uv.lock,VENDORED.md} "$dest"
mv "$tmp/python/licenses" "$dest/python-licenses"
runtime="$dest/runtime"
mv "$tmp/python/install" "$runtime"
ln -s python3.14 "$runtime/bin/python3"
if [[ $host == *-linux-gnu ]]; then
  strip --strip-debug "$runtime/bin/python3.14" "$runtime"/lib/python3.14/lib-dynload/*.so
fi
py="$runtime/bin/python3"
site="$runtime/lib/python3.14/site-packages"
uv export --locked --project "$src" --no-dev --no-emit-project --no-header > "$tmp/requirements.txt"
uv pip install --python "$py" --target "$site" --link-mode copy --no-deps --only-binary :all: \
  --require-hashes -r "$tmp/requirements.txt"
# Wheel console scripts embed the build interpreter's absolute path.
if [[ -d $site/bin ]]; then mv "$site/bin" "$tmp/entrypoints"; fi
mkdir "$site/claude_adapter"
cp "$src"/src/claude_adapter/*.py "$site/claude_adapter/"
"$py" -I -B -c 'import claude_adapter.cli, claude_adapter.managed_index, claude_adapter.server, uvicorn'
"$py" -I -B -m claude_adapter.cli serve --help >/dev/null
