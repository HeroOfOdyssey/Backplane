//! Opportunistic motion video. A single mailbox bounds decoded images and is
//! dropped with the peer, so late frames cannot overwrite a newer snapshot.
use super::stream_policy::StreamLimits;
use crate::hub::Command;
use gpui::RenderImage;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Sender;

const METHOD: &str = "editor.stream.video";
pub(crate) const TAG: u64 = 0x7274;
const SETUP: Duration = Duration::from_secs(4);
static SEQ: AtomicU64 = AtomicU64::new(1);
static OFFERS: LazyLock<Mutex<HashMap<u64, mpsc::SyncSender<Value>>>> =
    LazyLock::new(Default::default);

pub(crate) fn answer(tag: u64, reply: Value) {
    if let Some(channel) = OFFERS.lock().unwrap().remove(&tag) {
        if reply["ok"] == true {
            let _ = channel.try_send(reply.get("result").unwrap_or(&reply)["answer"].clone());
        }
    }
}

#[derive(Default)]
struct Mailbox {
    last: Option<Instant>,
    image: Option<Arc<RenderImage>>,
}

struct Playback {
    tag: u64,
    started: Instant,
    renewed: Instant,
    alive: Arc<AtomicBool>,
    mailbox: Arc<Mutex<Mailbox>>,
    target: Value,
    hub: Sender<Command>,
}

fn profile(limits: StreamLimits) -> Value {
    json!({"width":limits.max_width,"height":limits.max_height,"fps":limits.max_fps,"kbps":limits.max_kbps})
}

impl Playback {
    fn start(
        hub: &Sender<Command>,
        mut target: Value,
        limits: StreamLimits,
        wake: impl Fn() + Send + 'static,
    ) -> Option<Self> {
        let tag = TAG << 48 | SEQ.fetch_add(1, Ordering::Relaxed);
        let now = Instant::now();
        let alive = Arc::new(AtomicBool::new(true));
        let mailbox = Arc::new(Mutex::new(Mailbox::default()));
        let playback = Self {
            tag,
            started: now,
            renewed: now,
            target: target.clone(),
            alive: alive.clone(),
            mailbox: mailbox.clone(),
            hub: hub.clone(),
        };
        let hub = hub.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        OFFERS.lock().unwrap().insert(tag, tx);
        std::thread::Builder::new()
            .name("viewer-video".into())
            .spawn(move || {
                let mut peer = bp_media::Peer::receiver();
                target["offer"] = peer.description();
                target["op"] = json!("offer");
                target["video"] = json!(tag.to_string());
                target["profile"] = profile(limits);
                if alive.load(Ordering::Acquire)
                    && hub
                        .try_send(Command::Ask(METHOD.into(), target, tag))
                        .is_ok()
                {
                    if let Ok(answer) = rx.recv_timeout(SETUP) {
                        if alive.load(Ordering::Acquire) {
                            let _ = peer.receive(
                                &answer,
                                || alive.load(Ordering::Acquire),
                                |mut rgba| {
                                    for pixel in rgba.pixels_mut() {
                                        pixel.0.swap(0, 2)
                                    }
                                    let image =
                                        Arc::new(RenderImage::new(vec![image::Frame::new(rgba)]));
                                    *mailbox.lock().unwrap() = Mailbox {
                                        last: Some(Instant::now()),
                                        image: Some(image),
                                    };
                                    wake();
                                },
                            );
                        }
                    }
                }
                OFFERS.lock().unwrap().remove(&tag);
                alive.store(false, Ordering::Release);
                wake();
            })
            .ok()?;
        Some(playback)
    }

    fn signal(&self, op: &str, profile: Value) {
        let mut args = self.target.clone();
        args["op"] = json!(op);
        args["video"] = json!(self.tag.to_string());
        args["profile"] = profile;
        let _ = self.hub.try_send(Command::Rpc(
            METHOD.into(),
            crate::screens::settings::Secret(args),
            "viewer-video",
        ));
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
        OFFERS.lock().unwrap().remove(&self.tag);
        self.signal("stop", Value::Null);
    }
}

#[derive(Default)]
pub(super) struct Motion {
    playback: Option<Playback>,
    retry: Option<Instant>,
}

pub(super) enum Frame {
    Snapshot,
    Live(Option<Arc<RenderImage>>),
}

impl Motion {
    pub fn stop(&mut self) {
        self.playback = None;
    }

    pub fn tick(
        &mut self,
        hub: &Sender<Command>,
        target: Value,
        limits: StreamLimits,
        active: bool,
        wake: impl Fn() + Send + 'static,
    ) -> Frame {
        let now = Instant::now();
        if self.playback.is_none() && active && self.retry.is_none_or(|at| now >= at) {
            self.playback = Playback::start(hub, target, limits, wake);
            if self.playback.is_none() {
                self.retry = Some(now + Duration::from_secs(30))
            }
        }
        let Some(playback) = &mut self.playback else {
            return Frame::Snapshot;
        };
        let (last, image) = {
            let mut mailbox = playback.mailbox.lock().unwrap();
            (mailbox.last, mailbox.image.take())
        };
        let stalled = last.is_some_and(|at| {
            now.saturating_duration_since(at)
                > Duration::from_millis(550)
                    .max(Duration::from_millis(1500 / u64::from(limits.max_fps)))
        });
        let failed = !playback.alive.load(Ordering::Acquire)
            || (last.is_none() && now.duration_since(playback.started) > SETUP);
        if failed || stalled {
            self.stop();
            self.retry = Some(now + Duration::from_secs(if failed { 30 } else { 1 }));
            return Frame::Snapshot;
        }
        if playback.renewed.elapsed() >= Duration::from_millis(800) {
            playback.signal("renew", profile(limits));
            playback.renewed = now;
        }
        if last.is_some() {
            Frame::Live(image)
        } else {
            Frame::Snapshot
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(
        age: Duration,
        frame_age: Option<Duration>,
    ) -> (
        Motion,
        Sender<Command>,
        tokio::sync::mpsc::Receiver<Command>,
    ) {
        let (hub, rx) = tokio::sync::mpsc::channel(4);
        let started = Instant::now() - age;
        let playback = Playback {
            tag: TAG << 48 | SEQ.fetch_add(1, Ordering::Relaxed),
            started,
            renewed: started,
            alive: Arc::new(AtomicBool::new(true)),
            mailbox: Arc::new(Mutex::new(Mailbox {
                last: frame_age.map(|ago| Instant::now() - ago),
                image: None,
            })),
            target: json!({"link":"peer","owner":"test"}),
            hub: hub.clone(),
        };
        (
            Motion {
                playback: Some(playback),
                retry: None,
            },
            hub,
            rx,
        )
    }

    #[test]
    fn idle_video_returns_to_stills_and_drops_old_mailbox() {
        let (mut motion, hub, mut rx) = setup(Duration::from_secs(3), Some(Duration::from_secs(1)));
        let alive = motion.playback.as_ref().unwrap().alive.clone();
        assert!(matches!(
            motion.tick(&hub, json!({}), StreamLimits::default(), false, || {}),
            Frame::Snapshot
        ));
        assert!(!alive.load(Ordering::Acquire));
        let Command::Rpc(_, args, _) = rx.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(args.0["op"], "stop");
        assert_eq!(args.0["link"], "peer");
        assert!(motion.playback.is_none());
    }

    #[test]
    fn late_answer_cannot_revive_a_timed_out_peer() {
        let (mut motion, hub, _rx) = setup(SETUP, None);
        let tag = motion.playback.as_ref().unwrap().tag;
        let (tx, rx) = mpsc::sync_channel(1);
        OFFERS.lock().unwrap().insert(tag, tx);
        assert!(matches!(
            motion.tick(&hub, json!({}), StreamLimits::default(), true, || {}),
            Frame::Snapshot
        ));
        answer(tag, json!({"ok":true,"answer":{}}));
        assert!(matches!(
            rx.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        ));
        assert!(motion.retry.unwrap() > Instant::now());
    }

    #[test]
    fn only_decoded_video_suppresses_snapshots_and_renews_with_current_limits() {
        let (mut motion, hub, mut rx) = setup(Duration::ZERO, None);
        let limits = StreamLimits {
            max_kbps: 700,
            ..StreamLimits::default()
        };
        assert!(matches!(
            motion.tick(&hub, json!({}), limits, true, || {}),
            Frame::Snapshot
        ));
        let playback = motion.playback.as_mut().unwrap();
        playback.mailbox.lock().unwrap().last = Some(Instant::now());
        playback.renewed -= Duration::from_secs(1);
        assert!(matches!(
            motion.tick(&hub, json!({}), limits, false, || {}),
            Frame::Live(None)
        ));
        let Command::Rpc(_, args, _) = rx.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(args.0["op"], "renew");
        assert_eq!(args.0["owner"], "test");
        assert_eq!(args.0["profile"]["kbps"], 700);
        motion.stop();
        assert!(motion.playback.is_none());
    }
}
