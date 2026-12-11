//! Real-driver check: NEXUS's virtual DualShock 4, read back from Windows'
//! HID stack with NEXUS's own HID reader and DualShock 4 parser.
//!
//! Needs Windows with ViGEmBus installed, so it is `#[ignore]`d and never
//! runs in the normal test suite. Run it on a machine that has ViGEmBus:
//!
//! ```text
//! cargo test -p nexus-virtual-controller --test ds4_hid_loopback -- --ignored --nocapture --test-threads=1
//! ```
//!
//! It checks what can only be checked against the real driver:
//! - the virtual DualShock 4 appears as one HID device (054C:05C4), and
//!   exactly one per request (no duplicates);
//! - NEXUS classifies it as **virtual** from the real PnP tree, so the app
//!   never reads its own output back as a physical controller;
//! - every button, the D-pad, both sticks and both triggers arrive as sent;
//! - a neutral report releases everything, and removing the device makes it
//!   disappear from Windows.
//!
//! If a physical DualShock 4 is plugged in it is left alone: only the device
//! that appears after NEXUS creates its own is opened.
#![cfg(windows)]
#![allow(clippy::field_reassign_with_default)]

use nexus_controller_core::{
    Button, Buttons, ControllerState, DeviceOrigin, DpadDirection, HidDeviceInfo, ReportParser,
    TriggerState, VirtualOutputKind,
};
use nexus_device_manager::HidBackend;
use nexus_dualshock4::{DualShock4Parser, PRODUCT_ID_DUALSHOCK4_V1, VENDOR_ID_SONY};
use nexus_virtual_controller::translate::to_ds4;
use nexus_virtual_controller::vigem::ViGEmBackend;
use nexus_virtual_controller::{BackendStatus, VirtualControllerBackend, VirtualOutputManager};
use std::time::{Duration, Instant};

fn hid() -> std::sync::Arc<dyn HidBackend> {
    nexus_device_manager::platform_backend()
}

fn sony_ds4_v1_paths() -> Vec<HidDeviceInfo> {
    hid()
        .enumerate(&[VENDOR_ID_SONY])
        .expect("HID enumeration")
        .into_iter()
        .filter(|d| d.product_id == PRODUCT_ID_DUALSHOCK4_V1)
        .collect()
}

fn wait_for<T>(what: &str, timeout: Duration, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

type Carried = (Buttons, DpadDirection, [u8; 4], [u8; 2]);

/// The part of a state a DualShock 4 report carries, as the DS4 parser
/// reads it back: buttons (no Mute), D-pad, raw stick bytes, trigger bytes.
fn carried(s: &ControllerState) -> Carried {
    let mut buttons = s.buttons;
    buttons.mute = false;
    let r = to_ds4(s);
    (
        buttons,
        s.dpad,
        [r.thumb_lx, r.thumb_ly, r.thumb_rx, r.thumb_ry],
        [r.trigger_l, r.trigger_r],
    )
}

fn read_back(s: &ControllerState) -> Carried {
    (
        s.buttons,
        s.dpad,
        [
            s.left_stick.raw_x,
            s.left_stick.raw_y,
            s.right_stick.raw_x,
            s.right_stick.raw_y,
        ],
        [s.left_trigger.raw, s.right_trigger.raw],
    )
}

fn with(buttons: &[Button]) -> ControllerState {
    let mut s = ControllerState::default();
    for b in buttons {
        b.set(&mut s, true);
    }
    s
}

#[test]
#[ignore = "needs Windows with ViGEmBus installed"]
fn virtual_dualshock4_round_trips_through_windows_hid() {
    let backend = ViGEmBackend::new();
    match backend.status() {
        BackendStatus::Ready { .. } => {}
        BackendStatus::Unavailable { reason } => panic!("ViGEmBus not usable: {reason}"),
    }
    assert!(backend.supports(VirtualOutputKind::DualShock4));

    let before: Vec<String> = sony_ds4_v1_paths().into_iter().map(|d| d.path).collect();
    println!("054C:05C4 devices before: {}", before.len());

    let mut out = VirtualOutputManager::new(Box::new(backend));
    out.set_mode(VirtualOutputKind::DualShock4)
        .expect("create virtual DualShock 4");
    // Asking again for the same mode must not add a second device.
    out.set_mode(VirtualOutputKind::DualShock4).unwrap();

    let ours = wait_for(
        "the virtual DualShock 4 on the HID bus",
        Duration::from_secs(10),
        || {
            let new: Vec<_> = sony_ds4_v1_paths()
                .into_iter()
                .filter(|d| !before.contains(&d.path) && d.usage_page == 1 && d.usage == 5)
                .collect();
            (!new.is_empty()).then_some(new)
        },
    );
    std::thread::sleep(Duration::from_millis(500));
    let ours_again: Vec<_> = sony_ds4_v1_paths()
        .into_iter()
        .filter(|d| !before.contains(&d.path) && d.usage_page == 1 && d.usage == 5)
        .collect();
    assert_eq!(
        ours_again.len(),
        1,
        "exactly one virtual DualShock 4: {ours:#?}"
    );
    let info = ours_again.into_iter().next().unwrap();
    println!("virtual DualShock 4: {}", info.path);
    println!("ancestry: {:#?}", info.ancestor_instance_ids);

    let id = nexus_dualshock4::identify(&info).expect("identified as a DualShock 4");
    assert_eq!(
        id.origin,
        DeviceOrigin::Virtual,
        "NEXUS must recognise its own output as virtual (ancestry {:?})",
        info.ancestor_instance_ids
    );

    let mut conn = hid().open(&info).expect("open the virtual DualShock 4");
    let mut parser = DualShock4Parser::new();
    let mut buf = vec![0u8; usize::from(info.input_report_len.max(64))];
    let mut expect = |out: &mut VirtualOutputManager, s: &ControllerState, what: &str| {
        let want = carried(s);
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut last = None;
        loop {
            out.submit(s);
            if let Ok(n) = conn.read_report(&mut buf, Duration::from_millis(50)) {
                if let Ok(got) = parser.parse(&buf[..n]) {
                    if read_back(&got) == want {
                        return;
                    }
                    last = Some(read_back(&got));
                }
            }
            assert!(
                Instant::now() < deadline,
                "{what}: read {last:?}, expected {want:?}"
            );
        }
    };

    expect(
        &mut out,
        &ControllerState::default(),
        "neutral after creation",
    );
    for b in [
        Button::South,
        Button::East,
        Button::West,
        Button::North,
        Button::LeftShoulder,
        Button::RightShoulder,
        Button::LeftStick,
        Button::RightStick,
        Button::Select,
        Button::Start,
        Button::Home,
        Button::Touchpad,
        Button::DpadUp,
        Button::DpadRight,
        Button::DpadDown,
        Button::DpadLeft,
    ] {
        expect(&mut out, &with(&[b]), &format!("{b:?}"));
        expect(
            &mut out,
            &ControllerState::default(),
            &format!("{b:?} released"),
        );
    }
    expect(
        &mut out,
        &with(&[Button::DpadUp, Button::DpadLeft]),
        "D-pad diagonal",
    );

    let mut s = ControllerState::default();
    s.left_stick.x = -1.0;
    s.left_stick.y = 1.0;
    s.right_stick.x = 1.0;
    s.right_stick.y = -0.5;
    s.left_trigger = TriggerState::from_u8(1, false);
    s.right_trigger = TriggerState::from_u8(255, true);
    expect(&mut out, &s, "sticks and triggers");
    expect(&mut out, &ControllerState::default(), "everything released");
    drop(conn);

    out.release().expect("remove the virtual DualShock 4");
    wait_for(
        "the virtual DualShock 4 to disappear",
        Duration::from_secs(10),
        || (!sony_ds4_v1_paths().iter().any(|d| d.path == info.path)).then_some(()),
    );
    println!("virtual DualShock 4 removed");
}
