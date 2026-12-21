//! Test fixture for browser_video.cjs. No HTTP server or live hub is used.
use bp_media::{Peer, Profile};
use std::time::{Duration, Instant};

fn main() -> anyhow::Result<()> {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let offer = serde_json::from_str(&line)?;
    let profile = Profile {
        width: 320,
        height: 180,
        fps: 15,
        kbps: 800,
    };
    let mut peer = Peer::sender(&offer, profile)?;
    println!("{}", peer.description());
    let end = Instant::now() + Duration::from_secs(10);
    let mut sequence = 0;
    peer.send(
        || (Instant::now() < end).then_some(profile),
        |_| {
            sequence += 1;
            let (width, color) = if sequence < 12 {
                (320, [230, 10, 20])
            } else {
                (256, [10, 20, 230])
            };
            Ok(Some((
                sequence,
                image::RgbImage::from_pixel(width, 180, image::Rgb(color)),
            )))
        },
    )
}
