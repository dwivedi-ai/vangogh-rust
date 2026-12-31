# vanGogh desktop preview

This optional Tauri 2 window uses the editor already served at
[http://127.0.0.1:7410](http://127.0.0.1:7410). It has an independent Cargo workspace
and lockfile. The main release build and the browser editor work without this package.

## Run

1. Start the [packaged local server](../../docs/local-release.md) on its default port.
   For a first trial, use an empty workspace. Confirm the loopback URL shows the editor
   in a browser. Only use a trusted server at this address.
2. With Rust 1.94 or later and the [Tauri platform prerequisites](https://v2.tauri.app/start/prerequisites/)
   installed, run the following from this directory.

   ```sh
   cargo run --locked
   ```

Linux needs GTK 3 and WebKitGTK 4.1 development libraries, a C toolchain, pkg-config
and the native dependencies listed by Tauri. Windows needs MSVC build tools and WebView2.
macOS uses Xcode command line tools and the system WebKit. The editor needs WebGL 2.

The shell starts no server and manages no project files or credentials. If the server is
unavailable, start it first and relaunch the window. Closing this window leaves the server
running. Use the server terminal to stop it after confirming edits were saved.

## Boundaries

The window only navigates to the fixed HTTP origin. New windows are denied, including
links intended for another local tab. Use the browser for those flows. There are no native
commands, plugins or capability grants. The editor retains its existing HTTP and WebSocket
API. The navigation check does not filter subresource requests or constrain the server's
agent tools. The window icons are exports of the [editor mark](../web/src/assets/vangogh-mark.svg).

## Verify

The navigation tests can run without the native webview libraries.

```sh
cargo metadata --locked --format-version 1 --no-deps
cargo test --locked --no-default-features --lib
cargo fmt --all --check
```

On each target OS, also launch the window against a disposable workspace. Check that
canvas rendering, local navigation, image drop, save and reopen work. Verify that links
to external origins and popup attempts cannot open another page. Native webview behavior,
OS packaging and signing remain unverified.
