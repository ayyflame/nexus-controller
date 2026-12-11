//! Polling measurements for diagnostics.
//!
//! Each connection accumulates into a plain struct on its own thread (no
//! locks, no allocation per poll) and publishes a summary every
//! [`PUBLISH_EVERY`] into a small registry the engine reads for the UI and
//! the diagnostics report.
//!
//! What is measured, and what it means:
//! - **Polls per second / poll interval**: how often NEXUS really asked
//!   XInput. Limited by Windows' timer, not by the controller.
//! - **XInput call time**: how long one `XInputGetState(Ex)` call took.
//! - **Timer lateness**: how much longer each wait took than requested.
//! - **State changes per second**: polls that found a different state.
//! - **Packet advance per second**: how fast `dwPacketNumber` moved. If the
//!   driver numbers every USB report, this is the controller's real report
//!   rate (8,000/s would confirm 8 kHz). If it numbers only changes, it
//!   equals the change rate plus changes NEXUS polled too slowly to see.
//! - **Polls that skipped packets**: polls where the packet number moved by
//!   more than one. Read together with the two rates above (see
//!   `docs/gamesir-g7-pro-8k.md`).
//! - **Thread CPU**: CPU time of the reader thread (polling *and* NEXUS's
//!   processing and virtual-controller calls, which run on it), as a
//!   percentage of one core.
//!
//! None of this measures a game's input latency; no API exposes that.

use crate::api::{BatteryInfo, SlotIdentity};
use crate::polling::PollingMode;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How often a connection publishes its summary.
pub const PUBLISH_EVERY: Duration = Duration::from_millis(500);

const BUCKET_US: u64 = 10;
const BUCKETS: usize = 500; // 0–5 ms in 10 µs steps; longer ones only in `max`.

/// Interval distribution in fixed 10 µs buckets: O(1) to record, no
/// allocation, percentiles accurate to one bucket.
#[derive(Clone, Debug)]
pub struct Histogram {
    buckets: [u32; BUCKETS],
    overflow: u32,
    count: u32,
    max_ns: u64,
    sum_ns: u64,
}

impl Default for Histogram {
    fn default() -> Self {
        Self {
            buckets: [0; BUCKETS],
            overflow: 0,
            count: 0,
            max_ns: 0,
            sum_ns: 0,
        }
    }
}

impl Histogram {
    pub fn record(&mut self, d: Duration) {
        let ns = d.as_nanos().min(u64::MAX as u128) as u64;
        let i = (ns / 1000 / BUCKET_US) as usize;
        match self.buckets.get_mut(i) {
            Some(b) => *b += 1,
            None => self.overflow += 1,
        }
        self.count += 1;
        self.max_ns = self.max_ns.max(ns);
        self.sum_ns = self.sum_ns.saturating_add(ns);
    }

    pub fn count(&self) -> u32 {
        self.count
    }

    /// Upper edge of the bucket holding the `p`-th percentile, in µs (the
    /// true maximum for values past the last bucket).
    pub fn percentile_us(&self, p: f64) -> f64 {
        if self.count == 0 {
            return 0.0;
        }
        let rank = ((p / 100.0) * self.count as f64).ceil().max(1.0) as u64;
        let mut seen = 0u64;
        for (i, &n) in self.buckets.iter().enumerate() {
            seen += n as u64;
            if seen >= rank {
                return ((i as u64 + 1) * BUCKET_US) as f64;
            }
        }
        self.max_ns as f64 / 1000.0
    }

    pub fn max_us(&self) -> f64 {
        self.max_ns as f64 / 1000.0
    }

    pub fn mean_us(&self) -> f64 {
        if self.count == 0 {
            0.0
        } else {
            self.sum_ns as f64 / self.count as f64 / 1000.0
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Spread {
    pub mean_us: f64,
    pub p50_us: f64,
    pub p99_us: f64,
    pub max_us: f64,
}

impl Spread {
    fn of(h: &Histogram) -> Self {
        Self {
            mean_us: round2(h.mean_us()),
            p50_us: h.percentile_us(50.0),
            p99_us: h.percentile_us(99.0),
            max_us: round2(h.max_us()),
        }
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Published summary for one XInput controller.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PollDiagnostics {
    pub slot: u8,
    pub mode: PollingMode,
    /// Requested wait between polls right now, in µs.
    pub target_interval_us: f64,
    /// Automatic mode: whether the controller currently counts as in use.
    pub automatic_active: bool,
    /// Length of the window the rates below cover.
    pub window_ms: f64,
    pub polls_per_second: f64,
    pub poll_interval: Spread,
    pub xinput_call: Spread,
    pub timer_late: Spread,
    pub changes_per_second: f64,
    pub packet_advance_per_second: f64,
    /// Reports handed to NEXUS per second (changes plus keep-alives).
    pub reports_per_second: f64,
    pub total_polls: u64,
    pub total_changes: u64,
    /// Polls where `dwPacketNumber` moved by more than one, since connecting.
    pub polls_skipping_packets: u64,
    /// XInput button bits NEXUS has no meaning for that were seen pressed.
    pub unmapped_button_bits: u16,
    /// Failed XInput calls other than "not connected", since connecting.
    pub call_errors: u64,
    /// CPU time of the reader thread over the window, % of one core.
    /// `None` where the OS does not report thread CPU time.
    pub thread_cpu_percent: Option<f64>,
    pub guide_supported: bool,
    pub identity: Option<SlotIdentity>,
    pub battery: Option<BatteryInfo>,
}

/// Accumulates one window on the reader thread.
#[derive(Debug)]
pub struct PollStats {
    slot: u8,
    window_start: Instant,
    cpu_at_start: Option<Duration>,
    intervals: Histogram,
    calls: Histogram,
    late: Histogram,
    last_poll: Option<Instant>,
    polls: u64,
    changes: u64,
    packets: u64,
    reports: u64,
    total_polls: u64,
    total_changes: u64,
    skipping: u64,
    unmapped: u16,
    errors: u64,
}

impl PollStats {
    pub fn new(slot: u8, now: Instant, cpu: Option<Duration>) -> Self {
        Self {
            slot,
            window_start: now,
            cpu_at_start: cpu,
            intervals: Histogram::default(),
            calls: Histogram::default(),
            late: Histogram::default(),
            last_poll: None,
            polls: 0,
            changes: 0,
            packets: 0,
            reports: 0,
            total_polls: 0,
            total_changes: 0,
            skipping: 0,
            unmapped: 0,
            errors: 0,
        }
    }

    /// One `XInputGetState` call that began at `started` and took `took`.
    pub fn poll(&mut self, started: Instant, took: Duration) {
        if let Some(prev) = self.last_poll {
            self.intervals
                .record(started.saturating_duration_since(prev));
        }
        self.last_poll = Some(started);
        self.calls.record(took);
        self.polls += 1;
        self.total_polls += 1;
    }

    /// The packet number moved by `advance` since the previous poll, and the
    /// gamepad did (`changed`) or did not change.
    pub fn sample(&mut self, advance: u32, changed: bool, buttons: u16) {
        self.packets += advance as u64;
        if advance > 1 {
            self.skipping += 1;
        }
        if changed {
            self.changes += 1;
            self.total_changes += 1;
        }
        self.unmapped |= buttons & !crate::report::bits::KNOWN;
    }

    pub fn delivered(&mut self) {
        self.reports += 1;
    }

    pub fn error(&mut self) {
        self.errors += 1;
    }

    /// A wait of `requested` that took `actual`.
    pub fn waited(&mut self, requested: Duration, actual: Duration) {
        self.late.record(actual.saturating_sub(requested));
    }

    pub fn due(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.window_start) >= PUBLISH_EVERY
    }

    /// Summarises the window and starts a new one.
    #[allow(clippy::too_many_arguments)]
    pub fn finish_window(
        &mut self,
        now: Instant,
        cpu: Option<Duration>,
        mode: PollingMode,
        target: Duration,
        automatic_active: bool,
        guide_supported: bool,
        identity: Option<SlotIdentity>,
        battery: Option<BatteryInfo>,
    ) -> PollDiagnostics {
        let window = now.saturating_duration_since(self.window_start);
        let secs = window.as_secs_f64().max(1e-9);
        let per_sec = |n: u64| round2(n as f64 / secs);
        let thread_cpu_percent = match (self.cpu_at_start, cpu) {
            (Some(a), Some(b)) => Some(round2(b.saturating_sub(a).as_secs_f64() / secs * 100.0)),
            _ => None,
        };
        let d = PollDiagnostics {
            slot: self.slot,
            mode,
            target_interval_us: target.as_secs_f64() * 1e6,
            automatic_active,
            window_ms: round2(window.as_secs_f64() * 1000.0),
            polls_per_second: per_sec(self.polls),
            poll_interval: Spread::of(&self.intervals),
            xinput_call: Spread::of(&self.calls),
            timer_late: Spread::of(&self.late),
            changes_per_second: per_sec(self.changes),
            packet_advance_per_second: per_sec(self.packets),
            reports_per_second: per_sec(self.reports),
            total_polls: self.total_polls,
            total_changes: self.total_changes,
            polls_skipping_packets: self.skipping,
            unmapped_button_bits: self.unmapped,
            call_errors: self.errors,
            thread_cpu_percent,
            guide_supported,
            identity,
            battery,
        };
        self.window_start = now;
        self.cpu_at_start = cpu;
        self.intervals.clear();
        self.calls.clear();
        self.late.clear();
        self.polls = 0;
        self.changes = 0;
        self.packets = 0;
        self.reports = 0;
        d
    }
}

static REGISTRY: Mutex<BTreeMap<u8, PollDiagnostics>> = Mutex::new(BTreeMap::new());

fn registry() -> std::sync::MutexGuard<'static, BTreeMap<u8, PollDiagnostics>> {
    REGISTRY.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn publish(d: PollDiagnostics) {
    registry().insert(d.slot, d);
}

/// Forgets a slot's measurements (its connection ended).
pub fn clear(slot: u8) {
    registry().remove(&slot);
}

/// The latest summary for `slot`, if a connection is reading it.
pub fn diagnostics(slot: u8) -> Option<PollDiagnostics> {
    registry().get(&slot).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn histogram_percentiles_are_accurate_to_one_bucket() {
        let mut h = Histogram::default();
        for us in 1..=100u64 {
            h.record(Duration::from_micros(us * 10 - 5));
        }
        assert_eq!(h.count(), 100);
        assert_eq!(h.percentile_us(50.0), 500.0);
        assert_eq!(h.percentile_us(99.0), 990.0);
        assert_eq!(h.percentile_us(100.0), 1000.0);
        assert_eq!(h.max_us(), 995.0);
        assert!((h.mean_us() - 500.0).abs() < 1e-9);
    }

    #[test]
    fn values_past_the_last_bucket_are_kept_in_max() {
        let mut h = Histogram::default();
        h.record(Duration::from_millis(20));
        assert_eq!(h.percentile_us(50.0), 20_000.0);
        assert_eq!(h.max_us(), 20_000.0);
        let empty = Histogram::default();
        assert_eq!(
            (empty.percentile_us(99.0), empty.mean_us(), empty.max_us()),
            (0.0, 0.0, 0.0)
        );
    }

    #[test]
    fn a_window_reports_rates_and_starts_over() {
        let t0 = Instant::now();
        let mut s = PollStats::new(2, t0, Some(Duration::ZERO));
        for i in 0..1000u64 {
            let at = t0 + Duration::from_micros(500 * i);
            s.poll(at, Duration::from_micros(3));
            s.sample(if i % 10 == 0 { 2 } else { 1 }, i % 4 == 0, 0x0800);
            s.waited(Duration::from_micros(500), Duration::from_micros(520));
        }
        s.delivered();
        s.error();
        let end = t0 + Duration::from_millis(500);
        assert!(s.due(end));
        let d = s.finish_window(
            end,
            Some(Duration::from_millis(50)),
            PollingMode::HighPerformance,
            Duration::from_micros(500),
            false,
            true,
            None,
            None,
        );
        assert_eq!(d.slot, 2);
        assert_eq!(d.polls_per_second, 2000.0);
        assert_eq!(
            d.poll_interval.p50_us, 510.0,
            "500 µs is in the 500–510 bucket"
        );
        assert_eq!(d.changes_per_second, 500.0);
        assert_eq!(d.packet_advance_per_second, 2200.0);
        assert_eq!(d.polls_skipping_packets, 100);
        assert_eq!(d.unmapped_button_bits, 0x0800);
        assert_eq!(d.call_errors, 1);
        assert_eq!(d.timer_late.max_us, 20.0);
        assert_eq!(d.thread_cpu_percent, Some(10.0));
        assert_eq!(d.target_interval_us, 500.0);
        // Totals survive the window; rates start over.
        let d2 = s.finish_window(
            end + Duration::from_millis(500),
            None,
            PollingMode::HighPerformance,
            Duration::from_micros(500),
            false,
            true,
            None,
            None,
        );
        assert_eq!((d2.polls_per_second, d2.total_polls), (0.0, 1000));
        assert_eq!(d2.thread_cpu_percent, None);
    }

    #[test]
    fn the_registry_holds_the_latest_summary_per_slot() {
        // Slot numbers above 3 never collide with a real connection's.
        let t0 = Instant::now();
        let mut s = PollStats::new(200, t0, None);
        let d = s.finish_window(
            t0 + PUBLISH_EVERY,
            None,
            PollingMode::Standard,
            Duration::from_millis(1),
            false,
            false,
            None,
            None,
        );
        publish(d.clone());
        assert_eq!(diagnostics(200), Some(d));
        clear(200);
        assert_eq!(diagnostics(200), None);
    }
}
