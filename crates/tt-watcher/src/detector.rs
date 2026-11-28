//! Decides whether the input is "playing", with attack and hold times.

use std::time::Duration;

use tokio::time::Instant;
use tt_config::WatcherSettings;
use tt_pipewire::LevelReading;

#[derive(Debug, Clone)]
pub struct SignalDetector {
    threshold_db: f32,
    attack: Duration,
    hold: Duration,
    above_since: Option<Instant>,
    last_above: Option<Instant>,
    present: bool,
}

impl SignalDetector {
    pub fn new(settings: &WatcherSettings) -> Self {
        let mut d = Self {
            threshold_db: 0.0,
            attack: Duration::ZERO,
            hold: Duration::ZERO,
            above_since: None,
            last_above: None,
            present: false,
        };
        d.apply(settings);
        d
    }

    pub fn apply(&mut self, settings: &WatcherSettings) {
        self.threshold_db = settings.threshold_db;
        self.attack = Duration::from_millis(settings.attack_ms);
        self.hold = Duration::from_secs(settings.silence_timeout_secs);
    }

    pub fn reset(&mut self) {
        self.above_since = None;
        self.last_above = None;
        self.present = false;
    }

    /// Feed one level reading.
    pub fn feed(&mut self, reading: &LevelReading, now: Instant) {
        if reading.rms_db >= self.threshold_db {
            let since = *self.above_since.get_or_insert(now);
            self.last_above = Some(now);
            if now.duration_since(since) >= self.attack {
                if !self.present {
                    tracing::info!(rms_db = reading.rms_db, "signal detected on input");
                }
                self.present = true;
            }
        } else {
            self.above_since = None;
        }
    }

    /// Re-evaluate the hold timer. Returns whether a signal is present.
    pub fn update(&mut self, now: Instant) -> bool {
        if self.present {
            let silent_for = self.last_above.map_or(Duration::MAX, |t| now.duration_since(t));
            if silent_for >= self.hold {
                tracing::info!(silent_secs = silent_for.as_secs(), "input silent, signal lost");
                self.present = false;
                self.above_since = None;
            }
        }
        self.present
    }

    pub fn present(&self) -> bool {
        self.present
    }

    /// How long the input has been below the threshold while still "present".
    pub fn silent_for(&self, now: Instant) -> Option<Duration> {
        if !self.present {
            return None;
        }
        self.last_above.map(|t| now.duration_since(t)).filter(|d| *d >= Duration::from_millis(500))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOUD: LevelReading = LevelReading { peak_db: -10.0, rms_db: -20.0 };
    const QUIET: LevelReading = LevelReading { peak_db: -60.0, rms_db: -70.0 };

    fn settings() -> WatcherSettings {
        WatcherSettings { threshold_db: -50.0, attack_ms: 300, silence_timeout_secs: 5, latency_ms: 60 }
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn needs_attack_time_before_present() {
        let t0 = Instant::now();
        let mut d = SignalDetector::new(&settings());
        d.feed(&LOUD, t0);
        assert!(!d.update(t0));
        d.feed(&LOUD, t0 + ms(200));
        assert!(!d.update(t0 + ms(200)));
        d.feed(&LOUD, t0 + ms(300));
        assert!(d.update(t0 + ms(300)));
    }

    #[test]
    fn a_click_does_not_trigger() {
        let t0 = Instant::now();
        let mut d = SignalDetector::new(&settings());
        d.feed(&LOUD, t0);
        d.feed(&QUIET, t0 + ms(100));
        d.feed(&LOUD, t0 + ms(400));
        assert!(!d.update(t0 + ms(400)), "attack restarts after a dip");
    }

    #[test]
    fn holds_through_quiet_passages_then_drops() {
        let t0 = Instant::now();
        let mut d = SignalDetector::new(&settings());
        d.feed(&LOUD, t0);
        d.feed(&LOUD, t0 + ms(300));
        assert!(d.update(t0 + ms(300)));

        d.feed(&QUIET, t0 + ms(1000));
        assert!(d.update(t0 + ms(4000)), "still within hold time");
        assert!(d.silent_for(t0 + ms(4000)).is_some());
        assert!(!d.update(t0 + ms(5300)), "hold time expired");
    }
}
