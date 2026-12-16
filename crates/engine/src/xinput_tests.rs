//! GameSir (XInput) input through the whole engine: a **scripted** XInput
//! API (no Windows, no controller) → the XInput backend → the engine's
//! processing and macros → a recording virtual Xbox 360 backend. The real
//! controller is checked with `docs/gamesir-g7-pro-8k.md`.

use super::*;
use nexus_controller_core::{DeviceOrigin, ReportFormat};
use nexus_device_manager::mock::MockHidBackend;
use nexus_dualsense::synthetic::Payload;
use nexus_xinput::api::scripted::ScriptedXInput;
use nexus_xinput::api::Gamepad;
use nexus_xinput::connection::{Pacer, SleepPacer};
use nexus_xinput::exclusion::SlotUse;
use nexus_xinput::report::bits;
use nexus_xinput::{XInputBackend, VENDOR_ID_GAMESIR};

use super::tests::{config, jump_macro, usb_info, wait_status, PATH};
use nexus_input_processing::{DeadzoneShape, RemapRule};
use nexus_macro_engine::{MacroButton, PlaybackMode};
use nexus_virtual_controller::translate::{to_xusb, XusbReport};
use nexus_virtual_controller::{OutputError, VirtualDeviceHandle};

/// The G7 Pro's product ID as seen in a public USB log of the older model.
/// The tests only need *a* GameSir product ID; NEXUS accepts any.
const PID: u16 = 0x1022;

#[derive(Clone, Debug, PartialEq)]
enum Out {
    Connect(u64),
    Xbox(u64, XusbReport),
    Disconnect(u64),
}

#[derive(Clone, Default)]
struct OutLog(Arc<Mutex<Vec<Out>>>);

impl OutLog {
    fn all(&self) -> Vec<Out> {
        self.0.lock().unwrap().clone()
    }
    fn xbox(&self) -> Vec<XusbReport> {
        self.all()
            .into_iter()
            .filter_map(|o| match o {
                Out::Xbox(_, r) => Some(r),
                _ => None,
            })
            .collect()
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
    fn wait_xbox(&self, what: &str, want: XusbReport) {
        self.wait(what, |_| self.xbox().last() == Some(&want));
    }
}

/// A virtual Xbox 360 backend that records every frame and reports the
/// XInput slot (`player`) Windows gave each virtual controller, as ViGEmBus
/// does.
struct XPad {
    log: OutLog,
    next: u64,
    player: Option<u8>,
}

impl VirtualControllerBackend for XPad {
    fn name(&self) -> &'static str {
        "xpad"
    }
    fn status(&self) -> BackendStatus {
        BackendStatus::Ready { version: None }
    }
    fn supports(&self, kind: VirtualOutputKind) -> bool {
        kind == VirtualOutputKind::Xbox360
    }
    fn connect(&mut self, _kind: VirtualOutputKind) -> Result<VirtualDeviceHandle, OutputError> {
        self.next += 1;
        self.log.0.lock().unwrap().push(Out::Connect(self.next));
        Ok(VirtualDeviceHandle(self.next))
    }
    fn update(&mut self, h: VirtualDeviceHandle, s: &ControllerState) -> Result<(), OutputError> {
        self.log.0.lock().unwrap().push(Out::Xbox(h.0, to_xusb(s)));
        Ok(())
    }
    fn disconnect(&mut self, h: VirtualDeviceHandle) -> Result<(), OutputError> {
        self.log.0.lock().unwrap().push(Out::Disconnect(h.0));
        Ok(())
    }
    fn player_index(&mut self, _h: VirtualDeviceHandle) -> Option<u8> {
        self.player
    }
}

struct Rig {
    api: Arc<ScriptedXInput>,
    hid: MockHidBackend,
    engine: Engine,
    out: OutLog,
}

/// An engine reading a scripted XInput API (and a mock HID bus for
/// PlayStation controllers), with virtual Xbox 360 output whose controllers
/// Windows puts in XInput slot `player`.
fn rig(setup: impl FnOnce(&ScriptedXInput, &MockHidBackend), player: Option<u8>) -> Rig {
    let api = Arc::new(ScriptedXInput::new());
    let hid = MockHidBackend::new();
    setup(&api, &hid);
    let virtual_slots = VirtualSlots::new();
    let xinput: Arc<dyn HidBackend> = Arc::new(XInputBackend::new(
        api.clone(),
        Arc::new(|| Box::new(SleepPacer) as Box<dyn Pacer>),
        virtual_slots.clone(),
    ));
    let backend = Arc::new(CompositeBackend::new(
        "mock-hid + scripted-xinput",
        vec![xinput, Arc::new(hid.clone())],
    ));
    let out = OutLog::default();
    let factory_log = out.clone();
    let engine = Engine::start(
        backend,
        supported_drivers(),
        Arc::new(move || {
            Box::new(XPad {
                log: factory_log.clone(),
                next: 0,
                player,
            })
        }),
        EngineConfig {
            initial_output: VirtualOutputKind::Xbox360,
            virtual_slots,
            ..config()
        },
    );
    Rig {
        api,
        hid,
        engine,
        out,
    }
}

fn gamesir_in(slot: u8) -> impl FnOnce(&ScriptedXInput, &MockHidBackend) {
    move |api, _| {
        api.add_usb(VENDOR_ID_GAMESIR, PID, "GameSir G7 Pro 8K");
        api.plug(slot, VENDOR_ID_GAMESIR, PID);
    }
}

fn xusb(pad: Gamepad) -> XusbReport {
    XusbReport {
        buttons: pad.buttons,
        left_trigger: pad.left_trigger,
        right_trigger: pad.right_trigger,
        thumb_lx: pad.thumb_lx,
        thumb_ly: pad.thumb_ly,
        thumb_rx: pad.thumb_rx,
        thumb_ry: pad.thumb_ry,
    }
}

fn gamesir(s: &EngineStatus) -> Option<&DeviceSnapshot> {
    s.devices
        .iter()
        .find(|d| d.device.model == ControllerModel::GameSirG7Pro8K)
}

/// No dead zones, curves or anti-dead zones, so output equals input.
fn pass_through(e: &Engine) {
    let mut p = (**lock(&e.shared.processing)).clone();
    for stick in [&mut p.left_stick, &mut p.right_stick] {
        *stick = Default::default();
        stick.deadzone = 0.0;
        stick.circular = false;
        // A radial dead zone rounds the square corners; axial with no dead
        // zone is the identity.
        stick.shape = DeadzoneShape::Axial;
    }
    p.left_trigger = Default::default();
    p.right_trigger = Default::default();
    p.left_trigger.deadzone = 0.0;
    p.right_trigger.deadzone = 0.0;
    e.set_processing(p);
}

#[test]
fn a_gamesir_is_recognised_and_its_input_reaches_the_virtual_xbox_controller() {
    let r = rig(gamesir_in(0), None);
    let s = wait_status(&r.engine, "connection", |s| gamesir(s).is_some());
    let d = gamesir(&s).unwrap();
    assert_eq!(d.device.model, ControllerModel::GameSirG7Pro8K);
    assert_eq!(d.device.vendor_id, VENDOR_ID_GAMESIR);
    assert_eq!(d.device.origin, DeviceOrigin::Physical);
    assert_eq!(d.device.model.display_name(), "GameSir G7 Pro 8K");
    pass_through(&r.engine);
    r.out
        .wait("virtual Xbox 360", |o| o.contains(&Out::Connect(1)));

    let pad = Gamepad {
        buttons: bits::A | bits::DPAD_UP | bits::RIGHT_SHOULDER,
        left_trigger: 255,
        right_trigger: 0,
        thumb_lx: i16::MAX,
        thumb_ly: i16::MIN,
        thumb_rx: 0,
        thumb_ry: 0,
    };
    r.api.press(0, pad);
    r.out.wait_xbox("pressed", xusb(pad));
    let s = wait_status(&r.engine, "live view", |s| {
        gamesir(s).is_some_and(|d| d.input.is_some_and(|i| i.buttons.south))
    });
    let input = gamesir(&s).unwrap().input.unwrap();
    assert_eq!(input.format, ReportFormat::XInput);
    assert_eq!(input.left_stick.x, 1.0);
    assert_eq!(input.left_stick.y, -1.0);
    assert_eq!(input.left_trigger.value, 1.0);
    assert!(input.buttons.right_shoulder && !input.buttons.left_shoulder);
}

#[test]
fn every_control_and_axis_value_passes_through_unchanged() {
    let r = rig(gamesir_in(1), None);
    wait_status(&r.engine, "connection", |s| gamesir(s).is_some());
    pass_through(&r.engine);
    r.out
        .wait("virtual Xbox 360", |o| o.contains(&Out::Connect(1)));

    let one_at_a_time = [
        bits::A,
        bits::B,
        bits::X,
        bits::Y,
        bits::DPAD_UP,
        bits::DPAD_DOWN,
        bits::DPAD_LEFT,
        bits::DPAD_RIGHT,
        bits::LEFT_SHOULDER,
        bits::RIGHT_SHOULDER,
        bits::LEFT_THUMB,
        bits::RIGHT_THUMB,
        bits::START,
        bits::BACK,
        bits::GUIDE,
    ];
    for b in one_at_a_time {
        let pad = Gamepad {
            buttons: b,
            ..Default::default()
        };
        r.api.press(1, pad);
        r.out.wait_xbox(&format!("button {b:#06x}"), xusb(pad));
    }
    // Axis extremes, the values around centre and odd values: the XInput
    // value → NEXUS's −1..1 → XInput value round trip is exact.
    for v in [
        i16::MIN,
        -32767,
        -12345,
        -1,
        0,
        1,
        7,
        12345,
        32766,
        i16::MAX,
    ] {
        for t in [0u8, 1, 127, 128, 254, 255] {
            let pad = Gamepad {
                buttons: 0,
                left_trigger: t,
                right_trigger: 255 - t,
                thumb_lx: v,
                thumb_ly: v.wrapping_neg().max(i16::MIN + 1),
                thumb_rx: v / 2,
                thumb_ry: v,
            };
            r.api.press(1, pad);
            r.out.wait_xbox(&format!("axes {v} {t}"), xusb(pad));
        }
    }
    let neutral = Gamepad::default();
    r.api.press(1, neutral);
    r.out.wait_xbox("released", xusb(neutral));
}

#[test]
fn disconnect_ends_output_with_a_neutral_frame_and_reconnect_needs_no_restart() {
    let r = rig(gamesir_in(2), None);
    wait_status(&r.engine, "connection", |s| gamesir(s).is_some());
    r.out
        .wait("virtual Xbox 360", |o| o.contains(&Out::Connect(1)));
    pass_through(&r.engine);
    let held = Gamepad {
        buttons: bits::A,
        right_trigger: 200,
        thumb_rx: 20000,
        ..Default::default()
    };
    r.api.press(2, held);
    r.out.wait_xbox("held", xusb(held));

    r.api.unplug(2);
    wait_status(&r.engine, "disconnect", |s| gamesir(s).is_none());
    r.out.wait("virtual controller removed", |o| {
        o.contains(&Out::Disconnect(1))
    });
    let all = r.out.all();
    let gone = all.iter().position(|o| o == &Out::Disconnect(1)).unwrap();
    let last = all[..gone].iter().rev().find_map(|o| match o {
        Out::Xbox(1, f) => Some(*f),
        _ => None,
    });
    assert_eq!(
        last,
        Some(XusbReport::default()),
        "the last frame a game saw was neutral, not the held input"
    );

    r.api.plug(2, VENDOR_ID_GAMESIR, PID);
    let s = wait_status(&r.engine, "reconnect", |s| gamesir(s).is_some());
    assert!(
        gamesir(&s).unwrap().input.is_none_or(|i| !i.buttons.south),
        "nothing held over from before the disconnect"
    );
    // Each session has its own virtual controller (the recording backend
    // numbers them per session).
    r.out.wait("new virtual controller", |o| {
        o.iter().filter(|x| matches!(x, Out::Connect(_))).count() == 2
    });
    let pad = Gamepad {
        buttons: bits::B,
        ..Default::default()
    };
    r.api.press(2, pad);
    r.out.wait_xbox("input after reconnect", xusb(pad));
}

#[test]
fn nexus_never_reads_its_own_virtual_xbox_controller() {
    // Windows puts NEXUS's virtual Xbox 360 controller in slot 1, and
    // ViGEmBus reports slot 1. It identifies as 045E:028E: never a GameSir.
    let r = rig(gamesir_in(0), Some(1));
    wait_status(&r.engine, "connection", |s| gamesir(s).is_some());
    r.out
        .wait("virtual Xbox 360", |o| o.contains(&Out::Connect(1)));
    r.api.plug(1, 0x045E, 0x028E);
    let s = wait_status(&r.engine, "virtual slot known", |s| {
        s.xinput.virtual_slot_mask == 0b0010
    });
    assert_eq!(s.devices.len(), 1);

    // Identity layer: another Microsoft-identified pad in another slot.
    r.api.plug(3, 0x045E, 0x028E);
    std::thread::sleep(Duration::from_millis(250));
    let s = wait_status(&r.engine, "slot overview", |s| {
        s.xinput.slots.len() == 4
            && s.xinput.slots[1].status == SlotUse::NexusVirtual
            && matches!(s.xinput.slots[3].status, SlotUse::NotSupported { .. })
    });
    assert_eq!(s.devices.len(), 1, "only the physical GameSir: {s:#?}");
    assert_eq!(s.xinput.index_conflict_mask, 0, "the report was right");
    let d = gamesir(&s).unwrap();
    assert_eq!(
        d.output.player_index,
        Some(1),
        "an uncontradicted report is shown"
    );
    assert_eq!(d.output_slot_conflict, None);
    assert_eq!(
        r.out
            .all()
            .iter()
            .filter(|o| matches!(o, Out::Connect(_)))
            .count(),
        1,
        "no second virtual controller, so no feedback loop"
    );
}

#[test]
fn a_slot_taken_by_nexus_virtual_controller_while_open_is_dropped_at_once() {
    let r = rig(gamesir_in(3), None);
    wait_status(&r.engine, "connection", |s| gamesir(s).is_some());
    // The GameSir's slot is taken by an Xbox 360-identified pad and the
    // engine is told its virtual controller is there.
    r.api.plug(3, 0x045E, 0x028E);
    r.engine.shared.virtual_slots.set(0b1000);
    wait_status(&r.engine, "dropped", |s| gamesir(s).is_none());
    r.engine.shared.virtual_slots.set(0);
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        gamesir(&r.engine.status()).is_none(),
        "never read: {:?}",
        r.engine.status().devices
    );
    // The GameSir comes back to that slot.
    r.api.plug(3, VENDOR_ID_GAMESIR, PID);
    wait_status(&r.engine, "back", |s| gamesir(s).is_some());
}

/// Presses a sequence of buttons on `slot` and waits for each to reach the
/// virtual controller.
fn input_flows(r: &Rig, slot: u8) {
    for buttons in [bits::A, bits::B, bits::X, bits::Y, 0] {
        let pad = Gamepad {
            buttons,
            ..Default::default()
        };
        r.api.press(slot, pad);
        r.out.wait_xbox("input", xusb(pad));
        std::thread::sleep(Duration::from_millis(80));
    }
}

#[test]
fn a_wrong_player_index_never_blocks_the_gamesir() {
    // Seen on Windows 11 ARM64: the virtual controller is in XInput slot 1
    // but ViGEmBus reports player index 0, which is the GameSir's slot.
    let r = rig(gamesir_in(0), Some(0));
    wait_status(&r.engine, "connection", |s| gamesir(s).is_some());
    r.out
        .wait("virtual Xbox 360", |o| o.contains(&Out::Connect(1)));
    r.api.plug(1, 0x045E, 0x028E);
    pass_through(&r.engine);
    wait_status(&r.engine, "wrong report published", |s| {
        s.xinput.virtual_slot_mask == 0b0001
    });
    // Input keeps flowing for well past the 250 ms identity re-check.
    input_flows(&r, 0);
    let s = wait_status(&r.engine, "conflict shown", |s| {
        s.xinput.index_conflict_mask == 0b0001
            && s.xinput.slots.len() == 4
            && matches!(s.xinput.slots[0].status, SlotUse::Used { .. })
            && matches!(s.xinput.slots[1].status, SlotUse::NotSupported { .. })
    });
    // The published status doesn't call the wrong report the player slot.
    let d = gamesir(&s).unwrap();
    assert_eq!(
        d.output.player_index, None,
        "the reported slot is the GameSir's"
    );
    assert_eq!(d.output_slot_conflict, Some(0));
    let connects = |o: &[Out]| o.iter().filter(|x| matches!(x, Out::Connect(_))).count();
    assert_eq!(connects(&r.out.all()), 1, "never dropped and reconnected");
    assert!(!r.out.all().iter().any(|o| matches!(o, Out::Disconnect(_))));
    // The output check doesn't read the GameSir's slot as NEXUS's output.
    assert_eq!(
        crate::output_check::check_output(&s, |_| unreachable!("must not read slot 0")),
        crate::output_check::OutputCheck::SlotConflict { slot: 0 }
    );

    // Unplugged and plugged back in under the same wrong report.
    r.api.unplug(0);
    wait_status(&r.engine, "disconnect", |s| gamesir(s).is_none());
    r.out.wait("virtual controller removed", |o| {
        o.contains(&Out::Disconnect(1))
    });
    r.api.plug(0, VENDOR_ID_GAMESIR, PID);
    wait_status(&r.engine, "reconnect", |s| gamesir(s).is_some());
    r.out.wait("new virtual controller", |o| connects(o) == 2);
    wait_status(&r.engine, "wrong report again", |s| {
        s.xinput.virtual_slot_mask == 0b0001
    });
    input_flows(&r, 0);
    assert_eq!(connects(&r.out.all()), 2);
}

#[test]
fn a_wrong_player_index_naming_another_pads_slot_is_shown_as_unknown() {
    // ViGEmBus reports player 1 for NEXUS's virtual controller (in slot 1),
    // but slot 0 holds an Xbox Series pad: the report is wrong and the
    // player slot is published as unknown. The GameSir in slot 2 is read.
    let r = rig(gamesir_in(2), Some(0));
    r.api.plug(0, 0x045E, 0x0B12);
    wait_status(&r.engine, "connection", |s| gamesir(s).is_some());
    r.out
        .wait("virtual Xbox 360", |o| o.contains(&Out::Connect(1)));
    r.api.plug(1, 0x045E, 0x028E);
    let s = wait_status(&r.engine, "conflict shown", |s| {
        s.xinput.index_conflict_mask == 0b0001
            && s.xinput.slots.len() == 4
            && s.xinput.slots[0].status
                == SlotUse::NotSupported {
                    vendor_id: 0x045E,
                    product_id: 0x0B12,
                }
    });
    let d = gamesir(&s).unwrap();
    assert_eq!(
        (d.output.player_index, d.output_slot_conflict),
        (None, Some(0))
    );
    assert_eq!(
        crate::output_check::check_output(&s, |_| unreachable!("must not read slot 0")),
        crate::output_check::OutputCheck::SlotConflict { slot: 0 }
    );
    pass_through(&r.engine);
    input_flows(&r, 2);
}

#[test]
fn a_wrong_player_index_blocks_neither_of_two_gamesirs() {
    // Two GameSirs (slots 0 and 2), each with a virtual controller that
    // ViGEmBus reports as player 3, which is the second GameSir's slot.
    let r = rig(
        |api, _| {
            api.add_usb(VENDOR_ID_GAMESIR, PID, "GameSir G7 Pro 8K");
            api.plug(0, VENDOR_ID_GAMESIR, PID);
            api.plug(2, VENDOR_ID_GAMESIR, PID);
        },
        Some(2),
    );
    wait_status(&r.engine, "both", |s| s.devices.len() == 2);
    r.api.plug(1, 0x045E, 0x028E);
    r.api.plug(3, 0x045E, 0x028E);
    pass_through(&r.engine);
    wait_status(&r.engine, "wrong report published", |s| {
        s.xinput.virtual_slot_mask == 0b0100
    });
    std::thread::sleep(Duration::from_millis(300));
    let s = r.engine.status();
    let mut paths: Vec<_> = s.devices.iter().map(|d| d.device.id.0.clone()).collect();
    paths.sort();
    assert_eq!(paths, vec!["xinput:slot0", "xinput:slot2"]);
    for slot in [0u8, 2] {
        let pad = Gamepad {
            buttons: bits::LEFT_SHOULDER,
            thumb_lx: 1000 + i16::from(slot),
            ..Default::default()
        };
        r.api.press(slot, pad);
        let id = format!("xinput:slot{slot}");
        wait_status(&r.engine, "input on each", |s| {
            s.devices
                .iter()
                .any(|d| d.device.id.0 == id && d.input.is_some_and(|i| i.buttons.left_shoulder))
        });
    }
    assert!(
        !r.out.all().iter().any(|o| matches!(o, Out::Disconnect(_))),
        "neither was dropped"
    );
}

#[test]
fn two_gamesir_controllers_are_two_devices_listed_once_each() {
    let r = rig(
        |api, _| {
            api.add_usb(VENDOR_ID_GAMESIR, PID, "GameSir G7 Pro 8K");
            api.plug(0, VENDOR_ID_GAMESIR, PID);
            api.plug(2, VENDOR_ID_GAMESIR, PID);
        },
        None,
    );
    wait_status(&r.engine, "both", |s| s.devices.len() == 2);
    // Many scans later still exactly two (scan_interval is 10 ms).
    std::thread::sleep(Duration::from_millis(120));
    let s = r.engine.status();
    let mut paths: Vec<_> = s.devices.iter().map(|d| d.device.id.0.clone()).collect();
    paths.sort();
    assert_eq!(paths, vec!["xinput:slot0", "xinput:slot2"]);
    let pad = Gamepad {
        buttons: bits::Y,
        ..Default::default()
    };
    r.api.press(2, pad);
    let s = wait_status(&r.engine, "input on slot 2", |s| {
        s.devices
            .iter()
            .any(|d| d.device.id.0 == "xinput:slot2" && d.input.is_some_and(|i| i.buttons.north))
    });
    let slot0 = s.devices.iter().find(|d| d.device.id.0 == "xinput:slot0");
    assert!(
        slot0.unwrap().input.is_none_or(|i| !i.buttons.north),
        "input stays on its own controller"
    );
}

#[test]
fn a_macro_runs_from_a_gamesir_button() {
    let r = rig(gamesir_in(1), None);
    wait_status(&r.engine, "connection", |s| gamesir(s).is_some());
    r.out
        .wait("virtual Xbox 360", |o| o.contains(&Out::Connect(1)));
    r.engine.set_macros(vec![jump_macro(PlaybackMode::Once)]);
    // A trigger held while new macros are adopted is latched until released
    // (an existing safety rule). Let the session adopt the macro first: the
    // XInput connection sends a report at least every 4 ms.
    let seen = gamesir(&r.engine.status()).unwrap().total_reports;
    wait_status(&r.engine, "macro adopted", |s| {
        gamesir(s).is_some_and(|d| d.total_reports >= seen + 3)
    });
    // R3 triggers the macro, which holds A (south) and hides R3.
    r.api.press(
        1,
        Gamepad {
            buttons: bits::RIGHT_THUMB,
            ..Default::default()
        },
    );
    let s = wait_status(&r.engine, "macro playing", |s| {
        gamesir(s).is_some_and(|d| !d.playing_macros.is_empty())
    });
    let d = gamesir(&s).unwrap();
    assert!(d.input.unwrap().buttons.right_stick);
    r.out.wait("macro reaches the game", |_| {
        r.out
            .xbox()
            .last()
            .is_some_and(|f| f.buttons & bits::A != 0 && f.buttons & bits::RIGHT_THUMB == 0)
    });
}

#[test]
fn playstation_controllers_work_beside_a_gamesir() {
    let r = rig(
        |api, hid| {
            gamesir_in(0)(api, hid);
            hid.plug(usb_info());
        },
        None,
    );
    let s = wait_status(&r.engine, "both", |s| s.devices.len() == 2);
    assert!(s
        .devices
        .iter()
        .any(|d| d.device.model == ControllerModel::DualSense));
    let mut p = Payload::neutral();
    p.buttons[0] |= 0x20; // cross
    r.hid.push_report(PATH, p.usb_report());
    let s = wait_status(&r.engine, "DualSense input", |s| {
        s.devices.iter().any(|d| {
            d.device.model == ControllerModel::DualSense && d.input.is_some_and(|i| i.buttons.south)
        })
    });
    let ds = s
        .devices
        .iter()
        .find(|d| d.device.model == ControllerModel::DualSense)
        .unwrap();
    assert_eq!(ds.input.unwrap().format, ReportFormat::DualSenseUsb);
    assert!(
        gamesir(&s).unwrap().input.is_none_or(|i| !i.buttons.south),
        "the DualSense's input is not the GameSir's"
    );
    assert!(s.hid_backend.contains("xinput"), "{}", s.hid_backend);
}

#[test]
fn polling_statistics_and_the_polling_mode_are_shown() {
    let r = rig(gamesir_in(2), None);
    wait_status(&r.engine, "connection", |s| gamesir(s).is_some());
    let s = wait_status(&r.engine, "statistics", |s| {
        gamesir(s).is_some_and(|d| d.xinput_polling.is_some())
    });
    let stats = gamesir(&s).unwrap().xinput_polling.clone().unwrap();
    assert_eq!(stats.slot, 2);
    assert!(stats.total_polls > 0);
    assert!(stats.polls_per_second > 0.0);
    assert_eq!(stats.call_errors, 0);
    assert_eq!(s.xinput.polling_mode, nexus_xinput::polling_mode());
}

#[test]
fn processing_runs_on_gamesir_input() {
    let r = rig(gamesir_in(3), None);
    wait_status(&r.engine, "connection", |s| gamesir(s).is_some());
    r.out
        .wait("virtual Xbox 360", |o| o.contains(&Out::Connect(1)));
    let mut p = (**lock(&r.engine.shared.processing)).clone();
    p.remap = vec![RemapRule::new(MacroButton::South, Some(MacroButton::East))];
    r.engine.set_processing(p);
    r.api.press(
        3,
        Gamepad {
            buttons: bits::A,
            ..Default::default()
        },
    );
    r.out.wait("remapped", |_| {
        r.out
            .xbox()
            .last()
            .is_some_and(|f| f.buttons & (bits::A | bits::B) == bits::B)
    });
}

/// The identity layer of the feedback-loop protection rests on one fact:
/// NEXUS's virtual Xbox 360 controller reports an identity the XInput
/// input never reads. If the output's USB ID ever changed, this fails
/// instead of NEXUS silently relying on the reported-slot layer alone.
#[test]
fn the_virtual_xbox_controller_identity_is_one_xinput_input_never_reads() {
    use nexus_xinput::api::SlotIdentity;
    use nexus_xinput::exclusion::{could_be_nexus_virtual, NEXUS_VIRTUAL_ID};
    let (vendor_id, product_id) = nexus_virtual_controller::XBOX360_USB_ID;
    assert_eq!((vendor_id, product_id), NEXUS_VIRTUAL_ID);
    let own = SlotIdentity {
        vendor_id,
        product_id,
        revision: 0,
    };
    assert!(!nexus_xinput::backend::is_supported(&own));
    assert!(could_be_nexus_virtual(Some(&own)));
    assert_ne!(vendor_id, VENDOR_ID_GAMESIR);
}
