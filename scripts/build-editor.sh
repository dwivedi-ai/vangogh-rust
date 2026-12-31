# Source launches can reuse complete builds. Distribution always rebuilds
# Vite and checks the bundle budgets.
editor_inputs_changed() {
  local output=$1 changed
  shift
  [[ -f $output ]] || return 0
  # Directory timestamps also catch removals and renames.
  changed=$(find "$@" -newer "$output" -print) || return 0
  [[ -n $changed ]]
}

# Keep the current module usable until both new files are present. Rename
# individual files on the same filesystem instead of truncating live outputs.
publish_engine() {
  local output=$1 staging=$2 file
  shift 2
  for file in "$@"; do
    if [[ ! -s "$staging/$file" || -L "$staging/$file" || -d "$output/$file" ]]; then
      echo "Cannot publish $output/$file" >&2
      return 1
    fi
  done
  for file in "$@"; do mv "$staging/$file" "$output/$file"; done
}

build_editor() {
  local mode=$1 public=apps/web/public
  export VANGOGH_WEB_DIST="$PWD/target/web-$mode"
  if [[ -L $VANGOGH_WEB_DIST ]]; then
    echo "Cannot build the editor in a linked output directory: $VANGOGH_WEB_DIST" >&2
    return 1
  fi
  if [[ ${2:-} != --reuse-engines ]]; then
    local common=(Cargo.toml Cargo.lock rust-toolchain.toml .cargo/config.toml
      crates/vangogh-{geometry,schema,tokens,layout,doc}/{Cargo.toml,src})
    if [[ $mode == release || ! -s $public/layout/vangogh_layout.js || ! -s $public/layout/vangogh_layout_bg.wasm ]] ||
        editor_inputs_changed "$public/layout/vangogh_layout_bg.wasm" "${common[@]}" \
          crates/vangogh-layout-web/{Cargo.toml,src} scripts/build-layout-wasm.sh; then
      pnpm build:layout
    fi
    if [[ $mode == release || ! -s $public/engine/vangogh-engine.js || ! -s $public/engine/vangogh_engine.wasm ]] ||
        editor_inputs_changed "$public/engine/vangogh_engine.wasm" "${common[@]}" \
          crates/vangogh-{render,wasm}/{Cargo.toml,src} crates/vangogh-render/fonts \
          crates/vangogh-wasm/build.rs scripts/build-wasm.sh; then
      pnpm build:wasm
    fi
  fi
  if [[ $mode == release ]] || editor_inputs_changed "$VANGOGH_WEB_DIST/.built" \
      "$VANGOGH_WEB_DIST" scripts/build-editor.sh pnpm-lock.yaml pnpm-workspace.yaml \
      apps/web/{index.html,package.json,public,scripts,src,vite.config.ts} packages/{ui,engine}/{package.json,src}; then
    pnpm --filter @vangogh/web exec vite build --outDir "$VANGOGH_WEB_DIST" --emptyOutDir
    touch "$VANGOGH_WEB_DIST/.built"
  fi
}
