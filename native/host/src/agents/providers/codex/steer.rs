//! One actor, one child generation, one active provider turn. The actor owns
//! durable posting. This lane never retries, restarts or advances the queue.
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const ACK_TIMEOUT: Duration = Duration::from_secs(15);
pub const UNKNOWN: &str = "Codex delivery is unconfirmed. Check the reply before resending.";
pub const INACTIVE: &str = "Not sent. The original Codex turn is no longer available.";
pub const CHANGED: &str = "Not sent. The thread settings have changed.";
pub const BUSY: &str = "Not sent. A previous request is still awaiting confirmation.";
pub const UNSENT: &str = "Not sent. Codex was unable to receive it.";
const UNSUPPORTED: &str =
    "Not sent. This Codex server does not support steering. Send it after the current turn ends.";

#[derive(Default)]
pub struct Lane {
    generation: String,
    thread: String,
    turn: String,
    sequence: u64,
    outstanding: Option<(String, Instant)>,
    unsupported: bool,
}

impl Lane {
    pub(super) fn unused(&self) -> bool {
        self.sequence == 0 && !self.unsupported && self.outstanding.is_none()
    }
    pub fn owns_session(&self, session: &str) -> bool {
        !self.turn.is_empty() && self.thread == session
    }

    pub(super) fn activate(&mut self, generation: &str, thread: &str, turn: &str) {
        self.generation = generation.to_owned();
        self.thread = thread.to_owned();
        self.turn = turn.to_owned();
    }

    pub fn request(
        &mut self,
        generation: &str,
        text: &str,
        images: &[String],
        now: Instant,
    ) -> Result<String, &'static str> {
        if generation.is_empty()
            || generation != self.generation
            || self.turn.is_empty()
            || self.thread.is_empty()
        {
            return Err(INACTIVE);
        }
        if self.unsupported {
            return Err(UNSUPPORTED);
        }
        if self.outstanding.is_some() {
            return Err(BUSY);
        }
        if text.trim().is_empty() && images.is_empty() {
            return Err(UNSENT);
        }
        self.sequence += 1;
        let id = format!("steer-{}-{}", self.generation, self.sequence);
        let mut input: Vec<Value> = images
            .iter()
            .map(|path| json!({"type":"localImage","path":path}))
            .collect();
        if !text.trim().is_empty() {
            input.push(json!({"type":"text","text":text}));
        }
        let line = json!({"id":id, "method":"turn/steer","params":{
            "threadId":self.thread, "expectedTurnId":self.turn, "clientUserMessageId":id, "input":input
        }})
        .to_string();
        self.outstanding = Some((id, now + ACK_TIMEOUT));
        Ok(line)
    }

    pub fn unsent(&mut self) {
        self.outstanding = None;
    }

    pub(super) fn reply(&mut self, line: &Value, now: Instant) -> Option<Value> {
        let (id, deadline) = self.outstanding.as_ref()?;
        if line.get("method").is_some() || line["id"].as_str() != Some(id.as_str()) {
            return None;
        }
        let late = now >= *deadline;
        self.outstanding = None;
        let message = if late || (line.get("result").is_some() && line.get("error").is_some()) {
            UNKNOWN
        } else if let Some(error) = line.get("error") {
            // A failure inside the server can occur after it accepted input.
            // Only intact request-level refusals are safe to call unsent.
            match (error["code"].as_i64(), error["message"].as_str()) {
                (Some(-32601), Some(_)) => {
                    self.unsupported = true;
                    UNSUPPORTED
                }
                (Some(-32600 | -32602), Some(_)) => "Codex rejected the follow-up. It was not retried.",
                _ => UNKNOWN,
            }
        } else if line["result"]["turnId"] == self.turn {
            return Some(status(true, "Codex accepted this message in the running turn."));
        } else {
            UNKNOWN
        };
        Some(status(false, message))
    }

    pub fn overdue(&mut self, now: Instant) -> Option<Value> {
        if self.outstanding.as_ref().is_some_and(|(_, end)| *end <= now) {
            self.outstanding = None;
            return Some(status(false, UNKNOWN));
        }
        None
    }

    pub fn close(&mut self) -> Option<Value> {
        self.turn.clear();
        self.outstanding.take().map(|_| status(false, UNKNOWN))
    }
}

pub fn status(ok: bool, summary: &str) -> Value {
    json!({"type":"bp.steer","ok":ok,"summary":summary})
}
