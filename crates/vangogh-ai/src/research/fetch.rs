//! Direct, anonymous research reads. Resolve and check each destination once,
//! including redirects, then connect to those addresses with the URL host
//! preserved for TLS and HTTP. No ambient proxy or credential forwarding.
use super::source_url;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

const MAX_PAGE_BYTES: usize = 3 * 1024 * 1024;
const MAX_PAGE_CHARS: usize = 20_000;

pub(super) fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            v.is_loopback()
                || v.is_private()
                || v.is_link_local()
                || v.is_multicast()
                || v.is_documentation()
                || matches!(
                    v.octets(),
                    [0 | 240..=255, ..] | [100, 64..=127, ..] | [192, 0, 0, _] | [192, 88, 99, _] | [198, 18 | 19, ..]
                )
        }
        IpAddr::V6(v) => {
            // Exclude mapped/translated IPv4, tunnel, non-global, benchmark
            // and documentation prefixes in IANA's special-purpose registry.
            let [a, b, ..] = v.segments();
            !(0x2000..=0x3fff).contains(&a)
                || matches!((a, b), (0x2001, 0..=0x1ff | 0xdb8) | (0x2002, _) | (0x3fff, 0..=0x0fff))
        }
    }
}

async fn destinations(url: &reqwest::Url) -> Result<Vec<SocketAddr>, String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err("only http and https pages can be fetched".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Research reads public pages without embedded credentials".into());
    }
    let host = url.host_str().ok_or("the URL has no host")?.trim_matches(['[', ']']);
    let port = url.port_or_known_default().unwrap_or(443);
    let addrs: Vec<_> =
        tokio::net::lookup_host((host, port)).await.map_err(|e| format!("could not resolve {host}: {e}"))?.collect();
    if addrs.is_empty() || addrs.iter().any(|addr| private(addr.ip())) {
        return Err(format!("{host} is not a public address. Research reads public pages only."));
    }
    Ok(addrs)
}

pub async fn fetch_page(url: &str) -> Result<String, String> {
    let url = reqwest::Url::parse(url).map_err(|_| "invalid_args: expected an HTTP or HTTPS URL")?;
    tokio::time::timeout(Duration::from_secs(20), fetch(url))
        .await
        .map_err(|_| "Research page timed out after 20 seconds".to_owned())?
}

async fn fetch(mut url: reqwest::Url) -> Result<String, String> {
    for _ in 0..5 {
        let addresses = destinations(&url).await?;
        let public = source_url(url.as_str()).ok_or("Invalid URL")?;
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .resolve_to_addrs(url.host_str().ok_or("Missing host")?, &addresses)
            .user_agent("vanGogh research (https://github.com/dwivedi-ai)")
            .build()
            .map_err(|e| e.without_url().to_string())?;
        let mut res = client
            .get(url.clone())
            .send()
            .await
            .map_err(|e| format!("could not fetch {public}: {}", e.without_url()))?;
        if res.status().is_redirection() {
            let to = res
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or("Missing redirect location")?;
            url = url.join(to).map_err(|_| format!("{public} redirects to an invalid URL"))?;
            continue;
        }
        if !res.status().is_success() {
            return Err(format!("{public} answered {}", res.status()));
        }
        let kind = res
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !(kind.is_empty() || kind.contains("html") || kind.starts_with("text/") || kind.contains("xml")) {
            return Err(format!("{public} is not a readable web page"));
        }
        let mut body = vec![];
        let mut truncated = false;
        while let Some(chunk) = res.chunk().await.map_err(|e| e.without_url().to_string())? {
            let remaining = MAX_PAGE_BYTES - body.len();
            body.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
            if chunk.len() > remaining {
                truncated = true;
                break;
            }
        }
        let raw = String::from_utf8_lossy(&body);
        let (title, text) = if kind.contains("html") || raw.trim_start().starts_with('<') {
            html_text(&raw)
        } else {
            (String::new(), raw.into_owned())
        };
        let mut chars = text.chars();
        let mut text: String = chars.by_ref().take(MAX_PAGE_CHARS).collect();
        if truncated || chars.next().is_some() {
            text.push_str("\n… (page truncated)");
        }
        let title = title.chars().take(500).collect::<String>().replace(['<', '>', '"', '\n', '\r'], " ");
        return Ok(format!("<page url=\"{public}\" title=\"{title}\">\n{}\n</page>", text.replace("</", "<\\/")));
    }
    Err("Too many redirects".into())
}

/// A page's title and readable text: scripts, styles and markup removed, blocks on their own lines.
pub fn html_text(html: &str) -> (String, String) {
    // Keep byte offsets aligned with the original Unicode text.
    let lower = html.to_ascii_lowercase();
    let title = lower
        .find("<title")
        .and_then(|i| lower[i..].find('>').map(|j| i + j + 1))
        .and_then(|start| lower[start..].find("</title>").map(|end| decode(html[start..start + end].trim())))
        .unwrap_or_default();
    let mut out = String::with_capacity(html.len() / 3);
    let mut i = 0;
    let bytes = html.as_bytes();
    while i < html.len() {
        if bytes[i] == b'<' {
            let close = match lower[i..].find('>') {
                Some(j) => i + j,
                None => break,
            };
            let tag: String =
                lower[i + 1..close].trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            // Skip what is never text.
            if ["script", "style", "noscript", "svg", "template", "head"].contains(&tag.as_str())
                && !lower[i + 1..].starts_with('/')
            {
                let end = format!("</{tag}");
                i = lower[close..].find(&end).map(|j| close + j).unwrap_or(html.len());
                i = lower[i..].find('>').map(|j| i + j + 1).unwrap_or(html.len());
                continue;
            }
            let block = [
                "p",
                "div",
                "br",
                "li",
                "ul",
                "ol",
                "h1",
                "h2",
                "h3",
                "h4",
                "h5",
                "h6",
                "tr",
                "section",
                "article",
                "header",
                "footer",
                "nav",
                "main",
                "aside",
                "blockquote",
                "pre",
                "table",
                "figure",
                "figcaption",
            ];
            if block.contains(&tag.as_str()) {
                out.push('\n');
            } else if tag == "td" || tag == "th" {
                out.push_str(" | ");
            }
            i = close + 1;
        } else {
            let next = html[i..].find('<').map(|j| i + j).unwrap_or(html.len());
            out.push_str(&decode(&html[i..next]));
            i = next;
        }
    }
    let text = out
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    (title, text)
}

fn decode(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.bytes().take(11).position(|b| b == b';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let ch = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            "mdash" => Some('—'),
            "ndash" => Some('–'),
            "hellip" => Some('…'),
            "rsquo" => Some('’'),
            "lsquo" => Some('‘'),
            "rdquo" => Some('”'),
            "ldquo" => Some('“'),
            e if e.starts_with("#x") || e.starts_with("#X") => {
                u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32)
            }
            e if e.starts_with('#') => e[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_title_and_attributes_do_not_shift_tag_offsets() {
        let html = "İ<title>İzmir &amp; Łódź</title><script>İ</script><p>💳</p>";
        assert_eq!(html_text(html).0, "İzmir & Łódź");
        assert!(html_text(html).1.ends_with('💳'));
        assert_eq!(decode(&"&".repeat(10_000)), "&".repeat(10_000));
    }

    #[tokio::test]
    async fn local_and_reserved_destinations_and_auth_are_rejected_without_logging_secrets() {
        for host in ["198.19.0.8", "240.1.0.1", "[2002:0a00:1::]", "[2001:db8::1]", "[64:ff9b::7f00:1]"] {
            let result = fetch_page(&format!("https://{host}/?token=secret")).await.unwrap_err();
            assert!(result.contains("public") && !result.contains("secret"), "{result}");
        }
        let error = fetch_page("https://user:secret@example.org/").await.unwrap_err();
        assert!(error.contains("credentials") && !error.contains("secret"));
    }
}
