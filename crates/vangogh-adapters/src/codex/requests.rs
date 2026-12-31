//! One channel per private app-server. Browser IDs are single use, even if
//! two processes use the same JSON-RPC id or the CLI reuses one later.
use super::*;
use std::sync::Arc;
use tokio::sync::mpsc::{self, Receiver, Sender};

const MAX_PENDING: usize = 128;

struct Pending {
    tag: String,
    // None hides an answered question until its reply leaves the queue.
    request: Option<Value>,
    bytes: usize,
    rpc_id: Value,
    tx: Sender<(String, Value)>,
}

#[derive(Default, Clone)]
pub(super) struct Inbox(Arc<Mutex<BTreeMap<String, Pending>>>);

impl Inbox {
    pub fn list(&self, tag: &str) -> Vec<Value> {
        self.0.lock().unwrap().values().filter(|p| p.tag == tag).filter_map(|p| p.request.clone()).collect()
    }

    pub fn reply(&self, tag: &str, id: &str, result: Value) -> bool {
        let mut all = self.0.lock().unwrap();
        let Some(p) = all.get_mut(id).filter(|p| p.tag == tag && p.request.is_some()) else {
            return false;
        };
        if p.tx.try_send((id.to_owned(), result)).is_err() {
            return false;
        }
        p.request = None;
        true
    }
}

pub(super) struct Callbacks {
    inbox: Inbox,
    tag: String,
    tx: Sender<(String, Value)>,
    rx: Receiver<(String, Value)>,
    changes: HashMap<(String, String), (Value, usize)>,
}

impl Callbacks {
    pub fn new(inbox: Inbox, tag: &str) -> Self {
        let (tx, rx) = mpsc::channel(MAX_PENDING);
        Self { inbox, tag: tag.into(), tx, rx, changes: HashMap::new() }
    }

    // Observe patches as they arrive. A request can precede the turn/start
    // acknowledgement, when events are still queued for the draft driver.
    pub fn observe_patch(&mut self, msg: &Value, bytes: usize) -> Result<(), ProviderError> {
        let p = &msg["params"];
        let item = if p["item"].is_null() { p } else { &p["item"] };
        let Some(id) = item["id"].as_str().or_else(|| item["itemId"].as_str()) else { return Ok(()) };
        let key = (p["threadId"].as_str().unwrap_or_default().to_owned(), id.to_owned());
        match msg["method"].as_str() {
            Some("item/started" | "item/fileChange/patchUpdated") if item["changes"].is_array() => {
                self.changes.remove(&key);
                if self.changes.len() >= MAX_PENDING {
                    return Err(error("too many concurrent Codex file changes"));
                }
                if self.changes.values().map(|(_, n)| n).sum::<usize>() + bytes > rpc::MAX_EVENT {
                    return Err(error("Concurrent Codex file changes exceeded 64 MiB."));
                }
                self.changes.insert(key, (item["changes"].clone(), bytes));
            }
            Some("item/completed") => {
                self.changes.remove(&key);
            }
            _ => {}
        }
        Ok(())
    }

    pub fn has_pending(&self) -> bool {
        self.inbox.0.lock().unwrap().values().any(|p| p.tx.same_channel(&self.tx))
    }

    pub fn queue(&self, mut msg: Value, mut bytes: usize) -> Result<(), ProviderError> {
        let id = ulid::Ulid::generate().to_string();
        let rpc_id = msg["id"].take();
        msg["id"] = json!(id);
        if msg["method"] == "item/fileChange/requestApproval"
            && msg["params"]["changes"].is_null()
            && let Some(item) = msg["params"]["itemId"].as_str()
            && let Some((changes, patch_bytes)) =
                self.changes.get(&(msg["params"]["threadId"].as_str().unwrap_or_default().to_owned(), item.to_owned()))
        {
            bytes += patch_bytes;
            msg["params"]["changes"] = changes.clone();
        }
        let mut all = self.inbox.0.lock().unwrap();
        let pending = all.values().filter(|p| p.tx.same_channel(&self.tx));
        if pending.clone().any(|p| p.rpc_id == rpc_id) {
            return Err(error("Codex reused a pending request id"));
        }
        // Reserve channel capacity for each outstanding question. A reply
        // must always have room even while a dynamic tool is in progress.
        if pending.clone().filter(|p| p.request.is_some()).count() >= self.tx.capacity() {
            return Err(error("too many concurrent Codex questions"));
        }
        if pending.map(|p| p.bytes).sum::<usize>() + bytes > rpc::MAX_EVENT {
            return Err(error("Pending Codex questions and their patches exceeded 64 MiB."));
        }
        all.insert(id, Pending { tag: self.tag.clone(), request: Some(msg), bytes, rpc_id, tx: self.tx.clone() });
        Ok(())
    }

    /// A question can be withdrawn while waiting for a design tool. Never
    /// send its queued answer to another request that reuses the native ID.
    pub async fn next_reply(&mut self) -> Option<Value> {
        while let Some((id, result)) = self.rx.recv().await {
            if let Some(p) = self.inbox.0.lock().unwrap().remove(&id) {
                return Some(json!({"id":p.rpc_id,"result":result}));
            }
        }
        None
    }

    pub fn resolved(&self, id: &Value) {
        self.inbox.0.lock().unwrap().retain(|_, p| !p.tx.same_channel(&self.tx) || p.rpc_id != *id);
    }
}
impl Drop for Callbacks {
    fn drop(&mut self) {
        self.inbox.0.lock().unwrap().retain(|_, p| !p.tx.same_channel(&self.tx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn withdrawal_and_replies_are_private_even_for_reused_protocol_ids() {
        let inbox = Inbox::default();
        let a = Callbacks::new(inbox.clone(), "a");
        let mut b = Callbacks::new(inbox.clone(), "b");
        let unknown = json!({"id":7, "method":"future/confirm", "params":{"operation":"sample"}});
        a.queue(unknown.clone(), 128).unwrap();
        b.queue(unknown.clone(), 128).unwrap();
        let request = inbox.list("b").remove(0);
        assert_eq!(request["params"], unknown["params"]);
        let id = request["id"].as_str().unwrap();
        assert!(!inbox.reply("a", id, json!(false)));
        a.resolved(&json!(7));
        assert!(inbox.list("a").is_empty());
        let answer = json!({"accepted":false});
        assert!(inbox.reply("b", id, answer.clone()));
        assert!(!inbox.reply("b", id, answer.clone()));
        assert_eq!(b.next_reply().await.unwrap(), json!({"id":7,"result":answer}));
        b.queue(unknown, 128).unwrap();
        assert_ne!(inbox.list("b")[0]["id"], id);
        drop(b);
        assert!(inbox.list("b").is_empty());
    }

    #[tokio::test]
    async fn a_withdrawn_command_cannot_authorize_the_next_one() {
        let inbox = Inbox::default();
        let mut c = Callbacks::new(inbox.clone(), "run");
        let cmd = json!({"id":7, "method":"item/commandExecution/requestApproval"});
        c.queue(cmd.clone(), 256).unwrap();
        let id = inbox.list("run")[0]["id"].as_str().unwrap().to_owned();
        assert!(inbox.reply("run", &id, json!({"decision":"accept"})));
        assert!(inbox.list("run").is_empty());
        c.resolved(&json!(7));
        c.queue(cmd, 256).unwrap();
        let new_id = inbox.list("run")[0]["id"].as_str().unwrap().to_owned();
        assert_ne!(id, new_id);
        assert!(inbox.reply("run", &new_id, json!({"decision":"decline"})));
        assert_eq!(c.next_reply().await, Some(json!({"id":7,"result":{"decision":"decline"}})));
        assert!(!c.has_pending() && c.rx.is_empty());
    }

    #[test]
    fn callback_memory_budgets_are_per_connection_and_released() {
        let inbox = Inbox::default();
        let mut c = Callbacks::new(inbox.clone(), "run");
        let other = Callbacks::new(inbox, "other");
        let patch = |id| json!({"method":"item/fileChange/patchUpdated","params":{"itemId":id,"changes":[]}});
        c.observe_patch(&patch("a"), rpc::MAX_EVENT).unwrap();
        assert!(c.observe_patch(&patch("b"), 1).is_err());
        c.observe_patch(&patch("a"), 512).unwrap();
        c.observe_patch(&patch("b"), 512).unwrap();
        let question = json!({"id":1,"method":"item/fileChange/requestApproval","params":{"itemId":"a"}});
        c.queue(question, rpc::MAX_EVENT - 512).unwrap();
        let next = json!({"id":2,"method":"item/tool/requestUserInput"});
        assert!(c.queue(next.clone(), 128).is_err());
        other.queue(next.clone(), 128).unwrap();
        c.resolved(&json!(1));
        c.queue(next, 128).unwrap();
    }
}
