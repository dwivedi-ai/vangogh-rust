//! Requests must come from this machine.
//! - the `Host` header must name a loopback host (`localhost`, `127.x.x.x`, `[::1]`): a DNS
//!   rebinding attack reaches the server under the attacker's host name;
//! - browser writes, WebSocket upgrades and private agent questions must come from the
//!   editor's own host and port. The Vite proxy preserves both. Native clients omit Origin.

use axum::extract::Request;
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

/// Check a Host header, including optional ports and bracketed IPv6 literals.
pub fn is_loopback_host(h: &str) -> bool {
    let h = h.trim();
    let host = match h.rsplit_once(':') {
        Some((host, port)) if port.parse::<u16>().is_ok() && port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => h,
    };
    if let Some(ip) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        return ip.parse::<std::net::Ipv6Addr>().is_ok_and(|ip| ip.is_loopback());
    }
    let host = host.to_ascii_lowercase();
    host == "localhost"
        || host.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| ip.is_loopback())
        || (host.ends_with(".localhost")
            && host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_')))
}

/// `http(s)://host[:port]` → `host[:port]`, to compare with the Host header (`null` and other
/// schemes have none).
fn origin_authority(origin: &str) -> Option<&str> {
    origin.strip_prefix("http://").or_else(|| origin.strip_prefix("https://")).map(|s| s.trim_end_matches('/'))
}

fn forbidden(message: &str) -> Response {
    let body = serde_json::json!({ "error": { "code": "forbidden", "message": message } });
    (StatusCode::FORBIDDEN, axum::Json(body)).into_response()
}

fn check_source(method: &Method, headers: &HeaderMap, path: &str) -> Result<(), &'static str> {
    if headers.get(header::HOST).is_some_and(|h| !h.to_str().is_ok_and(is_loopback_host)) {
        return Err("this server only answers requests addressed to localhost");
    }
    let upgrade =
        headers.get(header::UPGRADE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    let changes = !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS);
    if (changes || upgrade || path.ends_with("/requests"))
        && let Some(origin) = headers.get(header::ORIGIN)
    {
        let host = headers.get(header::HOST).and_then(|h| h.to_str().ok());
        let origin = origin.to_str().ok().and_then(origin_authority);
        if !host.zip(origin).is_some_and(|(h, o)| h.eq_ignore_ascii_case(o)) {
            return Err("use this vanGogh window for changes and agent questions");
        }
    }
    Ok(())
}

pub async fn local_only(req: Request, next: Next) -> Response {
    match check_source(req.method(), req.headers(), req.uri().path()) {
        Ok(()) => next.run(req).await,
        Err(m) => {
            tracing::warn!(method = %req.method(), path = %req.uri().path(), "refused: {m}");
            forbidden(m)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn h(pairs: &[(header::HeaderName, &str)]) -> HeaderMap {
        let mut m = HeaderMap::new();
        for (k, v) in pairs {
            m.insert(k.clone(), HeaderValue::from_str(v).unwrap());
        }
        m
    }

    #[test]
    fn hosts_and_origins() {
        for ok in ["localhost:7410", "127.0.0.1:7410", "[::1]:7410", "127.1.2.3", "app.localhost:5173", "LOCALHOST"] {
            assert!(is_loopback_host(ok), "{ok}");
        }
        for bad in [
            "attacker.example:7410",
            "192.168.1.5:7410",
            "localhost.attacker.example",
            "",
            "[::2]:1",
            "[::1].example",
            "[::1",
            "localhost:99999",
        ] {
            assert!(!is_loopback_host(bad), "{bad}");
        }
        assert_eq!(origin_authority("http://localhost:5173"), Some("localhost:5173"));
        assert_eq!(origin_authority("http://127.0.0.1:5180/"), Some("127.0.0.1:5180"));
        assert_eq!(origin_authority("https://evil.example"), Some("evil.example"));
        assert_eq!(origin_authority("null"), None);
        assert_eq!(origin_authority("file://localhost"), None);
        // A path stays in the authority, so it never matches a Host header.
        assert_eq!(origin_authority("https://evil.example/path.localhost"), Some("evil.example/path.localhost"));
    }

    #[test]
    fn rebinding_and_cross_site_requests_are_refused() {
        let get = Method::GET;
        let post = Method::POST;
        let check = |method: &Method, headers: &HeaderMap| check_source(method, headers, "/api/projects");
        assert!(check(&get, &h(&[(header::HOST, "localhost:7410")])).is_ok());
        assert!(check(&get, &h(&[])).is_ok(), "no Host (in-process tests) is fine");
        assert!(check(&get, &h(&[(header::HOST, "attacker.example:7410")])).is_err());
        // Cross-site writes and sockets.
        assert!(
            check(&post, &h(&[(header::HOST, "localhost:7410"), (header::ORIGIN, "https://evil.example")])).is_err()
        );
        assert!(
            check(
                &get,
                &h(&[
                    (header::HOST, "localhost:7410"),
                    (header::ORIGIN, "https://evil.example"),
                    (header::UPGRADE, "websocket")
                ])
            )
            .is_err()
        );
        // The web app (direct or through the Vite proxy) and tools without an Origin.
        assert!(
            check(&post, &h(&[(header::HOST, "localhost:5173"), (header::ORIGIN, "http://localhost:5173")])).is_ok()
        );
        assert!(check(&post, &h(&[(header::HOST, "127.0.0.1:7410")])).is_ok());
        // A cross-site GET (no CORS read access anyway) isn't blocked by origin.
        assert!(check(&get, &h(&[(header::HOST, "localhost:7410"), (header::ORIGIN, "https://evil.example")])).is_ok());
    }
}
