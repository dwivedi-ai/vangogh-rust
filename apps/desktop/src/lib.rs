//! The shell has exactly one trusted navigation origin. Parse before checking
//! the host to reject lookalikes, user-info tricks and unrelated local ports.
use url::Url;

pub const EDITOR: &str = "http://127.0.0.1:7410/";

pub fn editor_navigation(url: &Url) -> bool {
    url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && url.port() == Some(7410)
        && url.username().is_empty()
        && url.password().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_routes_keep_the_same_origin() {
        let home = Url::parse(EDITOR).unwrap();
        for path in ["/", "/files/123?node=9%3A7", "/projects/brand#assets", "/settings/workspace"] {
            assert!(editor_navigation(&home.join(path).unwrap()));
        }
    }

    #[test]
    fn refuses_other_origins_and_protocols() {
        for target in [
            "https://127.0.0.1:7410/",
            "http://127.0.0.1/",
            "http://127.0.0.1:7411/",
            "http://localhost:7410/",
            "http://[::1]:7410/",
            "http://127.0.0.1.example.com:7410/",
            "http://127.0.0.1:7410@outside.example/",
            "http://user:pass@127.0.0.1:7410/",
            "https://example.com/?next=http://127.0.0.1:7410",
            "file:///tmp/test",
            "javascript:alert(1)",
            "data:text/html,example",
            "tauri://localhost/",
            "ipc://localhost/",
        ] {
            assert!(!editor_navigation(&Url::parse(target).unwrap()), "{target}");
        }
    }
}
