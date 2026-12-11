//! The first report to a newly created virtual DualShock 4.
//!
//! On Windows, ViGEmBus can say a new DualShock 4 is ready
//! (`IOCTL_WAIT_DEVICE_READY` succeeds) while it still refuses reports with
//! `ERROR_NO_MORE_ITEMS` (259) for a few milliseconds. Measured on Windows 11
//! build 26300 with driver 1.21.442 (the driver ViGEmBus 1.22.0 also
//! installs): the first report was accepted 3 to 6 ms after "ready", after 2
//! to 4 refusals, in 5 of 5 runs. Xbox 360 targets do not do this.
//!
//! So only the *initial* neutral report is retried, and only on 259: every
//! 1 ms, for at most 100 ms. Any other error fails at once. Reports sent
//! after creation are not retried (normal report handling is unchanged).
//!
//! Generic over the error type and the clock so it is tested on every
//! platform without a driver; `vigem.rs` uses it with the real clock.

use std::time::{Duration, Instant};

/// Windows `ERROR_NO_MORE_ITEMS`: what ViGEmBus returns while a new
/// DualShock 4 does not accept reports yet.
pub const ERROR_NO_MORE_ITEMS: u32 = 259;
/// Wait between attempts.
pub const RETRY_INTERVAL: Duration = Duration::from_millis(1);
/// Give up once this long has passed since the first attempt.
pub const RETRY_TIMEOUT: Duration = Duration::from_millis(100);

/// Time source for [`send_first_report`].
pub trait Clock {
    /// Time since the first attempt.
    fn elapsed(&self) -> Duration;
    fn sleep(&mut self, d: Duration);
}

/// The real clock: starts when created.
pub struct SystemClock(Instant);

impl SystemClock {
    pub fn start() -> Self {
        SystemClock(Instant::now())
    }
}

impl Clock for SystemClock {
    fn elapsed(&self) -> Duration {
        self.0.elapsed()
    }
    fn sleep(&mut self, d: Duration) {
        std::thread::sleep(d);
    }
}

/// Sends the first report, retrying while `not_ready` says the error is the
/// transient "not ready yet" one. Returns how many retries were needed, or
/// the error that ended it: an unrelated error at once, or the last
/// not-ready error once [`RETRY_TIMEOUT`] has passed.
pub fn send_first_report<E>(
    mut send: impl FnMut() -> Result<(), E>,
    not_ready: impl Fn(&E) -> bool,
    clock: &mut impl Clock,
) -> Result<u32, E> {
    let mut retries = 0;
    loop {
        match send() {
            Ok(()) => return Ok(retries),
            Err(e) if not_ready(&e) && clock.elapsed() < RETRY_TIMEOUT => {
                clock.sleep(RETRY_INTERVAL);
                retries += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stand-in for `vigem_client::Error`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum FakeError {
        Win(u32),
        NotPluggedIn,
    }

    fn not_ready(e: &FakeError) -> bool {
        *e == FakeError::Win(ERROR_NO_MORE_ITEMS)
    }

    /// Time only moves when the code under test sleeps.
    #[derive(Default)]
    struct FakeClock {
        now: Duration,
        sleeps: Vec<Duration>,
    }

    impl Clock for FakeClock {
        fn elapsed(&self) -> Duration {
            self.now
        }
        fn sleep(&mut self, d: Duration) {
            self.now += d;
            self.sleeps.push(d);
        }
    }

    /// A driver that returns `script` in order, then succeeds.
    fn driver(
        script: Vec<FakeError>,
    ) -> (
        impl FnMut() -> Result<(), FakeError>,
        std::rc::Rc<std::cell::Cell<u32>>,
    ) {
        let calls = std::rc::Rc::new(std::cell::Cell::new(0u32));
        let c = calls.clone();
        let mut script = script.into_iter();
        let send = move || {
            c.set(c.get() + 1);
            match script.next() {
                Some(e) => Err(e),
                None => Ok(()),
            }
        };
        (send, calls)
    }

    #[test]
    fn settings_are_1_ms_and_100_ms() {
        assert_eq!(RETRY_INTERVAL, Duration::from_millis(1));
        assert_eq!(RETRY_TIMEOUT, Duration::from_millis(100));
        assert_eq!(ERROR_NO_MORE_ITEMS, 259);
    }

    #[test]
    fn immediate_success_sends_once_and_never_waits() {
        let (send, calls) = driver(vec![]);
        let mut clock = FakeClock::default();
        assert_eq!(send_first_report(send, not_ready, &mut clock), Ok(0));
        assert_eq!(calls.get(), 1);
        assert!(clock.sleeps.is_empty());
    }

    #[test]
    fn transient_not_ready_is_retried_every_ms_until_accepted() {
        // What Windows did: 2 to 4 refusals, then accepted.
        let (send, calls) = driver(vec![FakeError::Win(ERROR_NO_MORE_ITEMS); 4]);
        let mut clock = FakeClock::default();
        assert_eq!(send_first_report(send, not_ready, &mut clock), Ok(4));
        assert_eq!(calls.get(), 5);
        assert_eq!(clock.sleeps, vec![Duration::from_millis(1); 4]);
    }

    #[test]
    fn gives_up_after_100_ms_with_the_not_ready_error() {
        let (send, calls) = driver(vec![FakeError::Win(ERROR_NO_MORE_ITEMS); 10_000]);
        let mut clock = FakeClock::default();
        assert_eq!(
            send_first_report(send, not_ready, &mut clock),
            Err(FakeError::Win(ERROR_NO_MORE_ITEMS))
        );
        // Attempts at 0, 1, ..., 100 ms: the one at 100 ms is the last.
        assert_eq!(calls.get(), 101);
        assert_eq!(clock.now, RETRY_TIMEOUT);
        assert!(clock.sleeps.iter().all(|d| *d == RETRY_INTERVAL));
    }

    #[test]
    fn gives_up_on_time_even_if_sleeps_overshoot() {
        // A slow clock (each 1 ms sleep takes 16 ms) still stops by 100 ms.
        struct Slow(Duration);
        impl Clock for Slow {
            fn elapsed(&self) -> Duration {
                self.0
            }
            fn sleep(&mut self, _: Duration) {
                self.0 += Duration::from_millis(16);
            }
        }
        let (send, calls) = driver(vec![FakeError::Win(ERROR_NO_MORE_ITEMS); 10_000]);
        let mut clock = Slow(Duration::ZERO);
        assert!(send_first_report(send, not_ready, &mut clock).is_err());
        // 0, 16, ..., 96 ms are under 100 ms (7 retries); the attempt at 112 ms ends it.
        assert_eq!(calls.get(), 8);
    }

    #[test]
    fn unrelated_error_fails_at_once() {
        for e in [
            FakeError::Win(31),
            FakeError::Win(1167),
            FakeError::NotPluggedIn,
        ] {
            let (send, calls) = driver(vec![e]);
            let mut clock = FakeClock::default();
            assert_eq!(send_first_report(send, not_ready, &mut clock), Err(e));
            assert_eq!(calls.get(), 1, "{e:?} must not be retried");
            assert!(clock.sleeps.is_empty());
        }
    }

    #[test]
    fn unrelated_error_after_not_ready_still_fails_at_once() {
        let (send, calls) = driver(vec![
            FakeError::Win(ERROR_NO_MORE_ITEMS),
            FakeError::Win(ERROR_NO_MORE_ITEMS),
            FakeError::Win(31),
        ]);
        let mut clock = FakeClock::default();
        assert_eq!(
            send_first_report(send, not_ready, &mut clock),
            Err(FakeError::Win(31))
        );
        assert_eq!(calls.get(), 3);
        assert_eq!(clock.sleeps.len(), 2);
    }
}
