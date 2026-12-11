//! One XInput controller presented as a NEXUS input connection.
//!
//! [`XInputConnection::read_report`] polls `XInputGetState` at the current
//! [`PollingMode`]'s interval and returns as soon as the state differs from
//! the previous poll, so NEXUS processes each change as soon as it sees it.
//!
//! Polls are paced across calls, not just within one: a poll never starts
//! sooner than one interval after the previous poll began, however soon the
//! caller asks again. Without that, a caller that reads again straight after
//! each report (the device manager's reader thread does) polls as fast as it
//! can loop whenever the input keeps changing, whatever the mode: a busy
//! loop. The interval is the configured target, so Maximum still allows
//! 8,000 polls a second; it is never raised to a fixed cap.
//! While nothing changes, the unchanged state is delivered every
//! [`KEEPALIVE_INTERVAL`] anyway, so the engine can tell a controller held
//! still (still reporting) from one that stopped answering, the same way it
//! treats a DualSense's continuous 250 Hz reports.

use crate::api::{ApiError, BatteryInfo, Sample, SlotIdentity, XInputApi};
use crate::exclusion::{self, VirtualSlots};
use crate::polling::{polling_mode, PollScheduler, PollingMode};
use crate::report::{encode, FLAG_GUIDE_VALID, FLAG_REPEAT, REPORT_LEN};
use crate::stats::{self, PollStats};
use nexus_controller_core::{HidConnection, HidError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// An unchanged state is re-delivered this often: the DualSense's USB
/// report interval, so the engine's silence detection and statistics work
/// the same for both.
pub const KEEPALIVE_INTERVAL: Duration = Duration::from_millis(4);
/// How often the slot's USB identity is read again while connected.
pub const IDENTITY_RECHECK: Duration = Duration::from_millis(250);
/// Failed calls in a row (other than "not connected") that end the session.
pub const ERROR_LIMIT: u32 = 8;
/// Identity reads in a row that may fail (return nothing) before the
/// connection ends. A *different* identity ends it at once.
pub const IDENTITY_MISS_LIMIT: u32 = 3;
/// How often the battery state is read (diagnostics only).
pub const BATTERY_EVERY: Duration = Duration::from_secs(5);
/// A wait never shorter than this, so a slow XInput call can never turn the
/// loop into a busy spin.
pub const MIN_WAIT: Duration = Duration::from_micros(50);

/// Time and waiting for a connection. The real one uses Windows'
/// high-resolution waitable timer; tests use a fake clock.
pub trait Pacer: Send {
    fn now(&self) -> Instant;
    /// Blocks the calling thread for about `d`. Never spins.
    fn wait(&mut self, d: Duration);
    /// CPU time used by the calling thread so far, if the OS reports it.
    fn thread_cpu(&self) -> Option<Duration> {
        None
    }
}

/// `std::thread::sleep`, for platforms without a better timer.
#[derive(Debug, Default)]
pub struct SleepPacer;

impl Pacer for SleepPacer {
    fn now(&self) -> Instant {
        Instant::now()
    }
    fn wait(&mut self, d: Duration) {
        std::thread::sleep(d);
    }
}

pub struct XInputConnection {
    api: Arc<dyn XInputApi>,
    slot: u8,
    virtual_slots: VirtualSlots,
    expected: SlotIdentity,
    pacer: Box<dyn Pacer>,
    /// Fixed mode for tests; `None` follows the global setting.
    mode_override: Option<PollingMode>,
    guide: bool,
    scheduler: PollScheduler,
    last: Option<Sample>,
    /// When the most recent poll began: the next one starts one interval
    /// later, across `read_report` calls.
    last_poll: Option<Instant>,
    last_delivered: Option<Instant>,
    counter: u8,
    errors_in_row: u32,
    identity_misses: u32,
    /// The virtual-slot mask under which this slot was flagged and XInput
    /// still identified the expected controller: the flag was wrong, so it
    /// isn't checked again until the mask changes.
    flag_overruled: Option<u8>,
    next_identity_check: Instant,
    next_battery: Instant,
    battery: Option<BatteryInfo>,
    stats: PollStats,
}

impl XInputConnection {
    pub fn new(
        api: Arc<dyn XInputApi>,
        slot: u8,
        expected: SlotIdentity,
        pacer: Box<dyn Pacer>,
        virtual_slots: VirtualSlots,
    ) -> Self {
        let now = pacer.now();
        let guide = api.guide_supported();
        let stats = PollStats::new(slot, now, pacer.thread_cpu());
        Self {
            api,
            slot,
            virtual_slots,
            expected,
            pacer,
            mode_override: None,
            guide,
            scheduler: PollScheduler::default(),
            last: None,
            last_poll: None,
            last_delivered: None,
            counter: 0,
            errors_in_row: 0,
            identity_misses: 0,
            flag_overruled: None,
            next_identity_check: now + IDENTITY_RECHECK,
            next_battery: now,
            battery: None,
            stats,
        }
    }

    /// Uses `mode` regardless of the global setting.
    pub fn with_mode(mut self, mode: PollingMode) -> Self {
        self.mode_override = Some(mode);
        self
    }

    pub fn slot(&self) -> u8 {
        self.slot
    }

    /// When the next poll may start, if that is still ahead of `now`: one
    /// interval (of the current mode) after the previous poll began. `None`
    /// means poll now (also before the first poll).
    fn next_poll_due(&self, now: Instant) -> Option<Instant> {
        let due = self.last_poll? + self.scheduler.interval(self.mode(), now);
        (due > now).then_some(due)
    }

    fn mode(&self) -> PollingMode {
        self.mode_override.unwrap_or_else(polling_mode)
    }

    fn publish_if_due(&mut self, now: Instant) {
        if !self.stats.due(now) {
            return;
        }
        if now >= self.next_battery {
            self.next_battery = now + BATTERY_EVERY;
            self.battery = self.api.battery(self.slot);
        }
        let mode = self.mode();
        let d = self.stats.finish_window(
            now,
            self.pacer.thread_cpu(),
            mode,
            self.scheduler.interval(mode, now),
            mode == PollingMode::Automatic && self.scheduler.active(now),
            self.guide,
            Some(self.expected),
            self.battery,
        );
        stats::publish(d);
    }

    /// One poll. `Ok(Some(n))`: a report of `n` bytes is in `buf`.
    fn poll_once(&mut self, buf: &mut [u8]) -> Result<Option<usize>, HidError> {
        let mask = self.virtual_slots.mask();
        if mask & (1 << self.slot) != 0 && self.flag_overruled != Some(mask) {
            // The engine reports one of NEXUS's virtual controllers in this
            // slot. Check now rather than at the next periodic re-check: stop
            // unless XInput still identifies the controller opened here, in
            // which case the report is wrong (exclusion layer 2).
            let identity = self.api.identity(self.slot);
            if identity != Some(self.expected) || exclusion::flag_applies(identity.as_ref()) {
                return Err(HidError::Disconnected);
            }
            self.flag_overruled = Some(mask);
        }
        let t0 = self.pacer.now();
        let result = self.api.state(self.slot);
        let t1 = self.pacer.now();
        self.stats.poll(t0, t1.saturating_duration_since(t0));
        let sample = match result {
            Ok(s) => s,
            Err(ApiError::NotConnected) => return Err(HidError::Disconnected),
            Err(ApiError::Failed(code)) => {
                self.stats.error();
                self.errors_in_row += 1;
                if self.errors_in_row >= ERROR_LIMIT {
                    return Err(HidError::Io(format!(
                        "XInput slot {} failed {} times in a row (Windows error {code})",
                        self.slot, self.errors_in_row
                    )));
                }
                return Ok(None);
            }
        };
        self.errors_in_row = 0;
        if t1 >= self.next_identity_check {
            match self.api.identity(self.slot) {
                Some(id) if id == self.expected => {
                    self.identity_misses = 0;
                    self.next_identity_check = t1 + IDENTITY_RECHECK;
                }
                // Another device took the slot: never read something NEXUS
                // did not identify.
                Some(_) => return Err(HidError::Disconnected),
                // The (undocumented) identity call failed. Don't pass on a
                // sample from an unconfirmed slot; ask again on the next
                // poll, and give up after a few failures in a row.
                None => {
                    self.identity_misses += 1;
                    if self.identity_misses >= IDENTITY_MISS_LIMIT {
                        return Err(HidError::Disconnected);
                    }
                    return Ok(None);
                }
            }
        }
        let (changed, advance) = match self.last {
            Some(prev) => (
                prev.pad != sample.pad,
                sample.packet.wrapping_sub(prev.packet),
            ),
            None => (true, 0),
        };
        self.stats.sample(advance, changed, sample.pad.buttons);
        self.scheduler.observe(changed, t1);
        self.last = Some(sample);
        let keepalive_due = self
            .last_delivered
            .is_none_or(|t| t1.saturating_duration_since(t) >= KEEPALIVE_INTERVAL);
        if !changed && !keepalive_due {
            return Ok(None);
        }
        self.counter = self.counter.wrapping_add(1);
        let mut flags = 0;
        if !changed {
            flags |= FLAG_REPEAT;
        }
        if self.guide {
            flags |= FLAG_GUIDE_VALID;
        }
        let n = encode(buf, self.slot, self.counter, flags, &sample);
        self.last_delivered = Some(t1);
        self.stats.delivered();
        Ok(Some(n))
    }
}

impl HidConnection for XInputConnection {
    fn read_report(&mut self, buf: &mut [u8], timeout: Duration) -> Result<usize, HidError> {
        if buf.len() < REPORT_LEN {
            return Err(HidError::Io(format!(
                "report buffer of {} bytes is shorter than {REPORT_LEN}",
                buf.len()
            )));
        }
        let start = self.pacer.now();
        let deadline = start
            .checked_add(timeout)
            .unwrap_or(start + Duration::from_secs(3600));
        loop {
            let now = self.pacer.now();
            // Keep a steady cadence: the next poll is one interval after the
            // previous one began (in this call or an earlier one), not after
            // it ended, and not as soon as the caller asks.
            if let Some(due) = self.next_poll_due(now) {
                if now >= deadline {
                    self.publish_if_due(now);
                    return Ok(0);
                }
                let wait = due
                    .saturating_duration_since(now)
                    .max(MIN_WAIT)
                    .min(deadline.saturating_duration_since(now));
                self.pacer.wait(wait);
                let after = self.pacer.now();
                self.stats
                    .waited(wait, after.saturating_duration_since(now));
                continue;
            }
            self.last_poll = Some(now);
            let got = self.poll_once(buf)?;
            let after = self.pacer.now();
            self.publish_if_due(after);
            if let Some(n) = got {
                return Ok(n);
            }
            if after >= deadline {
                return Ok(0);
            }
        }
    }

    fn get_feature_report(&mut self, _buf: &mut [u8]) -> Result<usize, HidError> {
        Err(HidError::Unsupported(
            "XInput controllers have no feature reports".into(),
        ))
    }
}

impl Drop for XInputConnection {
    fn drop(&mut self) {
        stats::clear(self.slot);
    }
}

/// A fake clock for tests: `wait` advances time instantly and runs a hook,
/// so tests can change the controller at exact moments.
#[cfg(any(test, feature = "test-support"))]
pub mod fake {
    use super::*;
    use std::sync::Mutex;

    pub type WaitHook = Box<dyn FnMut(Instant) + Send>;

    #[derive(Clone)]
    pub struct FakeClock {
        pub now: Arc<Mutex<Instant>>,
        pub waits: Arc<Mutex<Vec<Duration>>>,
    }

    impl Default for FakeClock {
        fn default() -> Self {
            Self::new()
        }
    }

    impl FakeClock {
        pub fn new() -> Self {
            Self {
                now: Arc::new(Mutex::new(Instant::now())),
                waits: Arc::new(Mutex::new(Vec::new())),
            }
        }
        pub fn advance(&self, d: Duration) {
            *self.now.lock().unwrap() += d;
        }
        pub fn get(&self) -> Instant {
            *self.now.lock().unwrap()
        }
    }

    pub struct FakePacer {
        pub clock: FakeClock,
        /// Extra time every wait takes beyond what was asked (timer lateness).
        pub late: Duration,
        /// Runs after every wait with the new time (to script input).
        pub hook: Option<WaitHook>,
    }

    impl FakePacer {
        pub fn new(clock: FakeClock) -> Self {
            Self {
                clock,
                late: Duration::ZERO,
                hook: None,
            }
        }
    }

    impl Pacer for FakePacer {
        fn now(&self) -> Instant {
            self.clock.get()
        }
        fn wait(&mut self, d: Duration) {
            self.clock.waits.lock().unwrap().push(d);
            self.clock.advance(d + self.late);
            let now = self.clock.get();
            if let Some(h) = self.hook.as_mut() {
                h(now);
            }
        }
        fn thread_cpu(&self) -> Option<Duration> {
            Some(Duration::ZERO)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{FakeClock, FakePacer};
    use super::*;
    use crate::api::scripted::ScriptedXInput;
    use crate::api::Gamepad;
    use crate::polling::{MAXIMUM_INTERVAL, STANDARD_INTERVAL};
    use crate::report::{bits, decode};
    use crate::VENDOR_ID_GAMESIR;

    const PID: u16 = 0x1100;

    fn ident() -> SlotIdentity {
        SlotIdentity {
            vendor_id: VENDOR_ID_GAMESIR,
            product_id: PID,
            revision: 0x0100,
        }
    }

    /// A connection on slot `slot` (tests use slot 1 or 2 so they never
    /// collide with each other's global statistics on slot numbers).
    fn setup(slot: u8, mode: PollingMode) -> (Arc<ScriptedXInput>, FakeClock, XInputConnection) {
        let (api, clock, conn, _) = setup_with_slots(slot, mode);
        (api, clock, conn)
    }

    fn setup_with_slots(
        slot: u8,
        mode: PollingMode,
    ) -> (
        Arc<ScriptedXInput>,
        FakeClock,
        XInputConnection,
        VirtualSlots,
    ) {
        let api = Arc::new(ScriptedXInput::new());
        api.plug(slot, VENDOR_ID_GAMESIR, PID);
        let clock = FakeClock::new();
        let slots = VirtualSlots::new();
        let conn = XInputConnection::new(
            api.clone(),
            slot,
            ident(),
            Box::new(FakePacer::new(clock.clone())),
            slots.clone(),
        )
        .with_mode(mode);
        (api, clock, conn, slots)
    }

    fn read(
        c: &mut XInputConnection,
        timeout: Duration,
    ) -> Result<Option<crate::report::Decoded>, HidError> {
        let mut buf = [0u8; 128];
        let n = c.read_report(&mut buf, timeout)?;
        Ok((n > 0).then(|| decode(&buf[..n]).unwrap()))
    }

    #[test]
    fn the_first_read_delivers_the_current_state_at_once() {
        let (api, clock, mut c) = setup(1, PollingMode::Maximum);
        api.press(
            1,
            Gamepad {
                buttons: bits::A,
                ..Default::default()
            },
        );
        let t0 = clock.get();
        let d = read(&mut c, Duration::from_millis(100)).unwrap().unwrap();
        assert_eq!(d.sample.pad.buttons, bits::A);
        assert_eq!(d.slot, 1);
        assert_eq!(d.flags & FLAG_REPEAT, 0);
        assert_ne!(d.flags & FLAG_GUIDE_VALID, 0);
        assert_eq!(clock.get(), t0, "no wait before the first poll");
    }

    #[test]
    fn a_change_is_delivered_on_the_next_poll() {
        let (api, clock, mut c) = setup(1, PollingMode::Maximum);
        read(&mut c, Duration::ZERO).unwrap().unwrap();
        // Press A 300 µs from now; the connection polls every 125 µs.
        let press_at = clock.get() + Duration::from_micros(300);
        let api2 = api.clone();
        let mut pacer = FakePacer::new(clock.clone());
        pacer.hook = Some(Box::new(move |now| {
            if now >= press_at {
                api2.press(
                    1,
                    Gamepad {
                        buttons: bits::B,
                        ..Default::default()
                    },
                );
            }
        }));
        c.pacer = Box::new(pacer);
        let d = read(&mut c, Duration::from_millis(100)).unwrap().unwrap();
        assert_eq!(d.sample.pad.buttons, bits::B);
        let seen_after = clock.get().saturating_duration_since(press_at);
        assert!(
            seen_after <= MAXIMUM_INTERVAL,
            "seen {seen_after:?} after the press"
        );
    }

    #[test]
    fn press_and_release_are_two_separate_reports() {
        let (api, _clock, mut c) = setup(2, PollingMode::Standard);
        read(&mut c, Duration::ZERO).unwrap();
        api.press(
            2,
            Gamepad {
                buttons: bits::X,
                ..Default::default()
            },
        );
        let down = read(&mut c, Duration::from_millis(10)).unwrap().unwrap();
        api.press(2, Gamepad::default());
        let up = read(&mut c, Duration::from_millis(10)).unwrap().unwrap();
        assert_eq!(
            (down.sample.pad.buttons, up.sample.pad.buttons),
            (bits::X, 0)
        );
        assert_eq!(
            up.counter,
            down.counter.wrapping_add(1),
            "nothing in between"
        );
        assert_eq!(up.flags & FLAG_REPEAT, 0);
    }

    #[test]
    fn an_unchanged_state_is_repeated_every_keepalive_interval() {
        let (_api, clock, mut c) = setup(1, PollingMode::Standard);
        let first = read(&mut c, Duration::ZERO).unwrap().unwrap();
        let t = clock.get();
        let again = read(&mut c, Duration::from_millis(100)).unwrap().unwrap();
        assert_ne!(again.flags & FLAG_REPEAT, 0, "marked as a repeat");
        assert_eq!(again.sample, first.sample);
        let gap = clock.get() - t;
        assert!(
            gap >= KEEPALIVE_INTERVAL && gap < KEEPALIVE_INTERVAL + STANDARD_INTERVAL,
            "{gap:?}"
        );
    }

    #[test]
    fn a_short_timeout_with_nothing_new_returns_zero() {
        let (_api, clock, mut c) = setup(1, PollingMode::Standard);
        read(&mut c, Duration::ZERO).unwrap();
        let t = clock.get();
        assert_eq!(read(&mut c, Duration::from_micros(1500)).unwrap(), None);
        assert!(clock.get() - t >= Duration::from_micros(1500));
        assert_eq!(
            read(&mut c, Duration::ZERO).unwrap(),
            None,
            "zero timeout polls once"
        );
    }

    #[test]
    fn unplugging_ends_the_session_as_removed() {
        let (api, _clock, mut c) = setup(1, PollingMode::Maximum);
        read(&mut c, Duration::ZERO).unwrap();
        api.unplug(1);
        assert!(matches!(
            read(&mut c, Duration::from_millis(5)),
            Err(HidError::Disconnected)
        ));
    }

    #[test]
    fn isolated_errors_are_tolerated_and_a_run_of_them_ends_the_session() {
        let (api, _clock, mut c) = setup(1, PollingMode::Maximum);
        read(&mut c, Duration::ZERO).unwrap();
        api.set(1, |s| s.error = Some(1460));
        for _ in 0..ERROR_LIMIT - 1 {
            assert_eq!(read(&mut c, Duration::ZERO).unwrap(), None);
        }
        api.set(1, |s| s.error = None);
        assert_eq!(
            read(&mut c, Duration::ZERO).unwrap(),
            None,
            "recovered, counter reset"
        );
        api.set(1, |s| s.error = Some(1460));
        let err = read(&mut c, Duration::from_millis(50)).unwrap_err();
        assert!(
            matches!(err, HidError::Io(ref m) if m.contains("1460")),
            "{err:?}"
        );
    }

    #[test]
    fn a_different_device_in_the_slot_is_never_read() {
        let (api, clock, mut c) = setup(1, PollingMode::Maximum);
        read(&mut c, Duration::ZERO).unwrap();
        // The slot is taken over by an Xbox 360-compatible pad (e.g. a
        // virtual one) between two polls.
        api.plug(1, 0x045E, 0x028E);
        api.press(
            1,
            Gamepad {
                buttons: bits::Y,
                ..Default::default()
            },
        );
        clock.advance(IDENTITY_RECHECK);
        assert!(matches!(
            read(&mut c, Duration::from_millis(1)),
            Err(HidError::Disconnected)
        ));
    }

    #[test]
    fn a_failed_identity_read_is_retried_and_its_sample_held_back() {
        let (api, clock, mut c) = setup(2, PollingMode::Maximum);
        read(&mut c, Duration::ZERO).unwrap();
        let id = api.slots.lock().unwrap()[2].identity;
        api.set(2, |s| s.identity = None);
        api.press(
            2,
            Gamepad {
                buttons: bits::B,
                ..Default::default()
            },
        );
        clock.advance(IDENTITY_RECHECK);
        // One failed identity read: nothing passed on, still connected.
        assert!(read(&mut c, Duration::ZERO).unwrap().is_none());
        // The identity is back: the held-back change is delivered.
        api.set(2, |s| s.identity = id);
        let mut buf = [0u8; REPORT_LEN];
        let n = c.read_report(&mut buf, Duration::from_millis(1)).unwrap();
        assert_eq!(n, REPORT_LEN);
        assert_eq!(decode(&buf).unwrap().sample.pad.buttons, bits::B);
        // Failing again and again ends the connection.
        api.set(2, |s| s.identity = None);
        clock.advance(IDENTITY_RECHECK);
        let mut ended = false;
        // Polls are paced (one per interval), so give each read time to poll.
        for _ in 0..IDENTITY_MISS_LIMIT {
            if matches!(
                read(&mut c, Duration::from_millis(1)),
                Err(HidError::Disconnected)
            ) {
                ended = true;
                break;
            }
        }
        assert!(ended);
    }

    #[test]
    fn a_slot_flagged_as_nexus_virtual_and_taken_by_another_device_stops_at_once() {
        let (api, _clock, mut c, slots) = setup_with_slots(3, PollingMode::Maximum);
        read(&mut c, Duration::ZERO).unwrap();
        // NEXUS's virtual controller took the slot between two polls, and
        // the engine reports it there: stop now, not at the periodic
        // identity re-check (the fake clock does not move).
        api.plug(3, 0x045E, 0x028E);
        slots.set(0b1000);
        let r = read(&mut c, Duration::from_millis(1));
        assert!(matches!(r, Err(HidError::Disconnected)), "{r:?}");
    }

    #[test]
    fn a_flagged_slot_whose_identity_is_not_reported_stops_at_once() {
        let (api, _clock, mut c, slots) = setup_with_slots(3, PollingMode::Maximum);
        read(&mut c, Duration::ZERO).unwrap();
        api.set(3, |s| s.identity = None);
        slots.set(0b1000);
        let r = read(&mut c, Duration::from_millis(1));
        assert!(matches!(r, Err(HidError::Disconnected)), "{r:?}");
    }

    #[test]
    fn a_wrong_virtual_slot_report_never_stops_the_gamesir_in_that_slot() {
        // ViGEmBus reported "player 1" (slot 0) for NEXUS's virtual
        // controller, but slot 0 is this GameSir: XInput still identifies
        // it, so it keeps being read.
        let (api, clock, mut c, slots) = setup_with_slots(0, PollingMode::Maximum);
        read(&mut c, Duration::ZERO).unwrap();
        slots.set(0b0001);
        for (i, buttons) in [bits::A, bits::B, bits::X, bits::Y].into_iter().enumerate() {
            api.press(
                0,
                Gamepad {
                    buttons,
                    ..Default::default()
                },
            );
            let d = read(&mut c, Duration::from_millis(5))
                .unwrap_or_else(|e| panic!("read {i}: {e}"))
                .expect("a report");
            assert_eq!(d.sample.pad.buttons, buttons);
            // Past the periodic identity re-check too.
            clock.advance(IDENTITY_RECHECK);
        }
        // The report changes (another virtual controller appears): checked
        // again, still the GameSir, still read.
        slots.set(0b0011);
        api.press(0, Gamepad::default());
        assert!(read(&mut c, Duration::from_millis(5)).unwrap().is_some());
        // The GameSir is unplugged: the connection ends as usual.
        api.unplug(0);
        assert!(matches!(
            read(&mut c, Duration::from_millis(5)),
            Err(HidError::Disconnected)
        ));
    }

    #[test]
    fn an_overruled_report_is_checked_again_when_it_changes() {
        let (api, _clock, mut c, slots) = setup_with_slots(3, PollingMode::Maximum);
        read(&mut c, Duration::ZERO).unwrap();
        slots.set(0b1000);
        api.press(
            3,
            Gamepad {
                buttons: bits::A,
                ..Default::default()
            },
        );
        assert!(read(&mut c, Duration::from_millis(5)).unwrap().is_some());
        // Another device takes the slot and the engine's report changes.
        api.plug(3, 0x045E, 0x028E);
        slots.set(0b1001);
        assert!(matches!(
            read(&mut c, Duration::from_millis(1)),
            Err(HidError::Disconnected)
        ));
    }

    use crate::polling::HIGH_PERFORMANCE_INTERVAL;
    use std::sync::atomic::Ordering::Relaxed;

    const FIXED_MODES: [(PollingMode, Duration); 3] = [
        (PollingMode::Standard, STANDARD_INTERVAL),
        (PollingMode::HighPerformance, HIGH_PERFORMANCE_INTERVAL),
        (PollingMode::Maximum, MAXIMUM_INTERVAL),
    ];

    /// A connection on `slot` whose fake clock runs the hook made by `hook`
    /// after every wait (to change the input at exact moments).
    fn setup_hooked(
        slot: u8,
        mode: PollingMode,
        hook: impl FnOnce(Arc<ScriptedXInput>, Instant) -> fake::WaitHook,
    ) -> (Arc<ScriptedXInput>, FakeClock, XInputConnection) {
        let api = Arc::new(ScriptedXInput::new());
        api.plug(slot, VENDOR_ID_GAMESIR, PID);
        let clock = FakeClock::new();
        let mut pacer = FakePacer::new(clock.clone());
        pacer.hook = Some(hook(api.clone(), clock.get()));
        let conn = XInputConnection::new(
            api.clone(),
            slot,
            ident(),
            Box::new(pacer),
            VirtualSlots::new(),
        )
        .with_mode(mode);
        (api, clock, conn)
    }

    #[test]
    fn sustained_changes_are_polled_once_per_interval_not_as_fast_as_the_caller_reads() {
        // The device manager reads again straight after every report. With
        // the input different on every poll, each read must still wait for
        // its poll to be due: one poll per interval, in every mode.
        for (mode, interval) in FIXED_MODES {
            let (api, clock, mut c) = setup(1, mode);
            read(&mut c, Duration::ZERO).unwrap().unwrap();
            let (t0, calls0) = (clock.get(), api.state_calls.load(Relaxed));
            clock.waits.lock().unwrap().clear();
            for i in 1..=200i16 {
                api.press(
                    1,
                    Gamepad {
                        thumb_lx: i,
                        ..Default::default()
                    },
                );
                let d = read(&mut c, Duration::from_millis(100)).unwrap().unwrap();
                assert_eq!(d.sample.pad.thumb_lx, i, "{mode:?}: every change delivered");
            }
            let polls = api.state_calls.load(Relaxed) - calls0;
            let elapsed = clock.get() - t0;
            assert_eq!(polls, 200, "{mode:?}: one poll per change, none wasted");
            assert_eq!(
                elapsed,
                interval * 200,
                "{mode:?}: exactly one interval apart"
            );
            let waits = clock.waits.lock().unwrap().clone();
            assert!(waits.iter().all(|w| *w == interval), "{mode:?}: {waits:?}");
        }
    }

    #[test]
    fn zero_timeout_reads_never_poll_before_the_next_poll_is_due() {
        // The device manager's stale-report skip reads with a zero timeout
        // until nothing comes back (up to 512 times). That must not become
        // a burst of polls while the input keeps changing.
        let (api, clock, mut c) = setup(1, PollingMode::Maximum);
        read(&mut c, Duration::ZERO).unwrap().unwrap();
        let (t0, calls0) = (clock.get(), api.state_calls.load(Relaxed));
        for i in 1..=512i16 {
            api.press(
                1,
                Gamepad {
                    thumb_lx: i,
                    ..Default::default()
                },
            );
            assert!(read(&mut c, Duration::ZERO).unwrap().is_none());
        }
        assert_eq!(
            api.state_calls.load(Relaxed),
            calls0,
            "no poll before it is due"
        );
        assert_eq!(clock.get(), t0, "and no waiting either");
        clock.advance(MAXIMUM_INTERVAL);
        let d = read(&mut c, Duration::ZERO).unwrap().unwrap();
        assert_eq!(d.sample.pad.thumb_lx, 512, "the newest state once due");
    }

    #[test]
    fn a_poll_that_is_already_due_happens_at_once() {
        // No latency is added when the caller comes back late (it was busy
        // processing): the overdue poll is made immediately.
        for (mode, interval) in FIXED_MODES {
            let (api, clock, mut c) = setup(1, mode);
            read(&mut c, Duration::ZERO).unwrap().unwrap();
            clock.advance(interval + Duration::from_micros(30));
            api.press(
                1,
                Gamepad {
                    buttons: bits::A,
                    ..Default::default()
                },
            );
            clock.waits.lock().unwrap().clear();
            let t = clock.get();
            let d = read(&mut c, Duration::from_millis(100)).unwrap().unwrap();
            assert_eq!(d.sample.pad.buttons, bits::A);
            assert_eq!(clock.get(), t, "{mode:?}: no wait");
            assert!(clock.waits.lock().unwrap().is_empty());
        }
    }

    /// Reads like the device manager for `run` of fake time while the input
    /// changes every 125 µs (a controller reporting at 8,000 Hz with a
    /// moving stick). Returns (polls, reports, waits).
    fn eight_khz_controller(mode: PollingMode, run: Duration) -> (u64, u64, Vec<Duration>) {
        let (api, clock, mut c) = setup_hooked(1, mode, |api, start| {
            let mut last = u128::MAX;
            Box::new(move |now| {
                let step = (now - start).as_nanos() / MAXIMUM_INTERVAL.as_nanos();
                if step != last {
                    last = step;
                    api.press(
                        1,
                        Gamepad {
                            thumb_lx: (step % 30_000) as i16,
                            ..Default::default()
                        },
                    );
                }
            })
        });
        let t0 = clock.get();
        let mut reports = 0;
        while clock.get() - t0 < run {
            if read(&mut c, Duration::from_millis(100)).unwrap().is_some() {
                reports += 1;
            }
        }
        let polls = api.state_calls.load(Relaxed);
        let waits = clock.waits.lock().unwrap().clone();
        (polls, reports, waits)
    }

    #[test]
    fn an_8khz_controller_is_polled_at_the_mode_rate_up_to_8000_a_second() {
        let run = Duration::from_millis(100);
        for (mode, interval) in FIXED_MODES
            .into_iter()
            .chain([(PollingMode::Automatic, MAXIMUM_INTERVAL)])
        {
            let (polls, reports, waits) = eight_khz_controller(mode, run);
            let expected = (run.as_micros() / interval.as_micros()) as u64;
            assert!(
                (expected..=expected + 1).contains(&polls),
                "{mode:?}: {polls} polls in 100 ms, expected {expected}"
            );
            // Every poll sees a new state: nothing is polled for nothing,
            // and Maximum (and Automatic while in use) keeps up with 8 kHz.
            assert!(
                reports + 1 >= polls,
                "{mode:?}: {reports} reports, {polls} polls"
            );
            assert!(
                waits.iter().all(|w| *w >= MIN_WAIT),
                "{mode:?}: a wait shorter than {MIN_WAIT:?} (spinning)"
            );
        }
    }

    #[test]
    fn an_idle_controller_is_polled_at_the_mode_rate_keep_alives_included() {
        // A keep-alive report used to be followed by an immediate extra
        // poll; now it waits its turn like any other.
        for (mode, interval) in FIXED_MODES {
            let (api, clock, mut c) = setup(1, mode);
            let t0 = clock.get();
            let mut reports = 0;
            while clock.get() - t0 < Duration::from_millis(100) {
                if read(&mut c, Duration::from_millis(100)).unwrap().is_some() {
                    reports += 1;
                }
            }
            let polls = api.state_calls.load(Relaxed);
            let expected = (100_000 / interval.as_micros()) as u64;
            assert!(
                (expected..=expected + 1).contains(&polls),
                "{mode:?}: {polls} polls in 100 ms, expected {expected}"
            );
            // The first state, then one keep-alive every 4 ms.
            let keepalives = (100 / KEEPALIVE_INTERVAL.as_millis()) as u64;
            assert!(
                (keepalives..=keepalives + 1).contains(&reports),
                "{mode:?}: {reports} reports"
            );
        }
    }

    #[test]
    fn a_mode_change_applies_to_the_next_poll() {
        let (api, clock, mut c) = setup(1, PollingMode::Standard);
        read(&mut c, Duration::ZERO).unwrap().unwrap();
        c.mode_override = Some(PollingMode::Maximum);
        api.press(
            1,
            Gamepad {
                buttons: bits::B,
                ..Default::default()
            },
        );
        let t = clock.get();
        read(&mut c, Duration::from_millis(5)).unwrap().unwrap();
        assert_eq!(clock.get() - t, MAXIMUM_INTERVAL, "not the old 1 ms");
    }

    #[test]
    fn polling_follows_the_mode_interval() {
        for (mode, interval) in [
            (PollingMode::Standard, STANDARD_INTERVAL),
            (
                PollingMode::HighPerformance,
                crate::polling::HIGH_PERFORMANCE_INTERVAL,
            ),
            (PollingMode::Maximum, MAXIMUM_INTERVAL),
        ] {
            let (api, clock, mut c) = setup(2, mode);
            read(&mut c, Duration::ZERO).unwrap();
            let calls = api.state_calls.load(std::sync::atomic::Ordering::Relaxed);
            clock.waits.lock().unwrap().clear();
            assert_eq!(read(&mut c, Duration::from_micros(3000)).unwrap(), None);
            let waits = clock.waits.lock().unwrap().clone();
            assert!(waits.iter().all(|w| *w <= interval), "{mode:?}: {waits:?}");
            let polls = api.state_calls.load(std::sync::atomic::Ordering::Relaxed) - calls;
            let expected = (3000 / interval.as_micros()) as u64;
            assert!(
                polls >= expected && polls <= expected + 1,
                "{mode:?}: {polls} polls in 3 ms, expected about {expected}"
            );
        }
    }

    #[test]
    fn automatic_polls_slowly_when_idle_and_fast_once_used() {
        let (api, clock, mut c) = setup(2, PollingMode::Automatic);
        read(&mut c, Duration::ZERO).unwrap(); // first state counts as a change
        clock.advance(crate::polling::AUTOMATIC_IDLE_AFTER);
        read(&mut c, Duration::ZERO).unwrap().unwrap(); // the keep-alive now due
        clock.waits.lock().unwrap().clear();
        read(&mut c, Duration::from_millis(2)).unwrap();
        assert!(clock
            .waits
            .lock()
            .unwrap()
            .iter()
            .all(|w| *w <= STANDARD_INTERVAL));
        assert!(
            clock
                .waits
                .lock()
                .unwrap()
                .iter()
                .any(|w| *w > MAXIMUM_INTERVAL),
            "idle: standard"
        );
        api.press(
            2,
            Gamepad {
                thumb_lx: 9000,
                ..Default::default()
            },
        );
        read(&mut c, Duration::from_millis(2)).unwrap().unwrap();
        clock.waits.lock().unwrap().clear();
        read(&mut c, Duration::from_millis(2)).unwrap();
        assert!(
            clock
                .waits
                .lock()
                .unwrap()
                .iter()
                .all(|w| *w <= MAXIMUM_INTERVAL),
            "active: maximum"
        );
    }

    #[test]
    fn a_late_timer_never_makes_the_loop_spin() {
        let (api, clock, mut c) = setup(2, PollingMode::Maximum);
        let mut p = FakePacer::new(clock.clone());
        p.late = Duration::from_micros(900); // a 1 ms-granularity timer
        c.pacer = Box::new(p);
        read(&mut c, Duration::ZERO).unwrap();
        let calls = api.state_calls.load(std::sync::atomic::Ordering::Relaxed);
        read(&mut c, Duration::from_millis(3)).unwrap();
        let polls = api.state_calls.load(std::sync::atomic::Ordering::Relaxed) - calls;
        assert!(polls <= 4, "{polls} polls in 3 ms with a 1 ms timer");
        assert!(clock
            .waits
            .lock()
            .unwrap()
            .iter()
            .all(|w| *w >= MIN_WAIT.min(Duration::from_micros(125))));
    }

    #[test]
    fn statistics_are_published_and_cleared_with_the_connection() {
        // Slot 0 is used by this test only: statistics are global per slot.
        let (api, clock, mut c) = setup(0, PollingMode::Standard);
        read(&mut c, Duration::ZERO).unwrap();
        let start = clock.get();
        while clock.get() - start <= stats::PUBLISH_EVERY {
            api.tick_packet(0);
            api.tick_packet(0);
            read(&mut c, Duration::from_millis(5)).unwrap();
        }
        let d = stats::diagnostics(0).expect("published");
        assert_eq!(d.mode, PollingMode::Standard);
        assert!(d.polls_per_second > 0.0);
        assert!(
            d.polls_skipping_packets > 0,
            "packet advanced by two between polls"
        );
        assert_eq!(d.identity, Some(ident()));
        drop(c);
        assert_eq!(stats::diagnostics(0), None);
    }

    #[test]
    fn nothing_is_allocated_per_poll() {
        // The report is written into the caller's buffer; the connection
        // holds no growable collections. Checked structurally: the encoded
        // report fits a stack buffer and read_report takes `&mut [u8]`.
        let (_api, _clock, mut c) = setup(2, PollingMode::Maximum);
        let mut buf = [0u8; REPORT_LEN];
        assert_eq!(c.read_report(&mut buf, Duration::ZERO).unwrap(), REPORT_LEN);
        let mut short = [0u8; REPORT_LEN - 1];
        assert!(c.read_report(&mut short, Duration::ZERO).is_err());
    }
}
