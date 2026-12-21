//! Signalling stays on the authenticated RPC channel. Media stops automatically
//! if the viewer disappears or switches back to snapshots.
use super::Controller;
use crate::hub::Hub;
use bp_media::{Peer, Profile};
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};

const EXPIRY: Duration = Duration::from_secs(4);
const LIMIT: usize = 8;
type State = Mutex<Option<(Instant, Profile)>>;

struct Lease {
    client: Controller,
    id: String,
    state: Weak<State>,
    source: (Option<String>, Option<String>),
}

#[derive(Default)]
pub(super) struct Streams(Mutex<Vec<Lease>>);

impl Streams {
    fn signal_state(
        &self,
        client: &Controller,
        id: &str,
        op: &str,
        profile: Profile,
        source: (Option<&str>, Option<&str>),
    ) -> Result<Option<Arc<State>>, String> {
        let mut leases = self.0.lock().unwrap();
        leases.retain(|l| l.state.strong_count() > 0);
        let current = leases
            .iter()
            .find(|l| l.client == *client && l.id == id)
            .filter(|l| op != "renew" || (l.source.0.as_deref(), l.source.1.as_deref()) == source)
            .and_then(|l| l.state.upgrade());
        let fresh = Some((Instant::now(), profile));
        match op {
            "offer" if current.is_none() && leases.len() < LIMIT => {
                let state = Arc::new(Mutex::new(fresh));
                leases.push(Lease {
                    client: client.clone(),
                    id: id.to_owned(),
                    state: Arc::downgrade(&state),
                    source: (source.0.map(str::to_owned), source.1.map(str::to_owned)),
                });
                Ok(Some(state))
            }
            "renew" => {
                let current = current.ok_or("Video has ended")?;
                let mut state = current.lock().unwrap();
                if !state.is_some_and(|(last, _)| last.elapsed() < EXPIRY) {
                    return Err("Video has expired".into());
                }
                *state = fresh;
                Ok(None)
            }
            "stop" => {
                if let Some(state) = current {
                    *state.lock().unwrap() = None;
                }
                Ok(None)
            }
            _ => Err("Video unavailable".into()),
        }
    }

    pub(super) async fn signal(
        &self,
        hub: &Arc<Hub>,
        client: Controller,
        p: &Value,
    ) -> Result<Value, String> {
        let id = p["video"]
            .as_str()
            .filter(|s| (1..=128).contains(&s.len()))
            .ok_or("Missing video id")?;
        let profile = Profile::from_wire(&p["profile"]);
        let op = p["op"].as_str().ok_or("Missing video operation")?;
        let Some(state) = self.signal_state(
            &client,
            id,
            op,
            profile,
            (p["owner"].as_str(), p["session"].as_str()),
        )?
        else {
            return Ok(json!({}));
        };
        let owner = p["owner"].as_str().map(str::to_owned);
        let session = p["session"].as_str().map(str::to_owned);
        if owner.is_some() == session.is_some() {
            return Err("Select one video source".into());
        }
        let offer = p["offer"].clone();
        let hub = Arc::downgrade(hub);
        let runtime = tokio::runtime::Handle::current();
        let (tx, rx) = tokio::sync::oneshot::channel();
        std::thread::Builder::new()
            .name("viewer-video".into())
            .spawn(move || {
                let Ok(mut sender) = Peer::sender(&offer, profile) else {
                    return;
                };
                if tx.send(sender.description()).is_err() {
                    return;
                }
                let link = match &client {
                    Controller::Peer { link, .. } => Some(link.as_str()),
                    Controller::Local(_) => None,
                };
                // The worker owns its lease. Any capture, encoder or ICE failure
                // drops it and leaves the existing snapshot path operational.
                let _ = sender.send(
                    || {
                        state
                            .lock()
                            .unwrap()
                            .filter(|(last, _)| last.elapsed() < EXPIRY)
                            .map(|(_, p)| p)
                    },
                    |previous| {
                        let hub = hub.upgrade().ok_or_else(|| anyhow::anyhow!("Hub closed"))?;
                        let frame = if let Some(owner) = &owner {
                            runtime.block_on(crate::term::driver::video_frame(
                                &hub, owner, link, previous,
                            ))
                        } else {
                            runtime.block_on(hub.editor_stream.video_frame(
                                &client,
                                session.as_deref().unwrap(),
                                previous,
                            ))
                        };
                        frame.map_err(anyhow::Error::msg)
                    },
                );
            })
            .map_err(|_| "Cannot start video")?;
        let answer = tokio::time::timeout(EXPIRY, rx)
            .await
            .map_err(|_| "Video timed out")?
            .map_err(|_| "Cannot negotiate video")?;
        Ok(json!({"answer":answer}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn video_lease_is_scoped_to_connection_and_cannot_be_revived() {
        let streams = Streams::default();
        let profile = Profile::from_wire(&Value::Null);
        let signal = |who, op| {
            streams.signal_state(
                &Controller::Local(who),
                "test",
                op,
                profile,
                (Some("abc"), None),
            )
        };
        let state = signal(1, "offer").unwrap().unwrap();
        assert!(signal(2, "renew").is_err());
        for source in [(None, None), (None, Some("abc")), (Some("xyz"), None)] {
            assert!(
                streams
                    .signal_state(&Controller::Local(1), "test", "renew", profile, source)
                    .is_err()
            );
        }
        signal(2, "stop").unwrap();
        assert!(signal(1, "renew").is_ok());
        signal(1, "stop").unwrap();
        assert!(state.lock().unwrap().is_none());
        assert!(signal(1, "renew").is_err());
        drop(state);
        let state = signal(1, "offer").unwrap().unwrap();
        state.lock().unwrap().as_mut().unwrap().0 -= EXPIRY;
        assert!(signal(1, "renew").is_err());
    }
}
