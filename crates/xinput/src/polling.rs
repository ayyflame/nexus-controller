//! How often an XInput controller is sampled.
//!
//! XInput has no "new input" event: `XInputGetState` returns whatever state
//! the driver holds, so NEXUS has to ask. Asking more often shortens the
//! time between the controller's update reaching the driver and NEXUS
//! seeing it (on average half the poll interval), at the cost of thread
//! wake-ups and CPU time.
//!
//! The intervals below are **targets**. Windows' high-resolution timer
//! decides how short a wait really is, and the controller decides how often
//! its state changes; the achieved rate is measured and shown in
//! diagnostics (see [`crate::stats`]), never assumed. NEXUS never spins on
//! the CPU to go faster than the timer allows.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PollingMode {
    /// Maximum while the controller is in use, Standard after
    /// [`AUTOMATIC_IDLE_AFTER`] without any change (menus, AFK), back to
    /// Maximum on the next change.
    #[default]
    Automatic,
    /// 1,000 Hz target (1 ms).
    Standard,
    /// 2,000 Hz target (500 µs).
    HighPerformance,
    /// 8,000 Hz target (125 µs), the G7 Pro 8K's advertised rate. What
    /// Windows' timer achieves is measured; usually less.
    Maximum,
}

pub const STANDARD_INTERVAL: Duration = Duration::from_micros(1000);
pub const HIGH_PERFORMANCE_INTERVAL: Duration = Duration::from_micros(500);
pub const MAXIMUM_INTERVAL: Duration = Duration::from_micros(125);
/// Automatic mode drops to Standard after this long with no state change.
/// A thumb resting on a stick still produces changes, so this only happens
/// when the controller is put down.
pub const AUTOMATIC_IDLE_AFTER: Duration = Duration::from_secs(2);

impl PollingMode {
    pub const ALL: [PollingMode; 4] = [
        PollingMode::Automatic,
        PollingMode::Standard,
        PollingMode::HighPerformance,
        PollingMode::Maximum,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            PollingMode::Automatic => "automatic",
            PollingMode::Standard => "standard",
            PollingMode::HighPerformance => "highPerformance",
            PollingMode::Maximum => "maximum",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.as_str() == value)
    }

    fn to_u8(self) -> u8 {
        match self {
            PollingMode::Automatic => 0,
            PollingMode::Standard => 1,
            PollingMode::HighPerformance => 2,
            PollingMode::Maximum => 3,
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => PollingMode::Standard,
            2 => PollingMode::HighPerformance,
            3 => PollingMode::Maximum,
            _ => PollingMode::Automatic,
        }
    }
}

/// The mode every XInput connection uses. Read with one atomic load per
/// poll, so a change applies within one poll interval, without reconnecting.
static MODE: AtomicU8 = AtomicU8::new(0);

pub fn set_polling_mode(mode: PollingMode) {
    MODE.store(mode.to_u8(), Ordering::Relaxed);
}

pub fn polling_mode() -> PollingMode {
    PollingMode::from_u8(MODE.load(Ordering::Relaxed))
}

/// Chooses the wait before the next poll. Pure: time is passed in.
#[derive(Clone, Copy, Debug, Default)]
pub struct PollScheduler {
    last_change: Option<Instant>,
}

impl PollScheduler {
    /// Records a poll result: `changed` if the state differed from the
    /// previous poll.
    pub fn observe(&mut self, changed: bool, now: Instant) {
        if changed {
            self.last_change = Some(now);
        }
    }

    /// Whether Automatic mode currently counts the controller as in use.
    pub fn active(&self, now: Instant) -> bool {
        self.last_change
            .is_some_and(|t| now.saturating_duration_since(t) < AUTOMATIC_IDLE_AFTER)
    }

    pub fn interval(&self, mode: PollingMode, now: Instant) -> Duration {
        match mode {
            PollingMode::Automatic if self.active(now) => MAXIMUM_INTERVAL,
            PollingMode::Automatic | PollingMode::Standard => STANDARD_INTERVAL,
            PollingMode::HighPerformance => HIGH_PERFORMANCE_INTERVAL,
            PollingMode::Maximum => MAXIMUM_INTERVAL,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_modes_have_fixed_intervals() {
        let s = PollScheduler::default();
        let now = Instant::now();
        assert_eq!(s.interval(PollingMode::Standard, now), STANDARD_INTERVAL);
        assert_eq!(
            s.interval(PollingMode::HighPerformance, now),
            HIGH_PERFORMANCE_INTERVAL
        );
        assert_eq!(s.interval(PollingMode::Maximum, now), MAXIMUM_INTERVAL);
        assert_eq!(MAXIMUM_INTERVAL, Duration::from_nanos(1_000_000_000 / 8000));
    }

    #[test]
    fn automatic_is_maximum_while_in_use_and_standard_when_put_down() {
        let mut s = PollScheduler::default();
        let t0 = Instant::now();
        assert_eq!(
            s.interval(PollingMode::Automatic, t0),
            STANDARD_INTERVAL,
            "nothing seen yet"
        );
        s.observe(true, t0);
        assert_eq!(s.interval(PollingMode::Automatic, t0), MAXIMUM_INTERVAL);
        // Unchanged polls do not extend the active window.
        s.observe(false, t0 + Duration::from_secs(1));
        let just_before = t0 + AUTOMATIC_IDLE_AFTER - Duration::from_millis(1);
        assert_eq!(
            s.interval(PollingMode::Automatic, just_before),
            MAXIMUM_INTERVAL
        );
        let after = t0 + AUTOMATIC_IDLE_AFTER;
        assert_eq!(s.interval(PollingMode::Automatic, after), STANDARD_INTERVAL);
        // The next change brings Maximum back at once.
        s.observe(true, after);
        assert_eq!(s.interval(PollingMode::Automatic, after), MAXIMUM_INTERVAL);
    }

    #[test]
    fn modes_round_trip_through_their_storage_names() {
        for m in PollingMode::ALL {
            assert_eq!(PollingMode::parse(m.as_str()), Some(m));
            assert_eq!(PollingMode::from_u8(m.to_u8()), m);
            // The frontend and the settings store use the serde names.
            let json = serde_json::to_string(&m).unwrap();
            assert_eq!(json, format!("\"{}\"", m.as_str()));
            assert_eq!(serde_json::from_str::<PollingMode>(&json).unwrap(), m);
        }
        assert_eq!(PollingMode::parse("turbo"), None);
        assert_eq!(PollingMode::default(), PollingMode::Automatic);
    }

    #[test]
    fn the_global_mode_is_shared_and_changes_take_effect() {
        let before = polling_mode();
        set_polling_mode(PollingMode::Maximum);
        assert_eq!(polling_mode(), PollingMode::Maximum);
        set_polling_mode(before);
    }
}
