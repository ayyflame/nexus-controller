//! The 64-state ViGEmBus -> XInput delivery check, shared so every check in
//! the loopback workflow measures exactly the same way:
//! `vigem_delivery_check.rs` (this crate, a fresh standard pad) and
//! `vigem_identity_compare.rs` (nexus-xinput, which includes this file by
//! path and checks the pad it is loading, between polling modes).
//!
//! Each state is sent once and then, if XInput doesn't show it yet, sent
//! again every 4 ms for up to 250 ms (ViGEmBus drops an update if Windows'
//! Xbox driver isn't waiting for one at that instant; NEXUS's output re-sends
//! the same way). Per state: arrived after the first send, arrived only after
//! re-sending, or never arrived.
//!
//! Every result is printed and, when `NEXUS_DELIVERY_LOG` names a file,
//! appended to it as one tab-separated line for the workflow's verdict step:
//!
//! ```text
//! delivery <label> <sent> <first send> <after re-send> <never> <re-sends> <p50 us> <max us> <class>
//! ```
//!
//! `class` is `healthy` (nothing lost), `partial` (some states lost) or
//! `total-failure` (none arrived).
#![allow(dead_code)] // each includer uses part of it

use std::io::Write;
use std::time::{Duration, Instant};
use vigem_client::{XButtons, XGamepad};

/// States in the sequence.
pub const STATES: u16 = 64;
/// How long one state may take to show up (with re-sends).
pub const PER_STATE: Duration = Duration::from_millis(250);
/// Re-send spacing while a state hasn't shown up.
pub const RESEND_EVERY: Duration = Duration::from_millis(4);

/// State `i` of the sequence: every field differs from the neighbours, and
/// none is the neutral state a controller starts in.
pub fn state(i: u16) -> XGamepad {
    XGamepad {
        buttons: XButtons {
            raw: if i.is_multiple_of(2) { 0x1000 } else { 0x2000 }, // A, B
        },
        left_trigger: (i % 250) as u8 + 1,
        right_trigger: 250 - (i % 250) as u8,
        thumb_lx: (i as i16 + 1) * 400,
        thumb_ly: -(i as i16 + 1) * 300,
        thumb_rx: (i as i16) * 7,
        thumb_ry: 1000,
    }
}

#[derive(Debug, Default, Clone)]
pub struct Tally {
    pub first_send: u32,
    pub after_resend: u32,
    pub missed: u32,
    pub resends: u32,
    /// Send -> seen in XInput, sorted, for the states that arrived.
    pub latencies_us: Vec<u64>,
    pub took: Duration,
}

impl Tally {
    pub fn delivered(&self) -> u32 {
        self.first_send + self.after_resend
    }

    pub fn p50_us(&self) -> Option<u64> {
        self.latencies_us.get(self.latencies_us.len() / 2).copied()
    }

    pub fn max_us(&self) -> Option<u64> {
        self.latencies_us.last().copied()
    }

    /// `healthy`, `partial` or `total-failure`.
    pub fn class(&self) -> &'static str {
        if self.missed == 0 {
            "healthy"
        } else if self.delivered() == 0 {
            "total-failure"
        } else {
            "partial"
        }
    }

    /// Prints the result and appends it to `NEXUS_DELIVERY_LOG`.
    pub fn report(&self, label: &str) {
        let pct = |n: u32| 100.0 * f64::from(n) / f64::from(STATES);
        println!(
            "DELIVERY {label}: sent {STATES} states in {:.0} ms; arrived {} ({:.1} %): {} after the first send, {} only after re-sending ({} re-sends); never arrived {} ({:.1} %) [{}]",
            self.took.as_secs_f64() * 1e3,
            self.delivered(),
            pct(self.delivered()),
            self.first_send,
            self.after_resend,
            self.resends,
            self.missed,
            pct(self.missed),
            self.class(),
        );
        if let (Some(p50), Some(max)) = (self.p50_us(), self.max_us()) {
            println!("DELIVERY {label}: send -> XInput p50 {p50} us, max {max} us");
        }
        let opt = |v: Option<u64>| v.map_or("-".to_owned(), |v| v.to_string());
        append_log(&[
            "delivery",
            label,
            &STATES.to_string(),
            &self.first_send.to_string(),
            &self.after_resend.to_string(),
            &self.missed.to_string(),
            &self.resends.to_string(),
            &opt(self.p50_us()),
            &opt(self.max_us()),
            self.class(),
        ]);
    }
}

/// Appends one tab-separated line to `NEXUS_DELIVERY_LOG`, if set. A
/// failure to write is printed, never hidden, and fails nothing by itself.
pub fn append_log(fields: &[&str]) {
    let Ok(path) = std::env::var("NEXUS_DELIVERY_LOG") else {
        return;
    };
    let line = fields.join("\t");
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut f| writeln!(f, "{line}"));
    if let Err(e) = written {
        println!("could not append to {path}: {e}");
    }
}

/// Sends the sequence through `send` and reads each state back through
/// `read` (the pad's XInput slot; `None` when the slot can't be read).
/// `send` returns whether ViGEmBus accepted the update; a rejected first
/// send of a state panics (the caller's pad is unplugged by its destructor).
pub fn run(
    send: &mut dyn FnMut(&XGamepad) -> bool,
    read: &mut dyn FnMut() -> Option<XGamepad>,
) -> Tally {
    let mut t = Tally::default();
    let started = Instant::now();
    for i in 0..STATES {
        let want = state(i);
        let sent = Instant::now();
        assert!(send(&want), "ViGEmBus rejected an update");
        let mut last_send = sent;
        let arrived = loop {
            if read() == Some(want) {
                break Some(sent.elapsed());
            }
            if sent.elapsed() >= PER_STATE {
                break None;
            }
            if last_send.elapsed() >= RESEND_EVERY {
                let _ = send(&want);
                t.resends += 1;
                last_send = Instant::now();
            }
            std::thread::sleep(Duration::from_micros(500));
        };
        match arrived {
            // Shown before any re-send was needed.
            Some(_) if last_send == sent => t.first_send += 1,
            Some(_) => t.after_resend += 1,
            None => t.missed += 1,
        }
        if let Some(d) = arrived {
            t.latencies_us.push(d.as_micros() as u64);
        }
    }
    t.took = started.elapsed();
    t.latencies_us.sort_unstable();
    t
}
