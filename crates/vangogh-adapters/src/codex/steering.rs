//! A steering request belongs to the active native turn, never to the
//! next prompt. The same reader handles its acknowledgement, tool requests
//! and approvals. A lost acknowledgement must not trigger a resend.
use super::*;
use tokio::sync::{mpsc, oneshot};

pub const MAX_STEER_BYTES: usize = 16 * 1024;
const MAX_UPDATES: usize = 16;
const RUN_BYTES: usize = 64 * 1024;

type Reply = oneshot::Sender<Result<(), ProviderError>>;
pub(super) type Sender = mpsc::Sender<Submission>;

pub(super) struct Submission {
    text: String,
    reply: Reply,
}

struct Pending {
    seq: u64,
    turn: String,
    text: String,
    reply: Reply,
}

#[derive(Default)]
pub(super) struct Steering {
    receiver: Option<mpsc::Receiver<Submission>>,
    pending: Option<Pending>,
    count: usize,
    bytes: usize,
}

fn inactive() -> ProviderError {
    error("Codex is not accepting input right now. Wait for an active turn and try again.")
}

fn busy() -> ProviderError {
    error("A previous update to Codex is still pending.")
}

fn uncertain() -> ProviderError {
    error("Codex did not confirm whether it received the update. Check the run before sending it again.")
}

impl Codex {
    pub async fn steer(&self, tag: &str, text: &str) -> Result<(), ProviderError> {
        if text.len() > MAX_STEER_BYTES || text.trim().is_empty() {
            return Err(error("Enter a nonempty Codex update of at most 16 KiB."));
        }
        let (reply, result) = oneshot::channel();
        {
            let runs = self.runs.lock().unwrap();
            let Some(Run::Active { steer: Some(tx), .. }) = runs.get(tag) else {
                return Err(inactive());
            };
            tx.try_send(Submission { text: text.into(), reply }).map_err(|e| match e {
                mpsc::error::TrySendError::Full(_) => busy(),
                mpsc::error::TrySendError::Closed(_) => inactive(),
            })?;
        }
        match tokio::time::timeout(Duration::from_secs(15), result).await {
            Ok(Ok(answer)) => answer,
            _ => Err(uncertain()),
        }
    }
}

impl Steering {
    pub(super) fn listen(&mut self) -> Sender {
        let (tx, rx) = mpsc::channel(1);
        self.receiver = Some(rx);
        tx
    }

    /// Stop taking input while the draft driver owns a dynamic tool call.
    /// An update already sent to the CLI can still be acknowledged later.
    pub(super) fn suspend(&mut self) {
        if let Some(mut rx) = self.receiver.take()
            && let Ok(input) = rx.try_recv()
        {
            let _ = input.reply.send(Err(inactive()));
        }
    }

    pub(super) async fn next(&mut self) -> Option<Submission> {
        match &mut self.receiver {
            Some(rx) => rx.recv().await,
            None => std::future::pending().await,
        }
    }

    pub(super) fn prepare(&mut self, input: Submission, active: Option<&Value>, seq: &mut u64) -> Option<Value> {
        if input.reply.is_closed() {
            return None;
        }
        if self.pending.is_some() {
            let _ = input.reply.send(Err(busy()));
            return None;
        }
        if self.count >= MAX_UPDATES || self.bytes + input.text.len() > RUN_BYTES {
            let _ = input.reply.send(Err(error(
                "This Codex turn has reached its update limit. Send the next message after it finishes.",
            )));
            return None;
        }
        let Some((thread, turn)) = active.and_then(|p| p["threadId"].as_str().zip(p["turnId"].as_str())) else {
            let _ = input.reply.send(Err(inactive()));
            return None;
        };
        *seq += 1;
        let msg = json!({"id": *seq, "method": "turn/steer", "params": {
            "threadId": thread, "expectedTurnId": turn,
            "input": [{"type": "text", "text": input.text}]
        }});
        self.pending = Some(Pending { seq: *seq, turn: turn.into(), text: input.text, reply: input.reply });
        Some(msg)
    }

    pub(super) fn resolve(&mut self, msg: &Value, notify: &mut (dyn FnMut(StreamEvent) + Send)) -> bool {
        let Some(pending) = &self.pending else { return false };
        // Server-originated requests have their own id namespace.
        if msg.get("method").is_some() || msg["id"] != pending.seq {
            return false;
        }
        let pending = self.pending.take().unwrap();
        let result = if let Some(err) = msg.get("error") {
            if err["code"] == -32601 {
                Err(error("This Codex version cannot accept input during a turn."))
            } else {
                Err(error("Codex declined the update. Check whether the turn is still active."))
            }
        } else if msg["result"]["turnId"] == pending.turn {
            self.count += 1;
            self.bytes += pending.text.len();
            // Record even if the client disconnected after submitting. The
            // native ACK, not the HTTP response, makes this part of the run.
            notify(StreamEvent::Steered(pending.text));
            Ok(())
        } else {
            Err(uncertain())
        };
        let _ = pending.reply.send(result);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn tool_handoff_rejects_unsent_input_and_cancel_releases_a_sent_update() {
        let mut steering = Steering::default();
        let tx = steering.listen();
        let (sent, unknown) = oneshot::channel();
        let active = json!({"threadId":"t","turnId":"a"});
        assert!(steering.prepare(Submission { text: "one".into(), reply: sent }, Some(&active), &mut 1).is_some());
        let (reply, queued) = oneshot::channel();
        assert!(tx.try_send(Submission { text: "two".into(), reply }).is_ok());
        steering.suspend();
        assert!(tx.is_closed());
        assert!(queued.await.unwrap().unwrap_err().to_string().contains("not accepting"));
        drop(steering);
        assert!(unknown.await.is_err());
    }

    #[tokio::test]
    async fn acknowledgements_survive_a_disconnected_sender_and_bound_the_run() {
        for (n, size) in [(MAX_UPDATES, 1), (RUN_BYTES / MAX_STEER_BYTES, MAX_STEER_BYTES)] {
            let mut steering = Steering::default();
            let active = json!({"threadId":"t", "turnId":"a"});
            let mut seq = 5;
            let mut events = vec![];
            for _ in 0..n {
                let (reply, result) = oneshot::channel();
                let update = Submission { text: "x".repeat(size), reply };
                let msg = steering.prepare(update, Some(&active), &mut seq).unwrap();
                drop(result);
                let ack = json!({"id": msg["id"],"result":{"turnId":"a"}});
                assert!(steering.resolve(&ack, &mut |e| events.push(e)));
                assert!(!steering.resolve(&ack, &mut |e| events.push(e)));
            }
            assert_eq!(events.len(), n);
            let (reply, result) = oneshot::channel();
            let update = Submission { text: "one more".into(), reply };
            assert!(steering.prepare(update, Some(&active), &mut seq).is_none());
            assert!(result.await.unwrap().unwrap_err().to_string().contains("update limit"));
        }
    }
}
