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
//! - a slot listed as NEXUS's own virtual controller is never read, and a
//!   standard Xbox 360 controller (045E:028E) is never listed.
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
    let user_index = stand_in.get_user_index().ok();
    println!("stand-in slot {slot}, ViGEm user index {user_index:?}");
    // NEXUS's exclusion relies on ViGEm's user index naming the XInput slot.
    // Checked at the end, so the measurements below still run.
    let index_agrees = user_index.map(|u| u as u8 == slot);

    // Every value arrives exactly.
    let mut conn = backend.open(&info).unwrap();
    let mut buf = [0u8; 64];
    let mut read_until = |conn: &mut Box<dyn HidConnection>, want: Gamepad| {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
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
        stand_in.update(&xgamepad(want)).unwrap();
        read_until(&mut conn, want);
    }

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

    // The slot becomes "NEXUS's own": the open connection ends and the
    // stand-in is no longer listed.
    virtual_slots.set(1 << slot);
    let err = loop {
        match conn.read_report(&mut buf, Duration::from_millis(5)) {
            Ok(_) => continue,
            Err(e) => break e,
        }
    };
    println!("connection ended: {err}");
    assert!(backend.enumerate(&[VENDOR_ID_GAMESIR]).unwrap().is_empty());
    virtual_slots.set(0);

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
    assert_eq!(
        index_agrees,
        Some(true),
        "ViGEm's user index ({user_index:?}) is not the XInput slot ({slot})"
    );
}
