//! One-way WebRTC video for the native viewers. The existing authenticated
//! connection exchanges ICE credentials and DTLS fingerprints. Only the client
//! starts ICE checks. No hub-side connection is made to a supplied address.
#[cfg(feature = "turn-client")]
mod relay;

use anyhow::{anyhow, ensure, Result};
use image::{RgbImage, RgbaImage};
use openh264::{
    decoder::Decoder,
    encoder::{
        BitRate, Encoder, EncoderConfig, FrameRate, IntraFramePeriod, RateControlMode, UsageType,
    },
    formats::{RgbSliceU8, YUVBuffer, YUVSource},
    OpenH264API,
};
use serde_json::{json, Value};
use std::{
    io::ErrorKind,
    net::{IpAddr, SocketAddr, UdpSocket},
    time::{Duration, Instant},
};
use str0m::{
    bwe::{Bitrate, BweKind},
    crypto::Fingerprint,
    media::{Direction, KeyframeRequestKind, MediaKind, MediaTime, Mid, Pt},
    net::{Protocol, Receive},
    Candidate, Event, IceConnectionState, IceCreds, Input, Output, Rtc,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Profile {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub kbps: u32,
}
impl Profile {
    pub fn from_wire(p: &Value) -> Self {
        Self {
            width: p["width"].as_u64().unwrap_or(1920).clamp(160, 3840) as u32,
            height: p["height"].as_u64().unwrap_or(1080).clamp(120, 2160) as u32,
            fps: p["fps"].as_u64().unwrap_or(30).clamp(1, 60) as u32,
            kbps: p["kbps"].as_u64().unwrap_or(8000).clamp(128, 100000) as u32,
        }
    }
}

fn video() -> Mid {
    "video".into()
}

pub struct Peer {
    rtc: Rtc,
    sockets: Vec<UdpSocket>,
    start: Instant,
    answer: Option<Value>,
    track: (Mid, Pt),
    #[cfg(feature = "turn-client")]
    relay: Option<relay::Relay>,
}

impl Peer {
    pub fn receiver() -> Self {
        Self::new(false, None, false)
    }

    fn new(sender: bool, rate: Option<Bitrate>, sdp: bool) -> Self {
        let start = Instant::now();
        let mut rtc = Rtc::builder()
            .clear_codecs()
            .enable_h264(true)
            .set_ice_lite(sender)
            .set_reordering_size_video(8)
            .enable_bwe(rate)
            .build(start);
        if !sdp {
            let mut api = rtc.direct_api();
            api.set_ice_controlling(!sender);
            api.declare_media(video(), MediaKind::Video);
            api.enable_twcc_feedback();
            if sender {
                api.declare_stream_tx(1.into(), Some(2.into()), video(), None);
            } else {
                api.expect_stream_rx(1.into(), Some(2.into()), video(), None);
            }
        }
        Self {
            rtc,
            sockets: vec![],
            answer: None,
            track: (video(), 108.into()),
            #[cfg(feature = "turn-client")]
            relay: None,
            start,
        }
    }

    pub fn description(&mut self) -> Value {
        if let Some(answer) = &self.answer {
            return answer.clone();
        }
        let api = self.rtc.direct_api();
        let addresses: Vec<_> = self
            .sockets
            .iter()
            .filter_map(|s| s.local_addr().ok())
            .collect();
        json!({"ice":api.local_ice_credentials(), "fingerprint":api.local_dtls_fingerprint().to_string(),"addresses":addresses})
    }

    fn bind(&mut self, ip: IpAddr) -> Result<()> {
        if self
            .sockets
            .iter()
            .any(|s| s.local_addr().is_ok_and(|a| a.ip() == ip))
        {
            return Ok(());
        }
        let socket = UdpSocket::bind((ip, 0))?;
        socket.set_nonblocking(true)?;
        let candidate = Candidate::host(socket.local_addr()?, "udp")?;
        self.rtc.add_local_candidate(candidate);
        self.sockets.push(socket);
        Ok(())
    }

    fn negotiate(&mut self, remote: &Value, active: bool) -> Result<()> {
        let fingerprint = remote["fingerprint"]
            .as_str()
            .filter(|s| s.is_ascii() && s.len() <= 128)
            .ok_or_else(|| anyhow!("Missing fingerprint"))?;
        let fingerprint: Fingerprint = fingerprint
            .parse()
            .map_err(|_| anyhow!("Invalid fingerprint"))?;
        ensure!(
            fingerprint.hash_func.eq_ignore_ascii_case("sha-256") && fingerprint.bytes.len() == 32
        );
        let creds: IceCreds = serde_json::from_value(remote["ice"].clone())?;
        ensure!((4..=256).contains(&creds.ufrag.len()) && (16..=256).contains(&creds.pass.len()));
        let mut api = self.rtc.direct_api();
        api.set_remote_ice_credentials(creds);
        api.set_remote_fingerprint(fingerprint);
        api.start_dtls(active)?;
        Ok(())
    }

    pub fn sender(remote: &Value, profile: Profile) -> Result<Self> {
        let sdp = remote.get("sdp").is_some();
        let mut peer = Self::new(true, Some(Bitrate::kbps(profile.kbps.into())), sdp);
        if cfg!(test) {
            peer.bind("127.0.0.1".parse()?)?;
        } else {
            // Include the default route and overlay interfaces. Do not advertise
            // container bridges, link-local addresses, or a wildcard listener.
            if let Ok(ip) = local_ip_address::local_ip() {
                let _ = peer.bind(ip);
            }
            for (name, ip) in local_ip_address::list_afinet_netifas().unwrap_or_default() {
                if peer.sockets.len() >= 6 {
                    break;
                }
                if name.starts_with("docker")
                    || name.starts_with("veth")
                    || name.starts_with("br-")
                    || ip.is_loopback()
                    || ip.is_unspecified()
                    || ip.is_multicast()
                {
                    continue;
                }
                if matches!(ip, IpAddr::V6(v) if v.is_unicast_link_local()) {
                    continue;
                }
                let _ = peer.bind(ip);
            }
        }
        ensure!(!peer.sockets.is_empty(), "No candidate available");
        if sdp {
            peer.answer_offer(remote)?;
        } else {
            peer.negotiate(remote, false)?;
        }
        Ok(peer)
    }

    fn answer_offer(&mut self, remote: &Value) -> Result<()> {
        ensure!(remote["type"] == "offer");
        let raw = remote["sdp"]
            .as_str()
            .filter(|s| s.len() <= 65536)
            .ok_or_else(|| anyhow!("Invalid SDP offer"))?;
        ensure!(raw.lines().any(|l| l.starts_with("m=video ")));
        // ICE-lite learns the viewer address from authenticated connectivity
        // checks. Never send checks to client-supplied candidate addresses.
        let mut sdp = String::new();
        for line in raw.lines().filter(|l| !l.starts_with("a=candidate:")) {
            sdp.push_str(line);
            sdp.push_str("\r\n");
        }
        let offer = str0m::change::SdpOffer::from_sdp_string(&sdp)?;
        ensure!(offer.media_lines.len() == 1);
        let media = &offer.media_lines[0];
        ensure!(!media.disabled && media.direction() == Direction::RecvOnly);
        let answer = self.rtc.sdp_api().accept_offer(offer)?;
        let mid = answer.media_lines[0].mid();
        let writer = self
            .rtc
            .writer(mid)
            .ok_or_else(|| anyhow!("No video track"))?;
        let pt = writer
            .payload_params()
            .find(|p| {
                p.spec().format.packetization_mode == Some(1)
                    && p.spec()
                        .format
                        .profile_level_id
                        .is_some_and(|id| id >> 16 == 0x42)
            })
            .ok_or_else(|| anyhow!("H264 baseline required"))?
            .pt();
        self.track = (mid, pt);
        let mut sdp = answer.to_sdp_string();
        if !sdp.lines().any(|l| l == "a=end-of-candidates") {
            sdp.push_str("a=end-of-candidates\r\n");
        }
        self.answer = Some(json!({"type":"answer","sdp":sdp}));
        Ok(())
    }

    fn connect(&mut self, answer: &Value) -> Result<()> {
        let addresses: Vec<SocketAddr> = serde_json::from_value(answer["addresses"].clone())?;
        ensure!((1..=6).contains(&addresses.len()));
        #[cfg(feature = "turn-client")]
        if !cfg!(test) {
            self.relay = relay::Relay::configured();
        }
        #[cfg(feature = "turn-client")]
        let has_relay = self.relay.is_some();
        #[cfg(not(feature = "turn-client"))]
        let has_relay = false;
        for address in addresses {
            if address.port() < 1024
                || address.ip().is_unspecified()
                || address.ip().is_multicast()
                || (!cfg!(test) && address.ip().is_loopback())
            {
                continue;
            }
            let direct = !(cfg!(test) && has_relay)
                && route_to(address).is_ok_and(|ip| self.bind(ip).is_ok());
            if direct || has_relay {
                self.rtc
                    .add_remote_candidate(Candidate::host(address, "udp")?);
            }
        }
        ensure!(
            has_relay || !self.sockets.is_empty(),
            "No route to the sender"
        );
        self.negotiate(answer, true)
    }

    fn run(
        &mut self,
        mut tick: impl FnMut(&mut Rtc, Instant, Option<Event>) -> Result<Option<Instant>>,
    ) -> Result<()> {
        let mut buf = [0u8; 2048];
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            #[cfg(feature = "turn-client")]
            if let Some(candidate) = self.relay.as_mut().and_then(relay::Relay::candidate) {
                self.rtc.add_local_candidate(candidate);
            }
            let timeout = match self.rtc.poll_output()? {
                Output::Transmit(tx) => {
                    #[cfg(feature = "turn-client")]
                    if let Some(relay) =
                        self.relay.as_ref().filter(|r| r.address == Some(tx.source))
                    {
                        relay.send(&tx.contents, tx.destination);
                        continue;
                    }
                    if let Some(socket) = self
                        .sockets
                        .iter()
                        .find(|s| s.local_addr().ok() == Some(tx.source))
                    {
                        let _ = socket.send_to(&tx.contents, tx.destination);
                    }
                    continue;
                }
                Output::Event(Event::IceConnectionStateChange(
                    IceConnectionState::Disconnected,
                )) => break,
                Output::Event(event) => {
                    if tick(&mut self.rtc, Instant::now(), Some(event))?.is_none() {
                        break;
                    }
                    continue;
                }
                Output::Timeout(timeout) => timeout,
            };
            let now = Instant::now();
            if !self.rtc.is_alive() || (!self.rtc.is_connected() && now >= deadline) {
                break;
            }
            let Some(wake) = tick(&mut self.rtc, now, None)? else {
                break;
            };
            if wake <= now {
                continue;
            }
            #[cfg(feature = "turn-client")]
            if let Some((bytes, source, destination)) =
                self.relay.as_ref().and_then(relay::Relay::receive)
            {
                if let Ok(packet) = Receive::new(Protocol::Udp, source, destination, &bytes) {
                    let input = Input::Receive(Instant::now(), packet);
                    if self.rtc.accepts(&input) {
                        self.rtc.handle_input(input)?;
                        continue;
                    }
                }
            }
            let mut received = false;
            for s in &self.sockets {
                match s.recv_from(&mut buf) {
                    Ok((n, source)) => {
                        let Ok(packet) =
                            Receive::new(Protocol::Udp, source, s.local_addr()?, &buf[..n])
                        else {
                            continue;
                        };
                        let input = Input::Receive(Instant::now(), packet);
                        if self.rtc.accepts(&input) {
                            self.rtc.handle_input(input)?;
                            received = true;
                            break;
                        }
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                    Err(e) => return Err(e.into()),
                }
            }
            if !received {
                let now = Instant::now();
                if now >= timeout {
                    self.rtc.handle_input(Input::Timeout(now))?
                } else {
                    std::thread::sleep(
                        timeout
                            .min(wake)
                            .saturating_duration_since(now)
                            .min(Duration::from_millis(2)),
                    );
                }
            }
        }
        Ok(())
    }

    pub fn receive(
        mut self,
        answer: &Value,
        mut alive: impl FnMut() -> bool,
        mut publish: impl FnMut(RgbaImage),
    ) -> Result<()> {
        self.connect(answer)?;
        let mut decoder = Decoder::new()?;
        self.run(|rtc, now, event| {
            if !alive() {
                return Ok(None);
            }
            if let Some(Event::MediaData(frame)) = event {
                ensure!(frame.data.len() <= 8 << 20);
                if !frame.contiguous {
                    if let Some(mut writer) = rtc.writer(video()) {
                        let _ = writer.request_keyframe(None, KeyframeRequestKind::Pli);
                    }
                }
                if let Ok(Some(yuv)) = decoder.decode(&frame.data) {
                    let (w, h) = yuv.dimensions();
                    ensure!(w <= 3840 && h <= 2160 && w > 0 && h > 0);
                    let mut rgba = RgbaImage::new(w as u32, h as u32);
                    yuv.write_rgba8(&mut rgba);
                    publish(rgba);
                }
            }
            Ok(Some(now + Duration::from_millis(50)))
        })
    }

    pub fn send(
        mut self,
        mut profile: impl FnMut() -> Option<Profile>,
        mut capture: impl FnMut(Option<u64>) -> Result<Option<(u64, RgbImage)>>,
    ) -> Result<()> {
        let mut previous = None;
        let mut unchanged = 0u32;
        let mut next = Instant::now();
        let mut config = None;
        let mut encoder = None;
        let mut bandwidth = u32::MAX;
        let start = self.start;
        let (mid, pt) = self.track;
        self.run(|rtc, now, event| {
            match event {
                Some(Event::KeyframeRequest(_)) => {
                    previous = None;
                    config = None;
                }
                Some(Event::EgressBitrateEstimate(BweKind::Twcc { estimate, .. })) => {
                    bandwidth = (estimate.as_u64() / 1000).clamp(128, 100000) as u32
                }
                _ => {}
            }
            let Some(mut p) = profile() else {
                return Ok(None);
            };
            if !rtc.is_connected() {
                return Ok(Some(now + Duration::from_millis(50)));
            }
            if now < next {
                return Ok(Some(next));
            }
            // Quantize estimates to avoid draining encoder references on every feedback packet.
            p.kbps = p.kbps.min(match bandwidth {
                0..=500 => bandwidth / 64 * 64,
                501..=1200 => bandwidth / 250 * 250,
                1201..=3000 => bandwidth / 500 * 500,
                3001..=6000 => bandwidth / 1000 * 1000,
                _ => bandwidth / 2000 * 2000,
            });
            p.fps = p.fps.min(if p.kbps < 800 {
                12
            } else if p.kbps < 2000 {
                24
            } else {
                60
            });
            next = now + Duration::from_micros(1_000_000 / u64::from(p.fps));
            let Some((hash, image)) = capture(previous)? else {
                // Limit idle probes while the viewer returns to slow still polling.
                unchanged = unchanged.saturating_add(1);
                next = next.max(now + Duration::from_millis((unchanged.min(5) * 25).into()));
                return Ok(Some(next));
            };
            unchanged = 0;
            let rgb = fit(image, p);
            let settings = (p, rgb.dimensions());
            if config != Some(settings) {
                let options = EncoderConfig::new()
                    .usage_type(UsageType::ScreenContentRealTime)
                    .adaptive_quantization(false)
                    .background_detection(false)
                    .max_frame_rate(FrameRate::from_hz(p.fps as f32))
                    .bitrate(BitRate::from_bps(p.kbps * 1000))
                    .rate_control_mode(RateControlMode::Bitrate)
                    .skip_frames(true)
                    .intra_frame_period(IntraFramePeriod::from_num_frames(p.fps * 2))
                    .num_threads(1);
                encoder = Some(Encoder::with_api_config(
                    OpenH264API::from_source(),
                    options,
                )?);
                config = Some(settings);
            }
            let yuv = YUVBuffer::from_rgb8_source(RgbSliceU8::new(
                rgb.as_raw(),
                (rgb.width() as usize, rgb.height() as usize),
            ));
            let encoded = encoder.as_mut().unwrap().encode(&yuv)?.to_vec();
            if !encoded.is_empty() {
                let timestamp = Instant::now();
                let writer = rtc.writer(mid).ok_or_else(|| anyhow!("No video track"))?;
                writer.write(
                    pt,
                    timestamp,
                    MediaTime::from_seconds(timestamp.duration_since(start).as_secs_f64()),
                    encoded,
                )?;
                previous = Some(hash);
                // Drain packetized output before sleeping on a receive timeout.
                return Ok(Some(now));
            }
            Ok(Some(next))
        })
    }
}

fn fit(image: RgbImage, p: Profile) -> RgbImage {
    let (w, h) = image.dimensions();
    let scale = (p.width as f64 / w as f64)
        .min(p.height as f64 / h as f64)
        .min(1.);
    let (width, height) = (
        ((w as f64 * scale) as u32 & !1).max(16),
        ((h as f64 * scale) as u32 & !1).max(16),
    );
    if (w, h) == (width, height) {
        image
    } else {
        image::imageops::resize(&image, width, height, image::imageops::FilterType::Triangle)
    }
}

fn route_to(address: SocketAddr) -> Result<IpAddr> {
    let socket = UdpSocket::bind(if address.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    })?;
    socket.connect(address)?;
    Ok(socket.local_addr()?.ip())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_signalling_is_rejected() {
        let mut viewer = Peer::receiver();
        let mut offer = viewer.description();
        let profile = Profile::from_wire(&Value::Null);
        offer["fingerprint"] = json!("sha-256 00");
        assert!(Peer::sender(&offer, profile).is_err());
        let mut offer = viewer.description();
        offer["ice"] = Value::Null;
        assert!(Peer::sender(&offer, profile).is_err());
        assert!(viewer.connect(&json!({"addresses":[]})).is_err());
    }

    #[test]
    fn wire_limits_bound_capture_and_fit_even_dimensions() {
        let profile = Profile::from_wire(&json!({"width":161,"height":1,"fps":0,"kbps":9999999}));
        assert_eq!(
            profile,
            Profile {
                width: 161,
                height: 120,
                fps: 1,
                kbps: 100000
            }
        );
        assert_eq!(
            fit(RgbImage::new(320, 180), profile).dimensions(),
            (160, 90)
        );
        assert_eq!(fit(RgbImage::new(85, 101), profile).dimensions(), (84, 100));
    }

    #[test]
    fn decoded_motion_crosses_real_loopback_ice_and_dtls() {
        decoded_motion(Peer::receiver());
    }

    #[cfg(feature = "turn-client")]
    #[test]
    #[ignore = "requires a configured local TURN server with permission to relay to loopback"]
    fn forced_turn_tcp_reaches_a_real_viewer() {
        let mut viewer = Peer::receiver();
        viewer.relay = Some(relay::Relay::configured().expect("Set BACKPLANE_TURN_*"));
        decoded_motion(viewer);
    }

    fn decoded_motion(mut viewer: Peer) {
        let profile = Profile {
            width: 320,
            height: 180,
            fps: 25,
            kbps: 1200,
        };
        let mut server = Peer::sender(&viewer.description(), profile).unwrap();
        let answer = server.description();
        let until = Instant::now() + Duration::from_secs(4);
        let thread = std::thread::spawn(move || {
            let mut count = 0;
            server.send(
                || (Instant::now() < until).then_some(profile),
                |_| {
                    count += 1;
                    let (rgb, width) = if count < 5 {
                        ([215, 25, 20], 320)
                    } else {
                        ([10, 20, 230], 256)
                    };
                    Ok(Some((
                        count,
                        RgbImage::from_pixel(width, 180, image::Rgb(rgb)),
                    )))
                },
            )
        });
        let mut red = false;
        let mut blue = false;
        viewer
            .receive(
                &answer,
                || Instant::now() < until,
                |frame| {
                    let color = frame.get_pixel(100, 100);
                    red |= color.0[0] > 180 && color.0[2] < 60;
                    blue |= frame.width() == 256 && color.0[2] > 180 && color.0[0] < 60;
                },
            )
            .unwrap();
        thread.join().unwrap().unwrap();
        assert!(red && blue);
    }
}
