//! Real-driver check of the XInput backend, without a GameSir: ViGEmBus
//! creates a virtual Xbox 360 controller that reports the GameSir's USB
//! vendor ID (3537) as a **stand-in**, and NEXUS's real XInput backend
//! (xinput1_4.dll, the high-resolution timer) reads it.
//!
//! What it shows that the scripted tests can't:
//! - `XInputGetCapabilitiesEx` (undocumented, ordinal 108) returns the
//!   vendor and product ID at the offsets NEXUS reads;
//! - every button and axis value arrives through the real XInputGetState;
//! - the polling rate, timer lateness, call cost and thread CPU this
//!   Windows machine achieves in each polling mode (printed, not asserted
//!   beyond sanity: they depend on the machine);
//! - a standard Xbox 360 controller (045E:028E, what NEXUS's own virtual
//!   controller reports) is never listed, whatever slot ViGEmBus reports;
//! - the GameSir stand-in is never blocked by ViGEmBus's player index,
//!   whether that index is right or names the stand-in's slot (as it did on
//!   Windows 11 ARM64): see `exclusion.rs`.
//!
//! Whether ViGEmBus's index matches the XInput slot is printed, not
//! asserted: it is the player LED Windows' driver lit, not a slot Windows
//! guarantees. `vigem_player_index.rs` records it in detail.
//!
//! What it does not show: anything about the real G7 Pro 8K (its USB IDs,
//! its 8 kHz reports, its dongle). That needs the controller; see
//! docs/gamesir-g7-pro-8k.md.
//!
//! Needs Windows with ViGEmBus, so it is `#[ignore]`d. Run it only on a
//! throwaway machine or one that already has ViGEmBus:
//!
//! ```text
//! cargo test --release -p nexus-xinput --test vigem_stand_in -- --ignored --nocapture --test-threads=1
//! ```
#![cfg(windows)]

use nexus_controller_core::HidConnection;
use nexus_xinput::api::Gamepad;
use nexus_xinput::exclusion::{slot_overview, SlotUse};
use nexus_xinput::report::{decode, REPORT_LEN};
use nexus_xinput::{
    platform_backend, set_polling_mode, slot_of_path, PollingMode, VirtualSlots, VENDOR_ID_GAMESIR,
};
use std::time::{Duration, Instant};
use vigem_client::{Client, TargetId, XButtons, XGamepad, Xbox360Wired};

/// A product ID for the stand-in; NEXUS accepts any GameSir product.
const STAND_IN_PID: u16 = 0x1022;

fn plug(client: &Client, id: TargetId) -> Xbox360Wired<&Client> {
    let mut pad = Xbox360Wired::new(client, id);
    pad.plugin()
        .expect("ViGEmBus refused the virtual controller");
    pad.wait_ready()
        .expect("virtual controller never became ready");
    pad
}

fn xgamepad(p: Gamepad) -> XGamepad {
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

fn wait_for<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
#[ignore = "needs Windows with ViGEmBus"]
fn a_stand_in_gamesir_is_identified_read_exactly_and_polled() {
    let client = Client::connect().expect("ViGEmBus is not installed");
    let virtual_slots = VirtualSlots::new();
    let backend = platform_backend(virtual_slots.clone());
    assert!(backend.is_available(), "xinput1_4.dll did not load");

    // A standard virtual Xbox 360 controller is never listed.
    let standard = plug(&client, TargetId::XBOX360_WIRED);
    std::thread::sleep(Duration::from_millis(500));
    let listed = backend.enumerate(&[VENDOR_ID_GAMESIR]).unwrap();
    assert!(
        listed.is_empty(),
        "an 045E:028E controller was listed: {listed:?}"
    );

    // The stand-in: identified by its USB IDs through XInputGetCapabilitiesEx.
    let mut stand_in = plug(
        &client,
        TargetId {
            vendor: VENDOR_ID_GAMESIR,
            product: STAND_IN_PID,
        },
    );
    let info = wait_for("the stand-in to be listed", || {
        backend
            .enumerate(&[VENDOR_ID_GAMESIR])
            .unwrap()
            .into_iter()
            .next()
    });
    println!("listed: {info:?}");
    assert_eq!(
        (info.vendor_id, info.product_id),
        (VENDOR_ID_GAMESIR, STAND_IN_PID)
    );
    let slot = slot_of_path(&info.path).unwrap();
    // Where XInput put the standard pad (the scan's slot overview), and what
    // ViGEmBus says for each pad.
    let standard_slot = slot_overview()
        .into_iter()
        .find(|s| {
            matches!(
                s.status,
                SlotUse::NotSupported {
                    vendor_id: 0x045E,
                    product_id: 0x028E
                }
            )
        })
        .map(|s| s.slot);
    let mut standard = standard;
    let standard_index = standard.get_user_index().ok();
    let user_index = stand_in.get_user_index().ok();
    println!("stand-in slot {slot}, ViGEm user index {user_index:?}");
    println!(
        "PLAYER-INDEX standard pad: XInput slot {standard_slot:?}, ViGEm index {standard_index:?}; \
         stand-in: XInput slot {slot}, ViGEm index {user_index:?}; agree: standard {:?}, stand-in {:?}",
        standard_index.zip(standard_slot).map(|(i, s)| i as u8 == s),
        user_index.map(|u| u as u8 == slot),
    );

    // Every value arrives exactly.
    let mut conn = backend.open(&info).unwrap();
    let mut buf = [0u8; 64];
    // ViGEmBus passes an update to Windows only if the Xbox driver is
    // waiting for one at that instant, and otherwise drops it silently (see
    // `keep_alive` in crates/virtual-controller/src/vigem.rs). A physical
    // controller keeps reporting, so the stand-in re-sends its state until
    // it is read.
    let read_until =
        |pad: &mut Xbox360Wired<&Client>, conn: &mut Box<dyn HidConnection>, want: Gamepad| {
            let mut buf = [0u8; 64];
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                pad.update(&xgamepad(want)).unwrap();
                let n = conn
                    .read_report(&mut buf, Duration::from_millis(20))
                    .unwrap();
                if n == REPORT_LEN && decode(&buf[..n]).unwrap().sample.pad == want {
                    return;
                }
                assert!(Instant::now() < deadline, "never read {want:?}");
            }
        };
    let cases = [
        Gamepad {
            buttons: 0x1000,
            ..Default::default()
        },
        Gamepad {
            buttons: 0xF3FF,
            left_trigger: 255,
            right_trigger: 1,
            thumb_lx: i16::MIN,
            thumb_ly: i16::MAX,
            thumb_rx: -1,
            thumb_ry: 12345,
        },
        Gamepad::default(),
    ];
    for want in cases {
        read_until(&mut stand_in, &mut conn, want);
    }

    // ViGEmBus's player index never blocks the stand-in. The engine
    // publishes the index of its own (045E:028E) pad as a virtual slot; try
    // what this machine's ViGEmBus reports for the standard pad, then the
    // stand-in's own slot (the wrong report seen on Windows 11 ARM64), then
    // every slot. The connection opened above keeps reading every time, the
    // stand-in stays listed, and the standard pad is never listed. Checked
    // before the polling measurements below: they read the stand-in thousands
    // of times a second, after which ViGEmBus on the test machine has been
    // seen to stop delivering updates for a while.
    let mut masks = vec![];
    if let Some(i) = standard_index.filter(|i| *i < 4) {
        masks.push(("ViGEm's index for the standard pad", 1u8 << i));
    }
    masks.push(("the stand-in's own slot", 1 << slot));
    masks.push(("every slot", 0x0F));
    let mut n: i16 = 1;
    for (what, mask) in masks {
        virtual_slots.set(mask);
        for _ in 0..3 {
            n = n.wrapping_mul(7).wrapping_add(3);
            let want = Gamepad {
                buttons: 0x2000,
                thumb_ry: n,
                ..Default::default()
            };
            read_until(&mut stand_in, &mut conn, want);
            // Past the 250 ms periodic identity re-check as well.
            std::thread::sleep(Duration::from_millis(150));
        }
        let listed = backend.enumerate(&[VENDOR_ID_GAMESIR]).unwrap();
        println!(
            "virtual slots = {mask:04b} ({what}): listed {:?}",
            listed.iter().map(|d| &d.path).collect::<Vec<_>>()
        );
        assert_eq!(
            listed.len(),
            1,
            "{what}: only the stand-in is listed: {listed:?}"
        );
        assert_eq!(listed[0].path, info.path, "{what}");
        let overview = slot_overview();
        if let Some(s) = standard_slot {
            let st = &overview[s as usize].status;
            assert!(
                !matches!(st, SlotUse::Used { .. }),
                "{what}: the standard pad is never read: {st:?}"
            );
        }
        assert!(
            matches!(overview[slot as usize].status, SlotUse::Used { .. }),
            "{what}: {:?}",
            overview[slot as usize]
        );
    }
    virtual_slots.set(0);

    // Polling in each mode, with the input changing as fast as this thread
    // can update the stand-in between reads.
    for mode in PollingMode::ALL {
        set_polling_mode(mode);
        let start = Instant::now();
        let mut i: i16 = 0;
        let mut reports = 0u64;
        while start.elapsed() < Duration::from_millis(2_600) {
            i = i.wrapping_add(97);
            stand_in
                .update(&xgamepad(Gamepad {
                    thumb_lx: i,
                    ..Default::default()
                }))
                .unwrap();
            if conn
                .read_report(&mut buf, Duration::from_millis(1))
                .unwrap()
                > 0
            {
                reports += 1;
            }
        }
        let d = nexus_xinput::stats::diagnostics(slot).expect("statistics published");
        println!(
            "MODE {:<16} polls/s {:>7.0}  interval p50 {:>5} µs p99 {:>5} µs  late p50 {:>5} µs  call p50 {:>4} µs p99 {:>4} µs  changes/s {:>6.0}  packets/s {:>6.0}  cpu {:?}%  reports {}",
            mode.as_str(), d.polls_per_second, d.poll_interval.p50_us, d.poll_interval.p99_us,
            d.timer_late.p50_us, d.xinput_call.p50_us, d.xinput_call.p99_us,
            d.changes_per_second, d.packet_advance_per_second, d.thread_cpu_percent, reports,
        );
        assert!(d.polls_per_second > 100.0, "{mode:?}: polling far too slow");
        assert_eq!(d.call_errors, 0);
    }
    set_polling_mode(PollingMode::Automatic);

    drop(conn);

    // Unplugging the stand-in ends a fresh connection as "disconnected".
    let mut conn = backend.open(&info).unwrap();
    drop(stand_in);
    let err = loop {
        match conn.read_report(&mut buf, Duration::from_millis(5)) {
            Ok(_) => continue,
            Err(e) => break e,
        }
    };
    println!("after unplug: {err}");
    drop(standard);
}
