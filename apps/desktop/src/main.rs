use tauri::{WebviewUrl, WebviewWindowBuilder, webview::NewWindowResponse};
use vangogh_desktop::{EDITOR, editor_navigation};

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let editor = EDITOR.parse()?;
            WebviewWindowBuilder::new(app, "editor", WebviewUrl::External(editor))
                .title("vanGogh")
                .inner_size(1280.0, 840.0)
                .disable_drag_drop_handler()
                .on_navigation(editor_navigation)
                .on_new_window(|_, _| NewWindowResponse::Deny)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("could not launch the vanGogh desktop window");
}
