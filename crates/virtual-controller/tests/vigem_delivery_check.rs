//! Does ViGEmBus deliver updates to XInput on this machine right now?
//!
//! A short ViGEmBus-only check, no NEXUS input or output code: one virtual
//! Xbox 360 controller with the standard Microsoft identity (045E:028E, what
//! NEXUS's own output uses), a known sequence of states sent through
//! ViGEmBus, each read back through `XInputGetState`, the API games use.
//!
//! Each state is sent once and then, if XInput doesn't show it yet, sent
//! again every 4 ms for up to 250 ms (ViGEmBus drops an update if Windows'
//! Xbox driver isn't waiting for one at that instant; NEXUS's output re-sends
//! the same way). Recorded per state: arrived after the first send, arrived
//! only after re-sending, or never arrived. **Every state must arrive.**
//!
//! The loopback workflow runs it right before and right after the GameSir
//! stand-in step (label in `NEXUS_DELIVERY_LABEL`), to tell a runner or
//! driver that has stopped delivering from a failure in the stand-in test.
//!
//! The virtual controller is unplugged before any assertion, and again by
//! its destructor if anything panics earlier. Needs Windows with ViGEmBus,
//! so it is `#[ignore]`d:
//!
//! ```text
//! cargo test --release -p nexus-virtual-controller --test vigem_delivery_check -- --ignored --nocapture --test-threads=1
//! ```
#![cfg(windows)]

use nexus_virtual_controller::xinput::{read_slot, XInputPad};
use std::time::{Duration, Instant};
use vigem_client::{Client, TargetId, XButtons, XGamepad, Xbox360Wired};

/// States in the sequence.
const STATES: u16 = 64;
/// How long one state may take to show up (with re-sends).
const PER_STATE: Duration = Duration::from_millis(250);
/// Re-send spacing while a state hasn't shown up.
const RESEND_EVERY: Duration = Duration::from_millis(4);

fn label() -> String {
    std::env::var("NEXUS_DELIVERY_LABEL").unwrap_or_else(|_| "manual".into())
}

fn connected() -> Vec<u32> {
    (0..4)
        .filter(|s| matches!(read_slot(*s), Ok(Some(_))))
        .collect()
}

/// State `i` of the sequence: every field differs from the neighbours, and
/// none is the neutral state the controller starts in.
fn state(i: u16) -> XInputPad {
    XInputPad {
        buttons: if i.is_multiple_of(2) { 0x1000 } else { 0x2000 }, // A, B
        left_trigger: (i % 250) as u8 + 1,
        right_trigger: 250 - (i % 250) as u8,
        thumb_lx: (i as i16 + 1) * 400,
        thumb_ly: -(i as i16 + 1) * 300,
        thumb_rx: (i as i16) * 7,
        thumb_ry: 1000,
    }
}

fn gamepad(p: XInputPad) -> XGamepad {
    XGamepad {
        buttons: XButtons { raw: p.buttons },
        left_trigger: p.left_trigger,
        right_trigger: p.right_trigger,
        thumb_lx: p.thumb_lx,
        thumb_ly: p.thumb_ly,
        thumb_rx: p.thumb_rx,
        thumb_ry: p.thumb_ry,
    }
}

#[derive(Debug, Default)]
struct Tally {
    first_send: u32,
    after_resend: u32,
    missed: u32,
    resends: u32,
    latencies_us: Vec<u64>,
}

#[test]
#[ignore = "needs Windows with ViGEmBus"]
fn vigem_delivers_a_known_sequence_to_xinput() {
    let label = label();
    let client = Client::connect().expect("ViGEmBus is not installed");
    let before = connected();
    println!("DELIVERY {label}: XInput slots in use before: {before:?}");

    // Dropped (unplugged) on every path, panics included.
    let mut pad = Xbox360Wired::new(&client, TargetId::XBOX360_WIRED);
    pad.plugin()
        .expect("ViGEmBus refused the virtual controller");
    pad.wait_ready()
        .expect("virtual controller never became ready");
    let deadline = Instant::now() + Duration::from_secs(10);
    let slot = loop {
        if let Some(s) = connected().into_iter().find(|s| !before.contains(s)) {
            break s;
        }
        assert!(
            Instant::now() < deadline,
            "DELIVERY {label}: the virtual controller never appeared in XInput"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    println!("DELIVERY {label}: virtual 045E:028E controller in XInput slot {slot}");

    let mut t = Tally::default();
    let started = Instant::now();
    for i in 0..STATES {
        let want = state(i);
        let sent = Instant::now();
        pad.update(&gamepad(want))
            .expect("ViGEmBus rejected an update");
        let mut last_send = sent;
        let arrived = loop {
            if read_slot(slot).ok().flatten() == Some(want) {
                break Some(sent.elapsed());
            }
            if sent.elapsed() >= PER_STATE {
                break None;
            }
            if last_send.elapsed() >= RESEND_EVERY {
                let _ = pad.update(&gamepad(want));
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
    let took = started.elapsed();

    // Clean up before asserting anything.
    let _ = pad.update(&XGamepad::default());
    let unplugged = pad.unplug().is_ok();
    drop(pad);
    let gone_by = Instant::now() + Duration::from_secs(5);
    let removed = loop {
        if !connected().contains(&slot) {
            break true;
        }
        if Instant::now() >= gone_by {
            break false;
        }
        std::thread::sleep(Duration::from_millis(20));
    };

    t.latencies_us.sort_unstable();
    let pct = |n: u32| 100.0 * f64::from(n) / f64::from(STATES);
    let arrived = t.first_send + t.after_resend;
    println!(
        "DELIVERY {label}: sent {STATES} states in {:.0} ms; arrived {arrived} ({:.1} %): {} after the first send, {} only after re-sending ({} re-sends); never arrived {} ({:.1} %)",
        took.as_secs_f64() * 1e3,
        pct(arrived),
        t.first_send,
        t.after_resend,
        t.resends,
        t.missed,
        pct(t.missed),
    );
    if !t.latencies_us.is_empty() {
        let l = &t.latencies_us;
        println!(
            "DELIVERY {label}: send -> XInput p50 {} us, max {} us",
            l[l.len() / 2],
            l[l.len() - 1]
        );
    }
    println!("DELIVERY {label}: unplugged {unplugged}, gone from XInput {removed}");

    assert_eq!(
        t.missed, 0,
        "DELIVERY {label}: ViGEmBus did not deliver {} of {STATES} states to XInput, even with re-sends for {PER_STATE:?}: \
         this runner's ViGEmBus/Xbox driver is not delivering updates (no NEXUS code involved)",
        t.missed
    );
    assert!(
        removed,
        "DELIVERY {label}: the virtual controller was not removed from XInput"
    );
}
