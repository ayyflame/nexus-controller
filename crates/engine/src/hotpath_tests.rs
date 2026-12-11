//! Hot-path latency and allocation measurements for the per-report handler.
//!
//! `hotpath_benchmark` is `#[ignore]`d (timing depends on the machine); run it
//! with `cargo test --release -p nexus-engine hotpath_benchmark -- --ignored
//! --nocapture`. The allocation test runs always.

use super::*;
use nexus_controller_core::{
    ConnectedDevice, ControllerModel, DeviceId, DeviceOrigin, ReportParser,
};
use nexus_device_manager::mock::MockHidBackend;
use nexus_dualsense::synthetic::Payload;
use nexus_dualsense::DualSenseParser;
use nexus_macro_engine::{Macro, MacroButton, MacroStep, PlaybackMode};
use nexus_virtual_controller::{OutputError, VirtualDeviceHandle};
use std::sync::atomic::AtomicU64;

// ---- allocation counter (test-only crate; counts this thread only) ---------

#[global_allocator]
static GLOBAL: nexus_test_alloc_counter::Counting = nexus_test_alloc_counter::Counting;

use nexus_test_alloc_counter::count as count_allocs;

// ---- a virtual pad that only timestamps submissions (no allocation) ---------

static EPOCH: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
fn epoch() -> Instant {
    *EPOCH.get_or_init(Instant::now)
}

struct TimestampPad {
    last_submit_ns: Arc<AtomicU64>,
    kind: VirtualOutputKind,
}

impl VirtualControllerBackend for TimestampPad {
    fn name(&self) -> &'static str {
        "timestamp"
    }
    fn status(&self) -> BackendStatus {
        BackendStatus::Ready { version: None }
    }
    fn supports(&self, kind: VirtualOutputKind) -> bool {
        kind != VirtualOutputKind::Disabled
    }
    fn connect(&mut self, kind: VirtualOutputKind) -> Result<VirtualDeviceHandle, OutputError> {
        self.kind = kind;
        Ok(VirtualDeviceHandle(1))
    }
    fn update(&mut self, _: VirtualDeviceHandle, s: &ControllerState) -> Result<(), OutputError> {
        // Builds the report the real backend would send for this type.
        std::hint::black_box(nexus_virtual_controller::translate::OutputReport::build(
            self.kind, s,
        ));
        self.last_submit_ns
            .store(epoch().elapsed().as_nanos() as u64, Ordering::Release);
        Ok(())
    }
    fn disconnect(&mut self, _: VirtualDeviceHandle) -> Result<(), OutputError> {
        Ok(())
    }
}

fn device() -> ConnectedDevice {
    ConnectedDevice {
        id: DeviceId("bench".into()),
        model: ControllerModel::DualSense,
        connection: ConnectionType::Usb,
        origin: DeviceOrigin::Physical,
        vendor_id: 0x054C,
        product_id: 0x0CE6,
        product_name: None,
        serial_number: None,
        output_report_len: 48,
    }
}

fn macro_r3() -> Macro {
    Macro {
        id: "m".into(),
        name: "M".into(),
        description: String::new(),
        enabled: true,
        steps: vec![
            MacroStep {
                id: "a".into(),
                buttons: vec![MacroButton::North],
                hold_ms: 40,
                delay_after_ms: 40,
                kind: nexus_macro_engine::StepKind::Tap,
            },
            MacroStep {
                id: "b".into(),
                buttons: vec![MacroButton::North],
                hold_ms: 40,
                delay_after_ms: 40,
                kind: nexus_macro_engine::StepKind::Tap,
            },
        ],
        trigger: Some(MacroButton::RightStick),
        mode: PlaybackMode::RepeatWhileHeld,
        repeat_delay_ms: 40,
        block_trigger: true,
        activation_ms: 0,
        repeat_count: 1,
        created_at_ms: 0,
        updated_at_ms: 0,
    }
}

/// A report handler wired to a real engine `Shared`, Xbox 360 output and a
/// playing Repeat While Held macro: the production hot path, minus USB.
fn handler() -> (Engine, Box<dyn SessionHandler>, Arc<AtomicU64>) {
    handler_for(VirtualOutputKind::Xbox360)
}

fn handler_for(output: VirtualOutputKind) -> (Engine, Box<dyn SessionHandler>, Arc<AtomicU64>) {
    let stamp = Arc::new(AtomicU64::new(0));
    let s = stamp.clone();
    let factory: OutputBackendFactory = Arc::new(move || {
        Box::new(TimestampPad {
            last_submit_ns: s.clone(),
            kind: VirtualOutputKind::Disabled,
        })
    });
    let e = Engine::start(
        Arc::new(MockHidBackend::new()),
        vec![Arc::new(nexus_dualsense::DualSenseDriver)],
        factory.clone(),
        EngineConfig {
            initial_output: output,
            hotplug: false,
            // Idle ticks here simulate a pause with a macro playing; keep it
            // playing however long the measurement takes (not an X18 test).
            silent_input_limit: Duration::from_secs(3600),
            ..Default::default()
        },
    );
    e.set_macros(vec![macro_r3()]);
    let h = new_session_handler(&e.shared, &factory, &device());
    (e, h, stamp)
}

fn held_report() -> Vec<u8> {
    let mut p = Payload::neutral();
    p.buttons[1] |= 0x80; // R3 held: the macro keeps playing
    p.usb_report()
}

fn pct(mut v: Vec<u64>) -> (u64, u64, u64, u64) {
    v.sort_unstable();
    let at = |q: f64| v[((v.len() - 1) as f64 * q) as usize];
    (at(0.5), at(0.99), at(0.999), *v.last().unwrap())
}

#[test]
#[ignore]
fn hotpath_benchmark() {
    let (e, mut h, stamp) = handler();
    let raw = held_report();
    let mut parser = DualSenseParser::new(ConnectionType::Usb);
    // Released first, so the held trigger is a fresh press and the macro plays.
    let idle = Payload::neutral().usb_report();
    h.on_report(&idle, parser.parse(&idle));
    for _ in 0..2_000 {
        h.on_report(&raw, parser.parse(&raw)); // warm up
    }
    let n = 200_000;
    let (mut to_submit, mut total) = (Vec::with_capacity(n), Vec::with_capacity(n));
    let mut parse = Vec::with_capacity(n);
    for _ in 0..n {
        let p0 = epoch().elapsed().as_nanos() as u64;
        let parsed = parser.parse(&raw);
        parse.push(epoch().elapsed().as_nanos() as u64 - p0);
        let start = epoch().elapsed().as_nanos() as u64;
        h.on_report(&raw, parsed);
        let end = epoch().elapsed().as_nanos() as u64;
        to_submit.push(stamp.load(Ordering::Acquire).saturating_sub(start));
        total.push(end - start);
    }
    let (_, allocs) = count_allocs(|| {
        for _ in 0..1000 {
            h.on_report(&raw, parser.parse(&raw));
        }
    });
    // The DualShock 4 parser on a comparable report (touch data present).
    let mut ds4 = nexus_dualshock4::DualShock4Parser::new();
    let mut ds4_report = nexus_dualshock4::synthetic::Report::neutral();
    ds4_report.touch_count = 1;
    let ds4_raw = ds4_report.usb_report();
    let mut ds4_parse = Vec::with_capacity(n);
    for _ in 0..n {
        let p0 = epoch().elapsed().as_nanos() as u64;
        let parsed = ds4.parse(&ds4_raw);
        ds4_parse.push(epoch().elapsed().as_nanos() as u64 - p0);
        std::hint::black_box(parsed.ok());
    }
    for (name, v) in [
        ("HID report parse", parse),
        ("HID report parse (DualShock 4)", ds4_parse),
        ("report entry -> virtual submit", to_submit),
        ("whole handler", total),
    ] {
        let (p50, p99, p999, max) = pct(v);
        println!("HOTPATH {name:<31} p50 {p50:>6} ns  p99 {p99:>6} ns  p99.9 {p999:>7} ns  max {max:>8} ns");
    }
    println!(
        "HOTPATH allocations per report: {:.2}",
        allocs as f64 / 1000.0
    );
    // The engine's own per-stage windows (last 256 reports), as shown in the app.
    let st = e.status().devices[0].stage_latency;
    for (name, x) in [
        ("stage: mapping", st.mapping),
        ("stage: macros", st.macros),
        ("stage: virtual output call", st.output),
    ] {
        println!(
            "HOTPATH {name:<31} p50 {:>6} ns  p99 {:>6} ns  max {:>8} ns",
            x.p50_ns, x.p99_ns, x.max_ns
        );
    }
}

#[test]
fn steady_state_reports_make_no_heap_allocations() {
    let (_e, mut h, stamp) = handler();
    let raw = held_report();
    let idle = Payload::neutral().usb_report();
    let mut parser = DualSenseParser::new(ConnectionType::Usb);
    h.on_report(&idle, parser.parse(&idle));
    for _ in 0..300 {
        h.on_report(&raw, parser.parse(&raw)); // macro starts and keeps repeating
    }
    let before = stamp.load(Ordering::Acquire);
    let ((), allocs) = count_allocs(|| {
        for _ in 0..1000 {
            let parsed = parser.parse(&raw);
            h.on_report(&raw, parsed);
        }
    });
    assert!(
        stamp.load(Ordering::Acquire) > before,
        "the virtual controller received the reports"
    );
    assert_eq!(
        allocs, 0,
        "per-report path must not allocate (was 6 per report)"
    );
}

#[test]
fn dualshock4_output_makes_no_heap_allocations_per_report() {
    let (e, mut h, stamp) = handler_for(VirtualOutputKind::DualShock4);
    let raw = held_report();
    let idle = Payload::neutral().usb_report();
    let mut parser = DualSenseParser::new(ConnectionType::Usb);
    h.on_report(&idle, parser.parse(&idle));
    for _ in 0..300 {
        h.on_report(&raw, parser.parse(&raw));
    }
    assert_eq!(
        e.status().devices[0].output.active,
        Some(VirtualOutputKind::DualShock4)
    );
    let before = stamp.load(Ordering::Acquire);
    let ((), allocs) = count_allocs(|| {
        for _ in 0..1000 {
            let parsed = parser.parse(&raw);
            h.on_report(&raw, parsed);
        }
    });
    assert!(stamp.load(Ordering::Acquire) > before);
    assert_eq!(allocs, 0, "DualShock 4 output must not allocate per report");
}

#[test]
fn idle_ticks_while_a_macro_plays_make_no_heap_allocations() {
    // Between reports (or when reports pause) a playing macro is advanced on
    // idle ticks. Those run as often as reads time out, so they must not
    // allocate either.
    let (_e, mut h, stamp) = handler();
    let raw = held_report();
    let idle = Payload::neutral().usb_report();
    let mut parser = DualSenseParser::new(ConnectionType::Usb);
    h.on_report(&idle, parser.parse(&idle));
    for _ in 0..50 {
        h.on_report(&raw, parser.parse(&raw)); // the macro starts and repeats
    }
    for _ in 0..50 {
        h.on_idle();
    }
    let before = stamp.load(Ordering::Acquire);
    let ((), allocs) = count_allocs(|| {
        for _ in 0..1000 {
            h.on_idle();
        }
    });
    assert!(
        stamp.load(Ordering::Acquire) > before,
        "idle ticks kept the playing macro going"
    );
    println!(
        "HOTPATH allocations per idle tick while playing: {:.2}",
        allocs as f64 / 1000.0
    );
    assert_eq!(
        allocs, 0,
        "idle ticks while a macro plays must not allocate"
    );
    // The reader asks for the next wake-up before every read.
    let (wake, allocs) = count_allocs(|| {
        let mut w = None;
        for _ in 0..1000 {
            w = h.next_wake();
        }
        w
    });
    assert!(wake.is_some(), "a playing macro has a next change");
    assert_eq!(allocs, 0, "next_wake must not allocate");
}

#[test]
fn dualshock4_steady_state_reports_make_no_heap_allocations() {
    use nexus_dualshock4::synthetic::{button, Report};
    let (e, _, stamp) = handler();
    let ds4 = ConnectedDevice {
        model: ControllerModel::DualShock4,
        product_id: nexus_dualshock4::PRODUCT_ID_DUALSHOCK4_V2,
        output_report_len: 32,
        ..device()
    };
    let factory: OutputBackendFactory = {
        let s = stamp.clone();
        Arc::new(move || {
            Box::new(TimestampPad {
                last_submit_ns: s.clone(),
                kind: VirtualOutputKind::Disabled,
            })
        })
    };
    let mut h = new_session_handler(&e.shared, &factory, &ds4);
    let mut parser = nexus_dualshock4::DualShock4Parser::new();
    let idle = Report::neutral().usb_report();
    let mut held = Report::neutral().press(button::R3); // the macro trigger
    held.touch_count = 1;
    held.lx = 10;
    let raw = held.usb_report();
    h.on_report(&idle, parser.parse(&idle));
    for _ in 0..300 {
        h.on_report(&raw, parser.parse(&raw));
    }
    let before = stamp.load(Ordering::Acquire);
    let ((), allocs) = count_allocs(|| {
        for _ in 0..1000 {
            let parsed = parser.parse(&raw);
            h.on_report(&raw, parsed);
        }
    });
    assert!(
        stamp.load(Ordering::Acquire) > before,
        "reports reached the virtual pad"
    );
    assert_eq!(
        allocs, 0,
        "the DualShock 4 path must not allocate per report"
    );
}

#[test]
fn stick_swapping_and_stick_buttons_make_no_heap_allocations() {
    use nexus_controller_core::Button;
    use nexus_input_processing::{ProcessingConfig, StickButtons, StickDirections, StickSource};
    let (e, _, stamp) = handler();
    let mut c = ProcessingConfig::default();
    c.stick_routing.left_output = StickSource::Right;
    c.stick_routing.right_output = StickSource::Left;
    c.left_stick.buttons = StickButtons {
        enabled: true,
        up: Some(Button::DpadUp),
        down: Some(Button::DpadDown),
        left: Some(Button::DpadLeft),
        right: Some(Button::RightTrigger),
        directions: StickDirections::Four,
        passthrough: true,
        ..StickButtons::default()
    };
    e.set_processing(c);
    let factory: OutputBackendFactory = {
        let s = stamp.clone();
        Arc::new(move || {
            Box::new(TimestampPad {
                last_submit_ns: s.clone(),
                kind: VirtualOutputKind::Disabled,
            })
        })
    };
    let mut h = new_session_handler(&e.shared, &factory, &device());
    // The left stick sweeps through every direction and the centre.
    let reports: Vec<Vec<u8>> = [
        (128, 0),
        (255, 0),
        (255, 128),
        (255, 255),
        (0, 255),
        (0, 0),
        (128, 128),
    ]
    .iter()
    .map(|&(lx, ly)| {
        let mut p = Payload::neutral();
        p.lx = lx;
        p.ly = ly;
        p.rx = 200;
        p.usb_report()
    })
    .collect();
    let mut parser = DualSenseParser::new(ConnectionType::Usb);
    for r in reports.iter().cycle().take(300) {
        h.on_report(r, parser.parse(r));
    }
    let before = stamp.load(Ordering::Acquire);
    let ((), allocs) = count_allocs(|| {
        for r in reports.iter().cycle().take(1000) {
            let parsed = parser.parse(r);
            h.on_report(r, parsed);
        }
    });
    assert!(stamp.load(Ordering::Acquire) > before);
    assert_eq!(allocs, 0, "stick mapping must not allocate per report");
}

/// A pad that, at submit time, records how many raw reports the history
/// already holds: proves output is sent before that report's bookkeeping.
struct OrderPad {
    shared: Arc<std::sync::OnceLock<Arc<Shared>>>,
    seen: Arc<Mutex<Vec<usize>>>,
}

impl VirtualControllerBackend for OrderPad {
    fn name(&self) -> &'static str {
        "order"
    }
    fn status(&self) -> BackendStatus {
        BackendStatus::Ready { version: None }
    }
    fn supports(&self, kind: VirtualOutputKind) -> bool {
        kind == VirtualOutputKind::Xbox360
    }
    fn connect(&mut self, _: VirtualOutputKind) -> Result<VirtualDeviceHandle, OutputError> {
        Ok(VirtualDeviceHandle(1))
    }
    fn update(&mut self, _: VirtualDeviceHandle, _: &ControllerState) -> Result<(), OutputError> {
        let raw = self
            .shared
            .get()
            .map_or(0, |s| s.telemetry.recent_raw(1000).len());
        self.seen.lock().unwrap().push(raw);
        Ok(())
    }
    fn disconnect(&mut self, _: VirtualDeviceHandle) -> Result<(), OutputError> {
        Ok(())
    }
}

#[test]
fn the_virtual_report_is_sent_before_diagnostics_bookkeeping() {
    let cell = Arc::new(std::sync::OnceLock::new());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (c, s) = (cell.clone(), seen.clone());
    let factory: OutputBackendFactory = Arc::new(move || {
        Box::new(OrderPad {
            shared: c.clone(),
            seen: s.clone(),
        })
    });
    let e = Engine::start(
        Arc::new(MockHidBackend::new()),
        vec![Arc::new(nexus_dualsense::DualSenseDriver)],
        factory.clone(),
        EngineConfig {
            initial_output: VirtualOutputKind::Xbox360,
            hotplug: false,
            ..Default::default()
        },
    );
    let _ = cell.set(e.shared.clone());
    let mut h = new_session_handler(&e.shared, &factory, &device());
    let raw = Payload::neutral().usb_report();
    let mut parser = DualSenseParser::new(ConnectionType::Usb);
    for _ in 0..3 {
        h.on_report(&raw, parser.parse(&raw));
    }
    // At each submit, the history held only the earlier reports.
    assert_eq!(*seen.lock().unwrap(), vec![0, 1, 2]);
    assert_eq!(
        e.recent_raw_reports(10).len(),
        3,
        "bookkeeping still happens"
    );
}

// ---- GameSir (XInput) ------------------------------------------------------

mod xinput {
    use super::*;
    use nexus_controller_core::HidConnection;
    use nexus_xinput::api::scripted::ScriptedXInput;
    use nexus_xinput::api::{Gamepad, SlotIdentity};
    use nexus_xinput::connection::{Pacer, XInputConnection};
    use nexus_xinput::report::{bits, XInputParser, REPORT_LEN};
    use nexus_xinput::{PollingMode, VirtualSlots, VENDOR_ID_GAMESIR};

    /// A clock that `wait` moves forward instantly, without allocating, so
    /// thousands of polls take no real time.
    struct StepPacer {
        base: Instant,
        offset_ns: Arc<AtomicU64>,
    }

    impl Pacer for StepPacer {
        fn now(&self) -> Instant {
            self.base + Duration::from_nanos(self.offset_ns.load(Ordering::Relaxed))
        }
        fn wait(&mut self, d: Duration) {
            self.offset_ns
                .fetch_add(d.as_nanos() as u64, Ordering::Relaxed);
        }
    }

    const IDENTITY: SlotIdentity = SlotIdentity {
        vendor_id: VENDOR_ID_GAMESIR,
        product_id: 0x1022,
        revision: 0x0100,
    };

    /// A connection to slot 3 of a scripted XInput, in `mode`.
    fn connection(mode: PollingMode) -> (Arc<ScriptedXInput>, XInputConnection, Arc<AtomicU64>) {
        let api = Arc::new(ScriptedXInput::new());
        api.plug(3, VENDOR_ID_GAMESIR, 0x1022);
        let clock = Arc::new(AtomicU64::new(0));
        let pacer = StepPacer {
            base: Instant::now(),
            offset_ns: clock.clone(),
        };
        let c = XInputConnection::new(
            api.clone(),
            3,
            IDENTITY,
            Box::new(pacer),
            VirtualSlots::new(),
        )
        .with_mode(mode);
        (api, c, clock)
    }

    fn device() -> ConnectedDevice {
        ConnectedDevice {
            id: DeviceId("xinput:slot3".into()),
            model: ControllerModel::GameSirG7Pro8K,
            connection: ConnectionType::Usb,
            origin: DeviceOrigin::Physical,
            vendor_id: VENDOR_ID_GAMESIR,
            product_id: 0x1022,
            product_name: None,
            serial_number: None,
            output_report_len: 0,
        }
    }

    fn pad(i: u32) -> Gamepad {
        Gamepad {
            // R3 held throughout: the macro keeps playing.
            buttons: bits::RIGHT_THUMB | if i.is_multiple_of(2) { bits::A } else { 0 },
            left_trigger: (i % 256) as u8,
            thumb_lx: (i as i16).wrapping_mul(97),
            thumb_ry: -(i as i16 % 3000),
            ..Default::default()
        }
    }

    #[test]
    fn xinput_polling_and_report_handling_make_no_heap_allocations() {
        let (e, _, stamp) = super::handler();
        let factory: OutputBackendFactory = {
            let s = stamp.clone();
            Arc::new(move || {
                Box::new(TimestampPad {
                    last_submit_ns: s.clone(),
                    kind: VirtualOutputKind::Disabled,
                })
            })
        };
        let mut h = new_session_handler(&e.shared, &factory, &device());
        let (api, mut c, clock) = connection(PollingMode::Maximum);
        let mut parser = XInputParser;
        let mut buf = [0u8; 64];
        let mut step = |i: u32, h: &mut Box<dyn SessionHandler>, c: &mut XInputConnection| {
            // The input changes on every 125 µs poll (8 kHz worst case), so
            // statistics windows close (and publish) during the measurement.
            clock.fetch_add(125_000, Ordering::Relaxed);
            api.press(3, pad(i));
            // Every poll: XInputGetState, change detection, statistics.
            let n = c.read_report(&mut buf, Duration::from_millis(8)).unwrap();
            assert_eq!(n, REPORT_LEN);
            let parsed = parser.parse(&buf[..n]);
            h.on_report(&buf[..n], parsed);
        };
        // Warm up: macro playing, statistics windows published once (the
        // first publish of a slot inserts it in the registry).
        for i in 0..6_000 {
            step(i, &mut h, &mut c);
        }
        assert!(nexus_xinput::stats::diagnostics(3).is_some(), "published");
        let before = stamp.load(Ordering::Acquire);
        let ((), allocs) = count_allocs(|| {
            // 1.25 s of polling: two statistics windows.
            for i in 6_000..16_000 {
                step(i, &mut h, &mut c);
            }
        });
        assert!(stamp.load(Ordering::Acquire) > before, "output received");
        assert_eq!(allocs, 0, "XInput poll → parse → handler must not allocate");
    }

    #[test]
    fn unchanged_polls_make_no_heap_allocations() {
        let (_api, mut c, _) = connection(PollingMode::Standard);
        let mut buf = [0u8; 64];
        for _ in 0..2_000 {
            c.read_report(&mut buf, Duration::from_millis(8)).unwrap();
        }
        let ((), allocs) = count_allocs(|| {
            for _ in 0..5_000 {
                // Nothing changes: polls until the 4 ms keepalive report.
                c.read_report(&mut buf, Duration::from_millis(8)).unwrap();
            }
        });
        assert_eq!(allocs, 0);
    }

    /// `cargo test --release -p nexus-engine xinput_benchmark -- --ignored
    /// --nocapture`. Measures NEXUS's own cost per poll with a scripted
    /// XInput (no Windows call), so the numbers exclude XInputGetState.
    #[test]
    #[ignore]
    fn xinput_benchmark() {
        let (e, _, stamp) = super::handler();
        let factory: OutputBackendFactory = {
            let s = stamp.clone();
            Arc::new(move || {
                Box::new(TimestampPad {
                    last_submit_ns: s.clone(),
                    kind: VirtualOutputKind::Disabled,
                })
            })
        };
        let mut h = new_session_handler(&e.shared, &factory, &device());
        let (api, mut c, _) = connection(PollingMode::Maximum);
        let mut parser = XInputParser;
        let mut buf = [0u8; 64];
        let n = 200_000u32;
        let (mut poll, mut parse, mut handle) = (
            Vec::with_capacity(n as usize),
            Vec::with_capacity(n as usize),
            Vec::with_capacity(n as usize),
        );
        for i in 0..n {
            api.press(3, pad(i));
            let t0 = epoch().elapsed().as_nanos() as u64;
            let len = c.read_report(&mut buf, Duration::from_millis(8)).unwrap();
            let t1 = epoch().elapsed().as_nanos() as u64;
            let parsed = parser.parse(&buf[..len]);
            let t2 = epoch().elapsed().as_nanos() as u64;
            h.on_report(&buf[..len], parsed);
            let t3 = epoch().elapsed().as_nanos() as u64;
            if i >= 2_000 {
                poll.push(t1 - t0);
                parse.push(t2 - t1);
                handle.push(t3 - t2);
            }
        }
        for (name, v) in [
            ("XInput poll (scripted API)", poll),
            ("XInput report parse", parse),
            ("whole handler", handle),
        ] {
            let (p50, p99, p999, max) = pct(v);
            println!("XINPUT {name:<28} p50 {p50:>6} ns  p99 {p99:>6} ns  p99.9 {p999:>7} ns  max {max:>8} ns");
        }
    }
}
