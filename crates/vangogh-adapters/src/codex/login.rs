//! Explicit, local Codex sign-in. The app-server owns the OAuth callback,
//! verifier and credential store. vanGogh only hands off its authorization URL.
use super::*;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const LOGIN_WINDOW: Duration = Duration::from_secs(300);

pub(super) struct Login {
    cancel: Option<oneshot::Sender<()>>,
    task: JoinHandle<Result<(), ProviderError>>,
}

impl Drop for Login {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Codex {
    pub async fn login_pending(&self) -> bool {
        // A completed task remains pending until catalog() consumes its result.
        // Never drop the login UI between those two observations.
        self.login.lock().await.is_some()
    }

    pub fn login_error(&self) -> Option<String> {
        self.login_error.lock().unwrap().clone()
    }

    pub async fn start_login(&self) -> Result<String, ProviderError> {
        let mut pending = self.login.lock().await;
        if pending.as_ref().is_some_and(|p| !p.task.is_finished()) {
            return Err(error("A Codex sign-in is already in progress. Finish or cancel it first."));
        }
        *pending = None;
        *self.login_error.lock().unwrap() = None;
        let (rpc, id, url) = tokio::time::timeout(Duration::from_secs(15), self.begin_login())
            .await
            .map_err(|_| error("Codex sign-in did not start in time."))??;
        *self.catalog.lock().await = None;
        let (cancel, cancelled) = oneshot::channel();
        let task = tokio::spawn(wait_for_login(rpc, id, cancelled));
        *pending = Some(Login { cancel: Some(cancel), task });
        Ok(url)
    }

    async fn begin_login(&self) -> Result<(Rpc, String, String), ProviderError> {
        let mut rpc = Rpc::probe(&Executable::find(&self.binary, None)?).await?;
        if rpc.account().await?.is_some() {
            return Err(error("Codex already has an account or a configured provider. Refresh its status."));
        }
        let start = rpc
            .call("account/login/start", json!({"type":"chatgpt"}))
            .await
            .map_err(|_| error("Could not start Codex sign-in. Check the native Codex login policy and try again."))?;
        let id =
            start["loginId"].as_str().filter(|id| !id.is_empty()).ok_or_else(|| error("missing Codex login id"))?;
        let url = start["authUrl"]
            .as_str()
            .filter(|url| start["type"] == "chatgpt" && valid_authorization_url(url))
            .ok_or_else(|| error("Codex did not supply a trusted OpenAI sign-in link. Update Codex and retry."))?;
        Ok((rpc, id.to_owned(), url.to_owned()))
    }

    pub async fn cancel_login(&self) -> Result<(), ProviderError> {
        let mut pending = self.login.lock().await;
        *self.login_error.lock().unwrap() = None;
        if let Some(mut login) = pending.take() {
            if let Some(cancel) = login.cancel.take() {
                let _ = cancel.send(());
            }
            (&mut login.task).await.map_err(error)??;
        }
        Ok(())
    }

    pub(super) async fn check_login(&self) -> Result<(), ProviderError> {
        let mut pending = self.login.lock().await;
        if pending.as_ref().is_some_and(|p| !p.task.is_finished()) {
            return Err(error("Waiting for Codex sign-in. Complete it in your browser or cancel in Settings → AI."));
        }
        if let Some(mut login) = pending.take()
            && !matches!((&mut login.task).await, Ok(Ok(())))
        {
            let why = "Codex sign-in failed or expired. Retry in Settings → AI.";
            *self.login_error.lock().unwrap() = Some(why.to_owned());
            return Err(error(why));
        }
        Ok(())
    }
}

fn valid_authorization_url(raw: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(raw) else { return false };
    if url.scheme() != "https"
        || url.host_str() != Some("auth.openai.com")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return false;
    }
    let mut redirects = url.query_pairs().filter(|(key, _)| key == "redirect_uri");
    let Some((_, value)) = redirects.next() else { return false };
    let Ok(callback) = reqwest::Url::parse(&value) else { return false };
    redirects.next().is_none()
        && callback.scheme() == "http"
        && callback.username().is_empty()
        && callback.password().is_none()
        && matches!(callback.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

async fn wait_for_login(mut rpc: Rpc, id: String, cancelled: oneshot::Receiver<()>) -> Result<(), ProviderError> {
    let completed = async {
        loop {
            let msg = match rpc.early.pop_front() {
                Some(msg) => msg,
                None => rpc.next_within(Some(LOGIN_WINDOW + Duration::from_secs(1))).await?,
            };
            if msg["method"] == "account/login/completed" && msg["params"]["loginId"] == id {
                return if msg["params"]["success"] == true {
                    Ok(())
                } else {
                    Err(error("Codex sign-in failed. Retry in Settings → AI."))
                };
            }
            if msg.get("id").is_some() {
                rpc.request(msg)?;
            }
        }
    };
    let expired = tokio::select! {
        result = completed => return result,
        _ = cancelled => false,
        _ = tokio::time::sleep(LOGIN_WINDOW) => true,
    };
    let cancel = rpc.call("account/login/cancel", json!({"loginId": id}));
    tokio::time::timeout(Duration::from_secs(2), cancel)
        .await
        .map_err(|_| error("Codex sign-in cancellation timed out"))??;
    if expired {
        return Err(error("Codex sign-in expired. Retry in Settings → AI."));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_only_allows_the_openai_site_and_local_callback() {
        let url =
            "https://auth.openai.com/oauth/authorize?redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback";
        assert!(valid_authorization_url(url));
        for changed in [
            url.replace("https:", "http:"),
            url.replace(".com", ".com.example"),
            url.replace("auth.", "example.net@auth."),
            url.replace("localhost", "remote.example"),
            format!("{url}&redirect_uri=https://example.net/"),
        ] {
            assert!(!valid_authorization_url(&changed));
        }
    }
}
