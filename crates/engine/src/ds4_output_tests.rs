//! Virtual DualShock 4 **output** through the whole engine: a physical
//! controller (mock HID backend, **synthetic** reports) → processing →
//! macros → a recording backend that supports both output types, as the
//! ViGEmBus backend does. Nothing here touches a real driver; the Windows
//! check is `crates/virtual-controller/tests/ds4_hid_loopback.rs`.

use super::*;
use nexus_dualshock4::synthetic::Report as Ds4In;
use nexus_dualshock4::PRODUCT_ID_DUALSHOCK4_V1;
use nexus_virtual_controller::translate::{ds4, to_ds4, Ds4Report};

#[derive(Clone, Debug, PartialEq)]
enum Out {
    Connect(u64, VirtualOutputKind),
    Xbox(u64, XusbReport),
    Ds4(u64, Ds4Report),
    Disconnect(u64),
}

#[derive(Clone, Default)]
struct OutLog(Arc<Mutex<Vec<Out>>>);

impl OutLog {
    fn all(&self) -> Vec<Out> {
        self.0.lock().unwrap().clone()
    }
    fn ds4(&self) -> Vec<Ds4Report> {
        self.all()
            .into_iter()
            .filter_map(|o| match o {
                Out::Ds4(_, r) => Some(r),
                _ => None,
            })
            .collect()
    }
    fn connects(&self) -> usize {
        self.all()
            .iter()
            .filter(|o| matches!(o, Out::Connect(..)))
            .count()
    }
    fn live(&self) -> usize {
        let all = self.all();
        let d = all
            .iter()
            .filter(|o| matches!(o, Out::Disconnect(_)))
            .count();
        self.connects() - d
    }
    fn wait(&self, what: &str, pred: impl Fn(&[Out]) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !pred(&self.all()) {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for {what}: {:?}",
                self.all().last()
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    /// Waits until the newest DualShock 4 frame is `want`.
    fn wait_ds4(&self, what: &str, want: Ds4Report) {
        self.wait(what, |_| self.ds4().last() == Some(&want));
    }
}

/// Runs when a virtual device is created (`true`) or removed (`false`).
type Hook = Arc<dyn Fn(VirtualOutputKind, bool) + Send + Sync>;

/// Records every call; supports Xbox 360 and DualShock 4. `on_connect` runs
/// when a device is created (to make it appear on the mock HID bus).
struct BothPad {
    log: OutLog,
    next: u64,
    kinds: std::collections::HashMap<u64, VirtualOutputKind>,
    on_connect: Option<Hook>,
}

impl VirtualControllerBackend for BothPad {
    fn name(&self) -> &'static str {
        "both"
    }
    fn status(&self) -> BackendStatus {
        BackendStatus::Ready { version: None }
    }
    fn supports(&self, kind: VirtualOutputKind) -> bool {
        kind != VirtualOutputKind::Disabled
    }
    fn connect(&mut self, kind: VirtualOutputKind) -> Result<VirtualDeviceHandle, OutputError> {
        self.next += 1;
        self.kinds.insert(self.next, kind);
        self.log
            .0
            .lock()
            .unwrap()
            .push(Out::Connect(self.next, kind));
        if let Some(hook) = &self.on_connect {
            hook(kind, true);
        }
        Ok(VirtualDeviceHandle(self.next))
    }
    fn update(&mut self, h: VirtualDeviceHandle, s: &ControllerState) -> Result<(), OutputError> {
        let out = match self.kinds.get(&h.0) {
            Some(VirtualOutputKind::DualShock4) => Out::Ds4(h.0, to_ds4(s)),
            Some(_) => Out::Xbox(h.0, to_xusb(s)),
            None => return Err(OutputError::Backend("no such device".into())),
        };
        self.log.0.lock().unwrap().push(out);
        Ok(())
    }
    fn disconnect(&mut self, h: VirtualDeviceHandle) -> Result<(), OutputError> {
        let kind = self.kinds.remove(&h.0);
        self.log.0.lock().unwrap().push(Out::Disconnect(h.0));
        if let (Some(hook), Some(kind)) = (&self.on_connect, kind) {
            hook(kind, false);
        }
        Ok(())
    }
}

fn both_engine(
    devices: &[HidDeviceInfo],
    initial: VirtualOutputKind,
    on_connect: Option<Hook>,
) -> (MockHidBackend, Engine, OutLog) {
    let backend = MockHidBackend::new();
    for d in devices {
        backend.plug(d.clone());
    }
    let log = OutLog::default();
    let factory_log = log.clone();
    let e = Engine::start(
        Arc::new(backend.clone()),
        supported_drivers(),
        Arc::new(move || {
            Box::new(BothPad {
                log: factory_log.clone(),
                next: 0,
                kinds: Default::default(),
                on_connect: on_connect.clone(),
            })
        }),
        EngineConfig {
            initial_output: initial,
            ..config()
        },
    );
    wait_status(&e, "connect", |s| s.devices.len() == devices.len());
    (backend, e, log)
}

fn dualsense_ds4() -> (MockHidBackend, Engine, OutLog) {
    let r = both_engine(&[usb_info()], VirtualOutputKind::DualShock4, None);
    r.2.wait("virtual DualShock 4", |o| {
        o.contains(&Out::Connect(1, VirtualOutputKind::DualShock4))
    });
    r
}

fn ds(f: impl FnOnce(&mut Payload)) -> Vec<u8> {
    let mut p = Payload::neutral();
    f(&mut p);
    p.usb_report()
}

fn ds4_with(buttons: u16, special: u8) -> Ds4Report {
    Ds4Report {
        buttons: buttons | ds4::HAT_NONE,
        special,
        ..Default::default()
    }
}

#[test]
fn dualsense_buttons_reach_the_virtual_dualshock4_by_position() {
    let (backend, _e, log) = dualsense_ds4();
    // DualSense byte/bit → DualShock 4 bit (same position on both pads).
    let cases: [((usize, u8), u16, u8, &str); 14] = [
        ((0, 0x10), ds4::SQUARE, 0, "Square"),
        ((0, 0x20), ds4::CROSS, 0, "Cross"),
        ((0, 0x40), ds4::CIRCLE, 0, "Circle"),
        ((0, 0x80), ds4::TRIANGLE, 0, "Triangle"),
        ((1, 0x01), ds4::SHOULDER_LEFT, 0, "L1"),
        ((1, 0x02), ds4::SHOULDER_RIGHT, 0, "R1"),
        ((1, 0x10), ds4::SHARE, 0, "Create → Share"),
        ((1, 0x20), ds4::OPTIONS, 0, "Options"),
        ((1, 0x40), ds4::THUMB_LEFT, 0, "L3"),
        ((1, 0x80), ds4::THUMB_RIGHT, 0, "R3"),
        ((2, 0x01), 0, ds4::SPECIAL_PS, "PS"),
        ((2, 0x02), 0, ds4::SPECIAL_TOUCHPAD, "touchpad click"),
        ((2, 0x04), 0, 0, "Mute has no DualShock 4 button"),
        ((3, 0x00), 0, 0, "nothing"),
    ];
    for ((byte, mask), bit, special, what) in cases {
        backend.push_report(PATH, ds(|p| p.buttons[byte] |= mask));
        log.wait_ds4(what, ds4_with(bit, special));
        // Released: back to a neutral frame, nothing held.
        backend.push_report(PATH, ds(|_| {}));
        log.wait_ds4(&format!("{what} released"), Ds4Report::default());
    }
}

#[test]
fn dpad_sticks_and_triggers_reach_the_virtual_dualshock4() {
    let (backend, _e, log) = dualsense_ds4();
    for (hat, want, what) in [
        (0u8, ds4::HAT_NORTH, "up"),
        (1, ds4::HAT_NORTHEAST, "up-right"),
        (4, ds4::HAT_SOUTH, "down"),
        (6, ds4::HAT_WEST, "left"),
    ] {
        backend.push_report(PATH, ds(|p| p.buttons[0] = (p.buttons[0] & 0xF0) | hat));
        log.wait_ds4(
            what,
            Ds4Report {
                buttons: want,
                ..Default::default()
            },
        );
    }
    // Full stick travel and trigger range, raw values as the DualSense sent
    // them (DS4 and DualSense share the 0–255, Y-down convention).
    // (One axis per stick at a time: a diagonal is limited to the unit
    // circle by the default stick processing.)
    backend.push_report(
        PATH,
        ds(|p| {
            (p.lx, p.ly, p.rx, p.ry) = (0, 128, 128, 255);
            (p.l2, p.r2) = (1, 255);
            p.buttons[1] |= 0x04 | 0x08; // L2/R2 digital bits
        }),
    );
    log.wait("sticks and triggers", |_| {
        log.ds4().last().is_some_and(|r| {
            (r.thumb_lx, r.thumb_ly, r.thumb_rx, r.thumb_ry) == (0, 128, 128, 255)
                && (r.trigger_l, r.trigger_r) == (1, 255)
                && r.buttons == ds4::TRIGGER_LEFT | ds4::TRIGGER_RIGHT | ds4::HAT_NONE
        })
    });
    for ((x, y), what) in [
        ((255, 128), "left stick right"),
        ((128, 0), "left stick up"),
    ] {
        backend.push_report(PATH, ds(|p| (p.lx, p.ly) = (x, y)));
        log.wait(what, |_| {
            log.ds4()
                .last()
                .is_some_and(|r| (r.thumb_lx, r.thumb_ly) == (x, y))
        });
    }
    backend.push_report(PATH, ds(|_| {}));
    log.wait_ds4("centred and released", Ds4Report::default());
}

#[test]
fn status_reports_dualshock4_as_active_with_no_xinput_slot() {
    let (backend, e, _log) = dualsense_ds4();
    backend.push_report(PATH, ds(|_| {}));
    let s = wait_status(&e, "output status", |s| {
        s.devices[0].output.active == Some(VirtualOutputKind::DualShock4)
    });
    assert_eq!(
        s.supported_outputs,
        vec![VirtualOutputKind::Xbox360, VirtualOutputKind::DualShock4]
    );
    assert!(e.supports_output(VirtualOutputKind::DualShock4));
    let out = &s.devices[0].output;
    assert_eq!(out.requested, VirtualOutputKind::DualShock4);
    assert_eq!(out.player_index, None, "a DualShock 4 has no XInput slot");
    assert_eq!(out.last_error, None);
}

#[test]
fn backends_without_dualshock4_say_so() {
    let backend = MockHidBackend::new();
    let e = engine(&backend);
    assert!(e.status().supported_outputs.is_empty());
    assert!(!e.supports_output(VirtualOutputKind::DualShock4));
    assert!(e.supports_output(VirtualOutputKind::Disabled));
    let (_b, e, _log) = xbox_engine();
    assert_eq!(
        e.status().supported_outputs,
        vec![VirtualOutputKind::Xbox360]
    );
    assert!(!e.supports_output(VirtualOutputKind::DualShock4));
}

#[test]
fn switching_between_xbox_and_dualshock4_keeps_one_device_and_releases_held_buttons() {
    let (backend, e, log) = both_engine(&[usb_info()], VirtualOutputKind::Xbox360, None);
    log.wait("Xbox", |o| {
        o.contains(&Out::Connect(1, VirtualOutputKind::Xbox360))
    });
    backend.push_report(PATH, ds(|p| p.buttons[0] |= 0x20)); // Cross held
    log.wait("Cross on Xbox", |o| {
        o.iter()
            .any(|x| matches!(x, Out::Xbox(1, r) if r.buttons & xusb::A != 0))
    });

    e.set_output_mode(VirtualOutputKind::DualShock4);
    backend.push_report(PATH, ds(|p| p.buttons[0] |= 0x20));
    log.wait_ds4("Cross on DS4", ds4_with(ds4::CROSS, 0));
    let all = log.all();
    let disconnect = all.iter().position(|o| *o == Out::Disconnect(1)).unwrap();
    assert_eq!(
        all[disconnect - 1],
        Out::Xbox(1, XusbReport::default()),
        "the Xbox pad was released before it was removed"
    );
    assert!(
        all[..disconnect]
            .iter()
            .all(|o| !matches!(o, Out::Connect(2, _))),
        "the DualShock 4 is created only after the Xbox pad is gone"
    );
    assert_eq!(log.live(), 1);

    // Back to Xbox, then output off: never two devices, nothing left held.
    e.set_output_mode(VirtualOutputKind::Xbox360);
    backend.push_report(PATH, ds(|p| p.buttons[0] |= 0x20));
    log.wait("Xbox again", |o| {
        o.contains(&Out::Connect(3, VirtualOutputKind::Xbox360))
    });
    let all = log.all();
    let gone = all.iter().position(|o| *o == Out::Disconnect(2)).unwrap();
    assert_eq!(all[gone - 1], Out::Ds4(2, Ds4Report::default()));
    assert_eq!(log.live(), 1);
    e.set_output_mode(VirtualOutputKind::Disabled);
    backend.push_report(PATH, ds(|_| {}));
    log.wait("output off", |o| o.contains(&Out::Disconnect(3)));
    assert_eq!(log.live(), 0);
}

#[test]
fn unplugging_the_controller_releases_the_virtual_dualshock4() {
    let (backend, e, log) = dualsense_ds4();
    backend.push_report(
        PATH,
        ds(|p| {
            p.buttons[0] |= 0x80; // Triangle held
            p.r2 = 200;
        }),
    );
    log.wait("held", |_| {
        log.ds4()
            .last()
            .is_some_and(|r| r.buttons & ds4::TRIANGLE != 0)
    });
    backend.unplug(PATH);
    log.wait("removed", |o| o.contains(&Out::Disconnect(1)));
    let all = log.all();
    assert_eq!(
        all[all.len() - 2],
        Out::Ds4(1, Ds4Report::default()),
        "neutral frame before removal"
    );
    assert_eq!(log.live(), 0);
    wait_status(&e, "gone", |s| s.devices.is_empty());
}

#[test]
fn a_held_macro_button_is_released_on_the_dualshock4_when_the_controller_goes() {
    let (backend, e, log) = dualsense_ds4();
    e.set_macros(vec![jump_macro(PlaybackMode::Toggle)]);
    backend.push_report(PATH, ds(|_| {}));
    // R3 toggles the macro on: Cross is held by the macro.
    backend.push_report(PATH, ds(|p| p.buttons[1] |= 0x80));
    backend.push_report(PATH, ds(|_| {}));
    log.wait("macro holds Cross", |_| {
        log.ds4()
            .last()
            .is_some_and(|r| r.buttons & ds4::CROSS != 0)
    });
    backend.unplug(PATH);
    log.wait("removed", |o| o.contains(&Out::Disconnect(1)));
    let all = log.all();
    assert_eq!(all[all.len() - 2], Out::Ds4(1, Ds4Report::default()));
}

fn ds4_v1_info(path: &str, ancestors: Vec<String>) -> HidDeviceInfo {
    HidDeviceInfo {
        path: path.into(),
        vendor_id: VENDOR_ID_SONY,
        product_id: PRODUCT_ID_DUALSHOCK4_V1,
        usage_page: 1,
        usage: 5,
        input_report_len: 64,
        output_report_len: 32,
        product: Some("Wireless Controller".into()),
        ancestor_instance_ids: ancestors,
        ..Default::default()
    }
}

const VIRTUAL_DS4_PATH: &str =
    r"\\?\hid#vid_054c&pid_05c4#1&2d595ca7&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}";

#[test]
fn nexus_never_reads_its_own_virtual_dualshock4() {
    // When the virtual DualShock 4 is created it appears on the HID bus, as
    // on Windows: Sony's 054C:05C4 under ViGEmBus's ROOT\SYSTEM bus.
    let hid = MockHidBackend::new();
    let plug = hid.clone();
    let hook: Hook = Arc::new(move |kind, created| {
        if kind == VirtualOutputKind::DualShock4 && created {
            plug.plug(ds4_v1_info(
                VIRTUAL_DS4_PATH,
                vec![
                    r"USB\VID_054C&PID_05C4\1&2D595CA7&0&01".into(),
                    r"ROOT\SYSTEM\0001".into(),
                ],
            ));
        }
    });
    hid.plug(usb_info());
    let log = OutLog::default();
    let factory_log = log.clone();
    let e = Engine::start(
        Arc::new(hid.clone()),
        supported_drivers(),
        Arc::new(move || {
            Box::new(BothPad {
                log: factory_log.clone(),
                next: 0,
                kinds: Default::default(),
                on_connect: Some(hook.clone()),
            })
        }),
        EngineConfig {
            initial_output: VirtualOutputKind::DualShock4,
            ..config()
        },
    );
    log.wait("virtual DualShock 4", |o| !o.is_empty());
    let events = e.subscribe();
    // Many scans (10 ms apart) with the virtual device present.
    std::thread::sleep(Duration::from_millis(300));
    let s = e.status();
    assert_eq!(s.devices.len(), 1, "only the DualSense is a controller");
    assert_eq!(s.devices[0].device.model, ControllerModel::DualSense);
    assert_eq!(hid.open_count(VIRTUAL_DS4_PATH), 0, "never opened");
    assert_eq!(log.connects(), 1, "no chain of virtual controllers");
    assert!(
        events
            .try_iter()
            .all(|ev| !matches!(ev, EngineEvent::Device(DeviceEvent::Connected { .. }))),
        "the virtual device is never reported as a new controller"
    );
}

#[test]
fn a_dualshock4_of_unknown_origin_gets_no_virtual_dualshock4() {
    // 054C:05C4 whose PnP ancestry could not be read: it may be NEXUS's own
    // virtual DualShock 4, so DS4 output is refused for it, with a reason.
    let path = r"\\?\hid#vid_054c&pid_05c4&mi_03#x#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    let (backend, e, log) = both_engine(
        &[ds4_v1_info(path, Vec::new())],
        VirtualOutputKind::DualShock4,
        None,
    );
    backend.push_report(path, Ds4In::neutral().usb_report());
    let s = wait_status(&e, "refused", |s| s.devices[0].output.last_error.is_some());
    let out = &s.devices[0].output;
    assert_eq!(s.devices[0].device.origin, DeviceOrigin::Unknown);
    assert_eq!(out.requested, VirtualOutputKind::DualShock4);
    assert_eq!(out.active, None);
    assert!(out.last_error.as_deref().unwrap().contains("Xbox 360"));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(log.connects(), 0, "no virtual DualShock 4 was created");

    // Xbox 360 output is fine: NEXUS never reads Xbox devices.
    e.set_output_mode(VirtualOutputKind::Xbox360);
    backend.push_report(path, Ds4In::neutral().usb_report());
    log.wait("Xbox", |o| {
        o.contains(&Out::Connect(1, VirtualOutputKind::Xbox360))
    });
    let s = wait_status(&e, "Xbox active", |s| s.devices[0].output.active.is_some());
    assert_eq!(s.devices[0].output.last_error, None);
}

#[test]
fn a_physical_first_revision_dualshock4_can_use_dualshock4_output() {
    let path = r"\\?\hid#vid_054c&pid_05c4&mi_03#p#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    let info = ds4_v1_info(
        path,
        vec![
            r"USB\VID_054C&PID_05C4&MI_03\a".into(),
            r"USB\VID_054C&PID_05C4\b".into(),
            r"PCI\VEN_8086\c".into(),
        ],
    );
    let (backend, e, log) = both_engine(&[info], VirtualOutputKind::DualShock4, None);
    log.wait("DS4", |o| {
        o.contains(&Out::Connect(1, VirtualOutputKind::DualShock4))
    });
    backend.push_report(
        path,
        Ds4In::neutral()
            .press(nexus_dualshock4::synthetic::button::CIRCLE)
            .usb_report(),
    );
    log.wait_ds4("Circle", ds4_with(ds4::CIRCLE, 0));
    let s = e.status();
    assert_eq!(s.devices[0].device.origin, DeviceOrigin::Physical);
    assert_eq!(s.devices[0].output.last_error, None);
}

/// Sends one neutral report and 127 that toggle the touchpad click, waiting
/// for each to be handled, and returns the published flow summary (it is
/// published every 64 reports, so exactly after the 128th).
fn touchpad_flow(kind: VirtualOutputKind) -> nexus_telemetry::FlowSummary {
    let (backend, e, log) = both_engine(&[usb_info()], kind, None);
    log.wait("device", |o| !o.is_empty());
    for i in 0..128 {
        let click = i % 2 == 1;
        backend.push_report(
            PATH,
            ds(|p| {
                if click {
                    p.buttons[2] |= 0x02
                }
            }),
        );
        let n = i + 1;
        wait_status(&e, "report handled", |s| {
            s.devices.first().is_some_and(|d| d.total_reports >= n)
        });
    }
    wait_status(&e, "flow published", |s| s.devices[0].flow.outputs >= 128).devices[0].flow
}

#[test]
fn repeated_frames_are_counted_in_the_format_the_game_receives() {
    // A touchpad click is a new DualShock 4 frame, but changes nothing on an
    // Xbox 360 pad (it has no touchpad).
    let ds4 = touchpad_flow(VirtualOutputKind::DualShock4);
    assert_eq!((ds4.outputs, ds4.unchanged_outputs), (128, 0));
    let xbox = touchpad_flow(VirtualOutputKind::Xbox360);
    assert_eq!((xbox.outputs, xbox.unchanged_outputs), (128, 127));
}

/// A Toggle macro on R3 that holds Cross for 2 s, toggled on, with Cross
/// showing on the virtual controller.
fn macro_holding_cross(kind: VirtualOutputKind) -> (MockHidBackend, Engine, OutLog) {
    let (backend, e, log) = both_engine(&[usb_info()], kind, None);
    e.set_macros(vec![jump_macro(PlaybackMode::Toggle)]);
    log.wait("device", |o| !o.is_empty());
    backend.push_report(PATH, ds(|_| {}));
    backend.push_report(PATH, ds(|p| p.buttons[1] |= 0x80)); // R3: toggle on
    backend.push_report(PATH, ds(|_| {}));
    log.wait("macro holds Cross", |o| {
        o.iter().rev().find_map(|x| match x {
            Out::Xbox(_, r) => Some(r.buttons & xusb::A != 0),
            Out::Ds4(_, r) => Some(r.buttons & ds4::CROSS != 0),
            _ => None,
        }) == Some(true)
    });
    (backend, e, log)
}

#[test]
fn switching_output_while_a_macro_holds_a_button_moves_it_cleanly() {
    let (backend, e, log) = macro_holding_cross(VirtualOutputKind::Xbox360);
    e.set_output_mode(VirtualOutputKind::DualShock4);
    backend.push_report(PATH, ds(|_| {}));
    // The macro keeps playing on the new device...
    log.wait_ds4("Cross on the DualShock 4", ds4_with(ds4::CROSS, 0));
    // ...and the old one was released before it was removed.
    let all = log.all();
    let gone = all.iter().position(|o| *o == Out::Disconnect(1)).unwrap();
    assert_eq!(all[gone - 1], Out::Xbox(1, XusbReport::default()));
    assert_eq!(log.live(), 1);
    // Turning output off releases it too, while the macro is still on.
    e.set_output_mode(VirtualOutputKind::Disabled);
    backend.push_report(PATH, ds(|_| {}));
    log.wait("off", |o| o.contains(&Out::Disconnect(2)));
    let all = log.all();
    assert_eq!(all[all.len() - 2], Out::Ds4(2, Ds4Report::default()));
    assert_eq!(log.live(), 0);
    assert_eq!(
        e.status().devices[0].playing_macros,
        vec!["jump".to_owned()],
        "output off doesn't stop the macro; turning output on again resumes it"
    );
}

#[test]
fn shutting_down_while_a_macro_holds_a_button_releases_it_first() {
    for kind in [VirtualOutputKind::Xbox360, VirtualOutputKind::DualShock4] {
        let (_backend, e, log) = macro_holding_cross(kind);
        e.shutdown();
        let all = log.all();
        let neutral = match kind {
            VirtualOutputKind::DualShock4 => Out::Ds4(1, Ds4Report::default()),
            _ => Out::Xbox(1, XusbReport::default()),
        };
        assert_eq!(
            all[all.len() - 2..],
            [neutral, Out::Disconnect(1)],
            "{kind:?}: neutral, then removed"
        );
        assert_eq!(log.live(), 0);
    }
}

// ---- Feedback prevention across output switches and replugs (Phase 4) -------

/// A hook that makes the virtual DualShock 4 appear on the mock HID bus while
/// it exists, as ViGEmBus does on Windows (054C:05C4 under ROOT\SYSTEM).
fn virtual_ds4_on_bus(hid: &MockHidBackend) -> Hook {
    let bus = hid.clone();
    Arc::new(move |kind, created| {
        if kind != VirtualOutputKind::DualShock4 {
            return;
        }
        if created {
            bus.plug(ds4_v1_info(
                VIRTUAL_DS4_PATH,
                vec![
                    r"USB\VID_054C&PID_05C4\1&2D595CA7&0&01".into(),
                    r"ROOT\SYSTEM\0001".into(),
                ],
            ));
        } else {
            bus.unplug(VIRTUAL_DS4_PATH);
        }
    })
}

fn engine_on(hid: &MockHidBackend, initial: VirtualOutputKind) -> (Engine, OutLog) {
    let log = OutLog::default();
    let factory_log = log.clone();
    let hook = virtual_ds4_on_bus(hid);
    let e = Engine::start(
        Arc::new(hid.clone()),
        supported_drivers(),
        Arc::new(move || {
            Box::new(BothPad {
                log: factory_log.clone(),
                next: 0,
                kinds: Default::default(),
                on_connect: Some(hook.clone()),
            })
        }),
        EngineConfig {
            initial_output: initial,
            ..config()
        },
    );
    (e, log)
}

/// The controllers NEXUS shows, by path, after the bus has settled.
fn controllers(e: &Engine) -> Vec<String> {
    std::thread::sleep(Duration::from_millis(120)); // several 10 ms scans
    let mut v: Vec<String> = e
        .status()
        .devices
        .iter()
        .map(|d| d.device.id.0.clone())
        .collect();
    v.sort();
    v
}

#[test]
fn switching_output_back_and_forth_never_reads_the_virtual_dualshock4() {
    let hid = MockHidBackend::new();
    hid.plug(usb_info());
    let (e, log) = engine_on(&hid, VirtualOutputKind::Xbox360);
    log.wait("Xbox", |o| {
        o.contains(&Out::Connect(1, VirtualOutputKind::Xbox360))
    });
    for (i, kind) in [
        VirtualOutputKind::DualShock4,
        VirtualOutputKind::Xbox360,
        VirtualOutputKind::DualShock4,
        VirtualOutputKind::Disabled,
        VirtualOutputKind::DualShock4,
    ]
    .into_iter()
    .enumerate()
    {
        e.set_output_mode(kind);
        hid.push_report(PATH, ds(|_| {}));
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(
            controllers(&e),
            vec![PATH.to_owned()],
            "switch {i} to {kind:?}"
        );
        assert!(log.live() <= 1, "switch {i}: never two virtual devices");
    }
    assert_eq!(
        hid.open_count(VIRTUAL_DS4_PATH),
        0,
        "the virtual pad was never opened"
    );
    assert_eq!(log.live(), 1);
}

#[test]
fn replugging_the_physical_controller_with_dualshock4_output_on_stays_one_controller() {
    let hid = MockHidBackend::new();
    hid.plug(usb_info());
    let (e, log) = engine_on(&hid, VirtualOutputKind::DualShock4);
    log.wait("DS4", |o| {
        o.contains(&Out::Connect(1, VirtualOutputKind::DualShock4))
    });
    for round in 0..3 {
        hid.unplug(PATH);
        wait_status(&e, "unplugged", |s| s.devices.is_empty());
        assert_eq!(
            log.live(),
            0,
            "round {round}: virtual pad removed with the controller"
        );
        hid.plug(usb_info());
        wait_status(&e, "replugged", |s| s.devices.len() == 1);
        hid.push_report(PATH, ds(|_| {}));
        log.wait("recreated", |_| log.live() == 1);
        assert_eq!(controllers(&e), vec![PATH.to_owned()], "round {round}");
    }
    assert_eq!(hid.open_count(VIRTUAL_DS4_PATH), 0);
    assert_eq!(
        log.connects(),
        4,
        "one virtual pad per connection, no chain"
    );
}

#[test]
fn a_physical_first_revision_dualshock4_and_the_virtual_one_coexist() {
    // Both have 054C:05C4. Only the physical one (PCI ancestry) is read; it
    // gets DualShock 4 output, and replugging it never picks the virtual one.
    let physical = r"\\?\hid#vid_054c&pid_05c4&mi_03#7&1#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    let info = ds4_v1_info(
        physical,
        vec![
            r"USB\VID_054C&PID_05C4&MI_03\7&1".into(),
            r"USB\VID_054C&PID_05C4\6&2".into(),
            r"PCI\VEN_8086\3&4".into(),
        ],
    );
    let hid = MockHidBackend::new();
    hid.plug(info.clone());
    let (e, log) = engine_on(&hid, VirtualOutputKind::DualShock4);
    log.wait("DS4", |o| {
        o.contains(&Out::Connect(1, VirtualOutputKind::DualShock4))
    });
    assert_eq!(controllers(&e), vec![physical.to_owned()]);
    hid.push_report(
        physical,
        Ds4In::neutral()
            .press(nexus_dualshock4::synthetic::button::CROSS)
            .usb_report(),
    );
    log.wait_ds4("Cross through the physical DS4", ds4_with(ds4::CROSS, 0));
    hid.unplug(physical);
    wait_status(&e, "unplugged", |s| s.devices.is_empty());
    assert!(
        controllers(&e).is_empty(),
        "the virtual pad isn't picked up instead"
    );
    hid.plug(info);
    wait_status(&e, "replugged", |s| s.devices.len() == 1);
    assert_eq!(controllers(&e), vec![physical.to_owned()]);
    assert_eq!(hid.open_count(VIRTUAL_DS4_PATH), 0);
}

#[test]
fn an_unknown_origin_dualshock4_is_logged_with_what_to_check() {
    let path = r"\\?\hid#vid_054c&pid_05c4&mi_03#u#{4d1e55b2-f16f-11cf-88cb-001111000030}";
    let (_b, e, _log) = both_engine(
        &[ds4_v1_info(path, Vec::new())],
        VirtualOutputKind::DualShock4,
        None,
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if e.recent_log(50)
            .iter()
            .any(|l| l.message.contains("didn't say where it comes from"))
        {
            break;
        }
        assert!(Instant::now() < deadline, "warning logged");
        std::thread::sleep(Duration::from_millis(10));
    }
}

// ---- Output lifecycle under stress (Phase 4) ----------------------------------

/// Most virtual devices alive at once, from the recorded calls.
fn peak_live(log: &OutLog) -> i32 {
    let (mut live, mut peak) = (0i32, 0i32);
    for o in log.all() {
        match o {
            Out::Connect(..) => live += 1,
            Out::Disconnect(_) => live -= 1,
            _ => {}
        }
        peak = peak.max(live);
    }
    peak
}

#[test]
fn rapid_output_switching_from_another_thread_never_makes_two_devices() {
    let (backend, e, log) = both_engine(&[usb_info()], VirtualOutputKind::Xbox360, None);
    log.wait("Xbox", |o| !o.is_empty());
    let e = Arc::new(e);
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    // Reports keep flowing (each one is a point where the reader applies a
    // pending switch) while another thread switches as fast as it can.
    let feeder = {
        let (b, stop) = (backend.clone(), stop.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                b.push_report(PATH, ds(|p| p.buttons[0] |= 0x20));
                std::thread::sleep(Duration::from_millis(1));
            }
        })
    };
    let kinds = [
        VirtualOutputKind::DualShock4,
        VirtualOutputKind::Xbox360,
        VirtualOutputKind::Disabled,
    ];
    for i in 0..300 {
        e.set_output_mode(kinds[i % 3]);
        if i % 7 == 0 {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    e.set_output_mode(VirtualOutputKind::DualShock4); // the last request wins
    std::thread::sleep(Duration::from_millis(200));
    stop.store(true, Ordering::Release);
    feeder.join().unwrap();
    assert!(peak_live(&log) <= 1, "never two virtual devices at once");
    let s = wait_status(&e, "settled", |s| {
        s.devices[0].output.active == Some(VirtualOutputKind::DualShock4)
    });
    assert_eq!(s.requested_output, VirtualOutputKind::DualShock4);
    assert_eq!(log.live(), 1);
    // Every removal was preceded by a neutral frame for that device.
    let all = log.all();
    for (i, o) in all.iter().enumerate() {
        if let Out::Disconnect(h) = o {
            let neutral = all[..i].iter().rev().find_map(|x| match x {
                Out::Xbox(d, r) if d == h => Some(*r == XusbReport::default()),
                Out::Ds4(d, r) if d == h => Some(*r == Ds4Report::default()),
                _ => None,
            });
            assert_eq!(neutral, Some(true), "device {h} released before removal");
        }
    }
}

#[test]
fn supported_outputs_do_not_depend_on_the_driver_being_installed() {
    // What this build can create is fixed; whether the driver answers is
    // reported separately (output backend status), so the UI can say "install
    // ViGEmBus" rather than "DualShock 4 isn't supported".
    let installed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (_b, e, _log) = xbox_engine_with(installed.clone());
    let s = e.status();
    assert!(matches!(
        s.output_backend_status,
        BackendStatus::Unavailable { .. }
    ));
    assert_eq!(
        s.supported_outputs,
        vec![VirtualOutputKind::Xbox360],
        "the recording pad's own list"
    );
    installed.store(true, Ordering::SeqCst);
    e.refresh_drivers();
    let s = e.status();
    assert!(matches!(
        s.output_backend_status,
        BackendStatus::Ready { .. }
    ));
    assert_eq!(s.supported_outputs, vec![VirtualOutputKind::Xbox360]);
}
