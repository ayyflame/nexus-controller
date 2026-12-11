//! Real-time measurement of the XInput polling loop (no Windows, no
//! controller): a stand-in XInput API, the real `XInputConnection` with
//! `SleepPacer`, and a reader loop shaped like the device manager's
//! (`read_report` with a 100 ms timeout, then the same zero-timeout reads
//! its stale-report skip makes every 8 ms). Prints polls per second,
//! reports per second and the reader thread's CPU time for each mode and
//! three kinds of input:
//!
//! - `every-poll`: the state differs on every `XInputGetState` call (worst
//!   case; what the Windows stand-in test produces);
//! - `8kHz`: the state changes every 125 µs of real time, like a controller
//!   reporting at 8,000 Hz with a moving stick;
//! - `idle`: the state never changes.
//!
//! Timing depends on the machine and its scheduler, so it is `#[ignore]`d and
//! only asserts the bound the scheduler promises: never more polls than one
//! per interval (with a small allowance for the first poll). CPU time is read
//! from `/proc/thread-self/schedstat` on Linux and printed only.
//!
//! ```text
//! cargo test --release -p nexus-xinput --test polling_load -- --ignored --nocapture --test-threads=1
//! ```

use nexus_controller_core::HidConnection;
use nexus_xinput::api::{
    ApiError, BatteryInfo, Gamepad, Sample, SlotIdentity, UsbDevice, XInputApi,
};
use nexus_xinput::connection::{SleepPacer, XInputConnection};
use nexus_xinput::polling::{HIGH_PERFORMANCE_INTERVAL, MAXIMUM_INTERVAL, STANDARD_INTERVAL};
use nexus_xinput::{PollingMode, VirtualSlots, VENDOR_ID_GAMESIR};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
enum Input {
    EveryPoll,
    Rate8k,
    Idle,
}

struct Stand {
    input: Input,
    start: Instant,
    calls: AtomicU64,
}

impl XInputApi for Stand {
    fn check(&self) -> Result<(), String> {
        Ok(())
    }
    fn state(&self, _: u8) -> Result<Sample, ApiError> {
        let n = self.calls.fetch_add(1, Ordering::Relaxed);
        let step = match self.input {
            Input::EveryPoll => n,
            Input::Rate8k => (self.start.elapsed().as_nanos() / 125_000) as u64,
            Input::Idle => 0,
        };
        Ok(Sample {
            packet: step as u32,
            pad: Gamepad {
                thumb_lx: (step % 30_000) as i16,
                ..Default::default()
            },
        })
    }
    fn guide_supported(&self) -> bool {
        true
    }
    fn identity(&self, _: u8) -> Option<SlotIdentity> {
        Some(SlotIdentity {
            vendor_id: VENDOR_ID_GAMESIR,
            product_id: 0x1022,
            revision: 0x0100,
        })
    }
    fn battery(&self, _: u8) -> Option<BatteryInfo> {
        None
    }
    fn usb_devices(&self, _: u16) -> Vec<UsbDevice> {
        Vec::new()
    }
}

/// CPU time of the calling thread so far (Linux), in nanoseconds.
fn thread_cpu_ns() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
    s.split_whitespace().next()?.parse().ok()
}

fn interval(mode: PollingMode) -> Duration {
    match mode {
        PollingMode::Standard => STANDARD_INTERVAL,
        PollingMode::HighPerformance => HIGH_PERFORMANCE_INTERVAL,
        // Automatic is at Maximum while the input changes.
        PollingMode::Maximum | PollingMode::Automatic => MAXIMUM_INTERVAL,
    }
}

struct Measured {
    polls_per_s: f64,
    reports_per_s: f64,
    cpu_percent: Option<f64>,
}

fn measure(mode: PollingMode, input: Input, run: Duration) -> Measured {
    let api = Arc::new(Stand {
        input,
        start: Instant::now(),
        calls: AtomicU64::new(0),
    });
    let slot = 3;
    let mut conn = XInputConnection::new(
        api.clone(),
        slot,
        api.identity(slot).unwrap(),
        Box::new(SleepPacer),
        VirtualSlots::new(),
    )
    .with_mode(mode);
    let mut buf = [0u8; 64];
    let mut reports = 0u64;
    let cpu0 = thread_cpu_ns();
    let t0 = Instant::now();
    let mut next_skip = t0 + Duration::from_millis(8);
    while t0.elapsed() < run {
        if conn
            .read_report(&mut buf, Duration::from_millis(100))
            .unwrap()
            > 0
        {
            reports += 1;
        }
        // The device manager's stale-report skip: zero-timeout reads until
        // nothing is returned (capped as there).
        if Instant::now() >= next_skip {
            next_skip = Instant::now() + Duration::from_millis(8);
            for _ in 0..512 {
                if conn.read_report(&mut buf, Duration::ZERO).unwrap() == 0 {
                    break;
                }
                reports += 1;
            }
        }
    }
    let secs = t0.elapsed().as_secs_f64();
    let cpu = thread_cpu_ns().zip(cpu0).map(|(b, a)| (b - a) as f64 / 1e9);
    Measured {
        polls_per_s: api.calls.load(Ordering::Relaxed) as f64 / secs,
        reports_per_s: reports as f64 / secs,
        cpu_percent: cpu.map(|c| 100.0 * c / secs),
    }
}

#[test]
#[ignore = "real-time measurement; run explicitly"]
fn polling_rate_and_cpu_per_mode_and_input() {
    let run = Duration::from_secs(2);
    let mut over = Vec::new();
    for input in [Input::EveryPoll, Input::Rate8k, Input::Idle] {
        for mode in [
            PollingMode::Standard,
            PollingMode::HighPerformance,
            PollingMode::Maximum,
            PollingMode::Automatic,
        ] {
            let m = measure(mode, input, run);
            let limit = 1.0 / interval(mode).as_secs_f64();
            println!(
                "POLL-LOAD {:<10} {:<16} polls/s {:>8.0} (limit {:>5.0})  reports/s {:>8.0}  reader CPU {}",
                format!("{input:?}"),
                mode.as_str(),
                m.polls_per_s,
                limit,
                m.reports_per_s,
                m.cpu_percent
                    .map_or("n/a".to_string(), |c| format!("{c:.1}%"))
            );
            // One poll per interval at most (2 % allowance for the first
            // poll and rounding). Idle Automatic runs at Standard's pace,
            // which is below the Maximum limit used here.
            if m.polls_per_s > limit * 1.02 {
                over.push(format!(
                    "{input:?}/{}: {:.0} > {limit:.0}",
                    mode.as_str(),
                    m.polls_per_s
                ));
            }
        }
    }
    assert!(
        over.is_empty(),
        "polled faster than the mode's interval: {over:?}"
    );
}
