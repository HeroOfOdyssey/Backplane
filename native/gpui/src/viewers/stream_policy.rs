//! Frame pacing shared by remote viewers. Each viewer owns its policy and feeds it completed
//! request timing, payload size, and content changes. Hidden panes can pause without losing state.

use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamPreset {
    #[default]
    Automatic,
    DataSaver,
    Balanced,
    Responsive,
    HighQuality,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StreamLimits {
    pub max_kbps: u32,
    pub max_width: u32,
    pub max_height: u32,
    pub max_fps: u32,
    pub jpeg_quality: u8,
    pub idle_interval_ms: u32,
    pub adaptive_fps: bool,
    pub pause_when_hidden: bool,
    pub sharp_when_idle: bool,
}

impl Default for StreamLimits {
    fn default() -> Self {
        Self {
            max_kbps: 8000,
            max_width: 1920,
            max_height: 1080,
            max_fps: 30,
            jpeg_quality: 80,
            idle_interval_ms: 700,
            adaptive_fps: true,
            pause_when_hidden: true,
            sharp_when_idle: true,
        }
    }
}

impl StreamLimits {
    fn bounded(self) -> Self {
        Self {
            max_kbps: self.max_kbps.clamp(128, 100_000),
            max_width: self.max_width.clamp(160, 3840),
            max_height: self.max_height.clamp(120, 2160),
            max_fps: self.max_fps.clamp(1, 60),
            jpeg_quality: self.jpeg_quality.clamp(15, 95),
            idle_interval_ms: self.idle_interval_ms.clamp(100, 10_000),
            ..self
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StreamPreferences {
    pub preset: StreamPreset,
    pub custom: StreamLimits,
}

impl StreamPreferences {
    pub fn limits(&self) -> StreamLimits {
        let defaults = StreamLimits::default();
        match self.preset {
            StreamPreset::Automatic => defaults,
            StreamPreset::DataSaver => StreamLimits {
                max_kbps: 1200,
                max_width: 960,
                max_height: 540,
                max_fps: 15,
                jpeg_quality: 65,
                ..defaults
            },
            StreamPreset::Balanced => StreamLimits {
                max_kbps: 5000,
                max_width: 1600,
                max_height: 900,
                max_fps: 30,
                jpeg_quality: 78,
                ..defaults
            },
            StreamPreset::Responsive => StreamLimits {
                max_kbps: 8000,
                max_width: 1600,
                max_height: 900,
                max_fps: 60,
                jpeg_quality: 72,
                ..defaults
            },
            StreamPreset::HighQuality => StreamLimits {
                max_kbps: 16_000,
                max_width: 2560,
                max_height: 1440,
                max_fps: 60,
                jpeg_quality: 92,
                ..defaults
            },
            StreamPreset::Custom => self.custom.bounded(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FramePlan {
    /// Minimum time between starts of successive frame requests.
    pub interval: Duration,
    pub max_width: u32,
    pub max_height: u32,
    pub jpeg_quality: u8,
    pub max_kbps: u32,
}

#[derive(Default)]
pub struct StreamPolicy {
    last_input: Option<Instant>,
    last_change: Option<Instant>,
    last_delivery: Option<Instant>,
    last_bytes: usize,
    delivery_kbps: Option<u32>,
    failures: u32,
}

impl StreamPolicy {
    pub fn interact(&mut self, now: Instant) {
        self.last_input = Some(now);
    }

    pub fn background(&mut self, now: Instant) {
        self.last_change = Some(now);
    }

    pub fn received(&mut self, now: Instant, elapsed: Duration, bytes: usize, changed: bool) {
        self.failures = 0;
        self.last_bytes = bytes;
        if changed {
            self.background(now);
        }
        // Avoid treating empty/metadata responses as slow frames. Stale estimates should also
        // stop affecting resumed sessions and sessions that have only seen empty responses.
        if bytes >= 4096 {
            let sample = ((bytes as f64 * 8.0) / elapsed.as_secs_f64().max(0.001) / 1000.0)
                .clamp(64.0, 100_000.0) as u32;
            self.delivery_kbps = Some(match self.fresh_delivery(now) {
                // Step down fast and recover cautiously so a single fast frame cannot raise load.
                Some(previous) if sample < previous => (previous + sample * 3) / 4,
                Some(previous) => (previous * 7 + sample) / 8,
                None => sample,
            });
            self.last_delivery = Some(now);
        }
    }

    pub fn failed(&mut self) {
        self.failures = (self.failures + 1).min(5);
    }

    fn fresh_delivery(&self, now: Instant) -> Option<u32> {
        self.delivery_kbps.filter(|_| {
            self.last_delivery
                .is_some_and(|last| now.saturating_duration_since(last) < Duration::from_secs(10))
        })
    }

    fn activity(&self, now: Instant) -> (bool, bool) {
        let active = self
            .last_input
            .is_some_and(|last| now.saturating_duration_since(last) < Duration::from_millis(850));
        let changing = self
            .last_change
            .is_some_and(|last| now.saturating_duration_since(last) < Duration::from_millis(550));

        (active, changing)
    }

    pub fn in_motion(&self, now: Instant) -> bool {
        let (active, changing) = self.activity(now);
        active || changing
    }

    pub fn next(
        &self,
        preferences: &StreamPreferences,
        visible: bool,
        now: Instant,
    ) -> Option<FramePlan> {
        let limits = preferences.limits();
        if !visible && limits.pause_when_hidden {
            return None;
        }

        let (active, changing) = self.activity(now);
        let (active, changing) = (visible && active, visible && changing);

        // Completed request throughput includes capture and round-trip costs. It estimates
        // sustainable delivery in this viewer without measuring or assuming link capacity.
        let delivery = self.fresh_delivery(now);
        let max_kbps = delivery
            .map(|kbps| (kbps * 4 / 5).clamp(128, limits.max_kbps))
            .unwrap_or(limits.max_kbps);
        let (scale_percent, link_fps, reduction) = match max_kbps {
            ..=500 => (40, 10, 24),
            501..=1200 => (55, 15, 18),
            1201..=3000 => (75, 24, 10),
            _ => (100, 60, 0),
        };
        let (scale_percent, reduction) =
            if visible && !active && !changing && limits.sharp_when_idle {
                (100, 0)
            } else {
                (scale_percent, reduction)
            };

        let fps = limits.max_fps.min(link_fps);
        let min_gap = Duration::from_millis(1000_u64.div_ceil(u64::from(fps)));
        let activity_gap = if !visible || (limits.adaptive_fps && !active && !changing) {
            Duration::from_millis(u64::from(limits.idle_interval_ms))
        } else if limits.adaptive_fps && !active {
            Duration::from_millis(84) // At most 12 FPS for changes without local input.
        } else {
            Duration::ZERO
        };
        // For a JPEG request per frame, space transfers according to the observed response
        // size as well as FPS. A freshly changed size takes effect after its first transfer.
        let data_gap = Duration::from_millis(
            (self.last_bytes as u64)
                .saturating_mul(8)
                .div_ceil(u64::from(max_kbps)),
        );
        let retry_gap = if self.failures == 0 {
            Duration::ZERO
        } else {
            Duration::from_millis(200 << (self.failures - 1))
        };
        Some(FramePlan {
            interval: min_gap.max(activity_gap).max(data_gap).max(retry_gap),
            max_width: (limits.max_width * scale_percent / 100).max(160),
            max_height: (limits.max_height * scale_percent / 100).max(120),
            jpeg_quality: limits.jpeg_quality.saturating_sub(reduction).max(15),
            max_kbps,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_paces_input_background_and_idle_separately() {
        let mut policy = StreamPolicy::default();
        let prefs = StreamPreferences::default();
        let now = Instant::now();
        assert!(policy.next(&prefs, false, now).is_none());
        assert_eq!(
            policy.next(&prefs, true, now).unwrap().interval.as_millis(),
            700
        );

        policy.received(now, Duration::from_millis(2), 0, true);
        assert_eq!(
            policy.next(&prefs, true, now).unwrap().interval.as_millis(),
            84
        );
        policy.interact(now);
        assert_eq!(
            policy.next(&prefs, true, now).unwrap().interval.as_millis(),
            34
        );
        assert_eq!(
            policy
                .next(&prefs, true, now + Duration::from_secs(1))
                .unwrap()
                .interval
                .as_millis(),
            700
        );
    }

    #[test]
    fn slow_frames_reduce_size_and_quality_during_input_then_restore_detail() {
        let mut policy = StreamPolicy::default();
        let prefs = StreamPreferences::default();
        let now = Instant::now();
        policy.interact(now);
        policy.received(now, Duration::from_millis(200), 16_000, true);
        let active = policy.next(&prefs, true, now).unwrap();
        assert!(active.max_kbps < prefs.limits().max_kbps);
        assert!(active.max_width < prefs.limits().max_width);
        assert!(active.jpeg_quality < prefs.limits().jpeg_quality);
        assert!(active.interval >= Duration::from_millis(200));

        let idle = policy
            .next(&prefs, true, now + Duration::from_secs(1))
            .unwrap();
        assert_eq!(idle.max_width, prefs.limits().max_width);
        assert_eq!(idle.jpeg_quality, prefs.limits().jpeg_quality);
        assert_eq!(idle.max_kbps, active.max_kbps);
    }

    #[test]
    fn custom_settings_are_bounded_and_allow_hidden_refresh() {
        let prefs = StreamPreferences {
            preset: StreamPreset::Custom,
            custom: StreamLimits {
                max_fps: 0,
                max_width: u32::MAX,
                idle_interval_ms: 10,
                pause_when_hidden: false,
                ..StreamLimits::default()
            },
        };
        let plan = StreamPolicy::default()
            .next(&prefs, false, Instant::now())
            .unwrap();
        assert_eq!(plan.max_width, 3840);
        assert_eq!(plan.interval, Duration::from_secs(1));
    }
}
