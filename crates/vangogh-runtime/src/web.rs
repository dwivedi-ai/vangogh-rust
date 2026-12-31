//! Host-visible web evidence shared by native tools and project research.
use sha2::{Digest, Sha256};
pub fn key(url: &str) -> [u8; 32] {
    Sha256::digest(url.trim().as_bytes()).into()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Search(u32),
    Page { confirmed: bool },
}

#[derive(Debug, Clone, PartialEq)]
pub struct WebActivity {
    pub action: Action,
    pub sources: Vec<([u8; 32], String)>,
}

fn source(raw: &str) -> Option<([u8; 32], String)> {
    if raw.len() > 4096 {
        return None;
    }
    Some((key(raw), source_url(raw)?))
}

impl WebActivity {
    pub fn search<'a>(queries: usize, urls: impl Iterator<Item = &'a str>) -> Self {
        Self {
            action: Action::Search(u32::try_from(queries.max(1)).unwrap_or(u32::MAX)),
            sources: urls.filter_map(source).take(128).collect(),
        }
    }

    pub fn page(url: Option<&str>, confirmed: bool) -> Self {
        Self { action: Action::Page { confirmed }, sources: url.and_then(source).into_iter().collect() }
    }

    pub fn summary(&self) -> String {
        match self.action {
            Action::Search(n) => {
                let label = if n == 1 { "Web search".into() } else { format!("{n} web searches") };
                match self.sources.len() {
                    0 => label,
                    1 => format!("{label} · 1 source"),
                    n => format!("{label} · {n} sources"),
                }
            }
            Action::Page { confirmed } => {
                let url = self.sources.first().map(|(_, u)| u.as_str()).unwrap_or("web page");
                if confirmed { format!("read {url}") } else { format!("Requested {url} · result unconfirmed") }
            }
        }
    }
}

pub fn source_url(raw: &str) -> Option<String> {
    let mut url = reqwest::Url::parse(raw.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    url.set_query(None);
    url.set_fragment(None);
    let _ = url.set_password(None);
    let _ = url.set_username("");
    Some(url.into())
}
