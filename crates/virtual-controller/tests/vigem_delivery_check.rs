//! Does ViGEmBus deliver updates to XInput on this machine right now?
//!
//! A short ViGEmBus-only check, no NEXUS input or output code: one virtual
//! Xbox 360 controller with the standard Microsoft identity (045E:028E, what
//! NEXUS's own output uses), a known sequence of states sent through
//! ViGEmBus, each read back through `XInputGetState`, the API games use.
//!
//! The sequence, re-sends and recording are in `support/delivery.rs`,
//! shared with the identity comparison (`nexus-xinput`'s
//! `vigem_identity_compare.rs`). **Every state must arrive.**
//!
//! The loopback workflow runs it at the start, between the identity
//! comparison runs, and right before and right after the GameSir stand-in
//! step (label in `NEXUS_DELIVERY_LABEL`), to tell a runner or driver that
//! has stopped delivering from a failure in a test.
//!
//! The virtual controller is unplugged before any assertion, and again by
//! its destructor if anything panics earlier. Needs Windows with ViGEmBus,
//! so it is `#[ignore]`d:
//!
//! ```text
//! cargo test --release -p nexus-virtual-controller --test vigem_delivery_check -- --ignored --nocapture --test-threads=1
//! ```
#![cfg(windows)]

#[path = "support/delivery.rs"]
mod delivery;

use nexus_virtual_controller::xinput::{read_slot, XInputPad};
use std::time::{Duration, Instant};
use vigem_client::{Client, TargetId, XButtons, XGamepad, Xbox360Wired};

fn label() -> String {
    std::env::var("NEXUS_DELIVERY_LABEL").unwrap_or_else(|_| "manual".into())
}

fn connected() -> Vec<u32> {
    (0..4)
        .filter(|s| matches!(read_slot(*s), Ok(Some(_))))
        .collect()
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

    let t = delivery::run(&mut |g| pad.update(g).is_ok(), &mut || {
        read_slot(slot).ok().flatten().map(gamepad)
    });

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

    t.report(&label);
    println!("DELIVERY {label}: unplugged {unplugged}, gone from XInput {removed}");

    assert_eq!(
        t.missed,
        0,
        "DELIVERY {label}: ViGEmBus did not deliver {} of {} states to XInput, even with re-sends for {:?} ({}): \
         this runner's ViGEmBus/Xbox driver is not delivering updates (no NEXUS code involved)",
        t.missed,
        delivery::STATES,
        delivery::PER_STATE,
        t.class(),
    );
    assert!(
        removed,
        "DELIVERY {label}: the virtual controller was not removed from XInput"
    );
}
