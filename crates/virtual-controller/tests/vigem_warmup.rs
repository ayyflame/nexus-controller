//! Warm-up for the loopback workflow: creates each virtual controller
//! identity the workflow uses once, so Windows sets up each new hardware ID
//! before any delivery check runs.
//!
//! Why: on GitHub's fresh Windows 11 ARM64 machines, every ViGEmBus → XInput
//! delivery degradation seen so far began 0–110 s after Windows' first-time
//! setup of a new virtual pad hardware ID (Kernel-PnP event 430), never
//! otherwise (runs 48846491763 and 48851481897, 3 attempts each). That is a
//! correlation, not a cause. With this warm-up (and the workflow's wait for
//! setup events to stop) before the checks, the checks show whether
//! delivery still degrades once no first-time setup is happening. It did
//! (run 49835865878 attempt 1, no setup after the warm-up), so first-time
//! setup isn't the cause; the warm-up stays to keep it out of later runs.
//! A user's
//! PC sets up each ID once, the first time it appears, so a warmed-up
//! machine is the normal state there; the first minutes after NEXUS's very
//! first virtual controller on a PC are the case this does not cover.
//!
//! Each pad is plugged, held until Windows shows it (XInput slot for the
//! Xbox 360 targets), then unplugged. It asserts nothing about delivery.
//! Needs Windows with ViGEmBus, so it is `#[ignore]`d:
//!
//! ```text
//! cargo test --release -p nexus-virtual-controller --test vigem_warmup -- --ignored --nocapture --test-threads=1
//! ```
#![cfg(windows)]

use nexus_virtual_controller::xinput::read_slot;
use std::time::{Duration, Instant};
use vigem_client::{Client, DualShock4Wired, TargetId, Xbox360Wired};

/// Xbox 360 identities the workflow's tests create: NEXUS's own output,
/// the GameSir stand-in (`vigem_stand_in.rs`, `vigem_identity_compare.rs`,
/// `vigem_player_index.rs`) and the player-index record's other pads.
/// An identity missing here shows up as a setup event in the workflow's
/// "Device setup events" step after the warm-up.
const XBOX_IDS: [(&str, u16, u16); 4] = [
    ("NEXUS output 045E:028E", 0x045E, 0x028E),
    ("GameSir stand-in 3537:1022", 0x3537, 0x1022),
    ("player-index pad 1234:0002", 0x1234, 0x0002),
    ("player-index pad 1234:0003", 0x1234, 0x0003),
];

fn slots_in_use() -> Vec<u32> {
    (0..4)
        .filter(|s| matches!(read_slot(*s), Ok(Some(_))))
        .collect()
}

#[test]
#[ignore = "needs Windows with ViGEmBus"]
fn every_virtual_pad_identity_is_set_up_once() {
    let client = Client::connect().expect("ViGEmBus is not installed");
    for (name, vendor, product) in XBOX_IDS {
        let before = slots_in_use();
        let started = Instant::now();
        let mut pad = Xbox360Wired::new(&client, TargetId { vendor, product });
        pad.plugin()
            .expect("ViGEmBus refused the virtual controller");
        pad.wait_ready()
            .expect("virtual controller never became ready");
        let deadline = started + Duration::from_secs(30);
        let slot = loop {
            if let Some(s) = slots_in_use().into_iter().find(|s| !before.contains(s)) {
                break Some(s);
            }
            if Instant::now() >= deadline {
                break None;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        match slot {
            Some(s) => println!(
                "WARMUP {name}: XInput slot {s} after {} ms",
                started.elapsed().as_millis()
            ),
            None => println!("WARMUP {name}: no XInput slot within 30 s"),
        }
        // Held briefly so Windows finishes with the device before removal.
        std::thread::sleep(Duration::from_secs(2));
        drop(pad);
        std::thread::sleep(Duration::from_secs(1));
    }

    // NEXUS's DualShock 4 output (054C:05C4): a HID device, not XInput.
    let started = Instant::now();
    let mut ds4 = DualShock4Wired::new(&client, TargetId::DUALSHOCK4_WIRED);
    ds4.plugin()
        .expect("ViGEmBus refused the virtual DualShock 4");
    ds4.wait_ready()
        .expect("virtual DualShock 4 never became ready");
    println!(
        "WARMUP NEXUS output 054C:05C4 (DualShock 4): ready after {} ms",
        started.elapsed().as_millis()
    );
    std::thread::sleep(Duration::from_secs(3));
    drop(ds4);
}
