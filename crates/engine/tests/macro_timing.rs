//! Macro timing benchmark: when do macro presses and releases reach the
//! virtual controller, compared with when the macro says they should?
//!
//! ```text
//! cargo test --release -p nexus-engine --test macro_timing -- --ignored --nocapture --test-threads=1
//! ```
//!
//! SIMULATION, not hardware: a stand-in HID device sends a DualSense report
//! every 4 ms on a fixed schedule (a USB DualSense's pace) and its read blocks
//! until a report arrives or the read times out, like a Windows HID read.
//! The whole NEXUS engine runs on it (reader thread, parsing, processing,
//! macros), and a recording virtual controller timestamps every frame it is
//! sent. Error = when the press/release reached the virtual controller minus
//! when the macro's timeline put it, measured from the macro's first press.
//!
//! `NEXUS_TIMER_QUANTUM_US` rounds every read timeout up to that granularity,
//! to model an operating-system timer (e.g. 15625 for Windows' default
//! 15.6 ms resolution). Unset: this machine's own timers.
//! `NEXUS_TIMING_SCALE` (default 1.0) scales how many cycles are measured.
#![allow(clippy::field_reassign_with_default)]

use nexus_controller_core::{
    ControllerState, HidConnection, HidDeviceInfo, HidError, VirtualOutputKind,
};
use nexus_device_manager::{DeviceManagerConfig, HidBackend};
use nexus_dualsense::synthetic::Payload;
use nexus_engine::{supported_drivers, Engine, EngineConfig};
use nexus_macro_engine::{Macro, MacroButton, MacroStep, PlaybackMode, StepKind};
use nexus_virtual_controller::translate::{to_xusb, xusb};
use nexus_virtual_controller::{
    BackendStatus, OutputError, VirtualControllerBackend, VirtualDeviceHandle,
};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const PATH: &str = "timing-pad";
const REPORT_EVERY: Duration = Duration::from_millis(4);
const R3: u8 = 1;
const L3: u8 = 2;

type Queue = Arc<(Mutex<VecDeque<Vec<u8>>>, Condvar)>;

// ---- stand-in HID device -----------------------------------------------------

#[derive(Clone)]
struct Hid {
    q: Queue,
    present: Arc<AtomicBool>,
    quantum: Option<Duration>,
}

struct Conn {
    q: Queue,
    present: Arc<AtomicBool>,
    quantum: Option<Duration>,
}

impl HidBackend for Hid {
    fn name(&self) -> &'static str {
        "paced"
    }
    fn enumerate(&self, vendor_ids: &[u16]) -> Result<Vec<HidDeviceInfo>, HidError> {
        if !vendor_ids.contains(&0x054C) || !self.present.load(Ordering::Acquire) {
            return Ok(Vec::new());
        }
        Ok(vec![HidDeviceInfo {
            path: PATH.into(),
            vendor_id: 0x054C,
            product_id: 0x0CE6,
            usage_page: 1,
            usage: 5,
            input_report_len: 64,
            output_report_len: 48,
            product: Some("DualSense Wireless Controller".into()),
            ancestor_instance_ids: vec![
                r"USB\VID_054C&PID_0CE6&MI_03\x".into(),
                r"USB\VID_054C&PID_0CE6\y".into(),
                r"PCI\VEN_8086\z".into(),
            ],
            ..Default::default()
        }])
    }
    fn open(&self, _: &HidDeviceInfo) -> Result<Box<dyn HidConnection>, HidError> {
        Ok(Box::new(Conn {
            q: self.q.clone(),
            present: self.present.clone(),
            quantum: self.quantum,
        }))
    }
}

impl HidConnection for Conn {
    fn read_report(&mut self, buf: &mut [u8], timeout: Duration) -> Result<usize, HidError> {
        if !self.present.load(Ordering::Acquire) {
            return Err(HidError::Disconnected);
        }
        // An OS timer only fires on its own ticks: round the timeout up.
        let timeout = match self.quantum {
            Some(q) if !timeout.is_zero() => {
                let n = timeout.as_nanos().div_ceil(q.as_nanos()) as u32;
                q * n
            }
            _ => timeout,
        };
        let (q, ready) = &*self.q;
        let guard = q.lock().unwrap();
        let (mut guard, _) = ready
            .wait_timeout_while(guard, timeout, |q| {
                q.is_empty() && self.present.load(Ordering::Acquire)
            })
            .unwrap();
        if !self.present.load(Ordering::Acquire) {
            return Err(HidError::Disconnected);
        }
        Ok(guard.pop_front().map_or(0, |r| {
            buf[..r.len()].copy_from_slice(&r);
            r.len()
        }))
    }
    fn get_feature_report(&mut self, buf: &mut [u8]) -> Result<usize, HidError> {
        Ok(buf.len())
    }
    fn write_output_report(&mut self, r: &[u8]) -> Result<usize, HidError> {
        Ok(r.len())
    }
}

/// Sends a report every 4 ms on a fixed schedule (no drift), with the
/// triggers in `held` (R3 / L3 bits).
fn feeder(q: Queue, held: Arc<AtomicU8>, stop: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut next = Instant::now();
        while !stop.load(Ordering::Acquire) {
            let h = held.load(Ordering::Acquire);
            let mut p = Payload::neutral();
            if h & R3 != 0 {
                p.buttons[1] |= 0x80;
            }
            if h & L3 != 0 {
                p.buttons[1] |= 0x40;
            }
            {
                let (lock, ready) = &*q;
                let mut q = lock.lock().unwrap();
                q.push_back(p.usb_report());
                while q.len() > 64 {
                    q.pop_front();
                }
                ready.notify_all();
            }
            next += REPORT_EVERY;
            let now = Instant::now();
            if next > now {
                std::thread::sleep(next - now);
            }
        }
    })
}

// ---- recording virtual controller ----------------------------------------------

/// Every change of the Xbox button bits, with when it was sent.
type Edges = Arc<Mutex<Vec<(Instant, u16)>>>;

struct Recorder {
    edges: Edges,
    last: u16,
}

impl VirtualControllerBackend for Recorder {
    fn name(&self) -> &'static str {
        "recorder"
    }
    fn status(&self) -> BackendStatus {
        BackendStatus::Ready { version: None }
    }
    fn supports(&self, k: VirtualOutputKind) -> bool {
        k == VirtualOutputKind::Xbox360
    }
    fn connect(&mut self, _: VirtualOutputKind) -> Result<VirtualDeviceHandle, OutputError> {
        Ok(VirtualDeviceHandle(1))
    }
    fn update(&mut self, _: VirtualDeviceHandle, s: &ControllerState) -> Result<(), OutputError> {
        let now = Instant::now();
        let b = to_xusb(s).buttons;
        if b != self.last {
            self.last = b;
            self.edges.lock().unwrap().push((now, b));
        }
        Ok(())
    }
    fn disconnect(&mut self, _: VirtualDeviceHandle) -> Result<(), OutputError> {
        Ok(())
    }
}

// ---- rig ----------------------------------------------------------------------------

/// Where the controller reports come from.
enum Source {
    /// The stand-in HID device above (any OS).
    Simulated(Hid),
    /// A ViGEmBus virtual DualShock 4, read through Windows' HID stack by
    /// NEXUS's real Windows reader (`device-manager/src/windows.rs`).
    #[cfg(windows)]
    VirtualDs4 { plugged: Arc<AtomicBool> },
}

struct Rig {
    engine: Engine,
    source: Source,
    held: Arc<AtomicU8>,
    edges: Edges,
    stop: Arc<AtomicBool>,
    feeder: Option<std::thread::JoinHandle<()>>,
}

fn start_engine(hid: Arc<dyn HidBackend>, edges: &Edges) -> Engine {
    let e2 = edges.clone();
    Engine::start(
        hid,
        supported_drivers(),
        Arc::new(move || {
            Box::new(Recorder {
                edges: e2.clone(),
                last: 0,
            })
        }),
        EngineConfig {
            initial_output: VirtualOutputKind::Xbox360,
            hotplug: false,
            devices: DeviceManagerConfig {
                scan_interval: Duration::from_millis(20),
                ..Default::default() // production read timeout (100 ms)
            },
            ..Default::default()
        },
    )
}

impl Rig {
    fn simulated() -> Self {
        let quantum = std::env::var("NEXUS_TIMER_QUANTUM_US")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|v| *v > 0)
            .map(Duration::from_micros);
        let hid = Hid {
            q: Arc::new((Mutex::new(VecDeque::new()), Condvar::new())),
            present: Arc::new(AtomicBool::new(true)),
            quantum,
        };
        let edges: Edges = Arc::default();
        let engine = start_engine(Arc::new(hid.clone()), &edges);
        let held = Arc::new(AtomicU8::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let feeder = Some(feeder(hid.q.clone(), held.clone(), stop.clone()));
        let rig = Rig {
            engine,
            source: Source::Simulated(hid),
            held,
            edges,
            stop,
            feeder,
        };
        rig.wait_connected();
        rig
    }

    #[cfg(windows)]
    fn windows_virtual_ds4() -> Self {
        let edges: Edges = Arc::default();
        let held = Arc::new(AtomicU8::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let plugged = Arc::new(AtomicBool::new(true));
        let hid = real_hid::OwnVirtualDs4::new();
        let engine = start_engine(Arc::new(hid), &edges);
        let feeder = Some(real_hid::feeder(
            held.clone(),
            plugged.clone(),
            stop.clone(),
        ));
        let rig = Rig {
            engine,
            source: Source::VirtualDs4 { plugged },
            held,
            edges,
            stop,
            feeder,
        };
        rig.wait_connected();
        rig
    }

    /// Unplugs the controller (the stand-in stops answering, or the virtual
    /// DualShock 4 is removed from Windows).
    fn unplug(&self) {
        match &self.source {
            Source::Simulated(hid) => {
                hid.present.store(false, Ordering::Release);
                hid.q.1.notify_all();
            }
            #[cfg(windows)]
            Source::VirtualDs4 { plugged } => plugged.store(false, Ordering::Release),
        }
    }

    fn replug(&self) {
        match &self.source {
            Source::Simulated(hid) => hid.present.store(true, Ordering::Release),
            #[cfg(windows)]
            Source::VirtualDs4 { plugged } => plugged.store(true, Ordering::Release),
        }
        self.wait_connected();
    }

    fn wait_connected(&self) {
        let deadline = Instant::now() + Duration::from_secs(15);
        while !self
            .engine
            .status()
            .devices
            .first()
            .is_some_and(|d| d.input.is_some())
        {
            assert!(Instant::now() < deadline, "controller connects");
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    fn take_edges(&self) -> Vec<(Instant, u16)> {
        std::mem::take(&mut *self.edges.lock().unwrap())
    }

    fn hold(&self, triggers: u8) {
        self.held.store(triggers, Ordering::Release);
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.engine.shutdown();
        self.stop.store(true, Ordering::Release);
        if let Some(f) = self.feeder.take() {
            let _ = f.join();
        }
    }
}

/// The Windows input side: NEXUS's real Windows HID backend, limited to the
/// virtual DualShock 4 this benchmark creates, fed by ViGEmBus every 4 ms.
#[cfg(windows)]
mod real_hid {
    use super::{L3, R3, REPORT_EVERY};
    use nexus_controller_core::{
        Button, ControllerState, HidConnection, HidDeviceInfo, HidError, VirtualOutputKind,
    };
    use nexus_device_manager::HidBackend;
    use nexus_dualshock4::{PRODUCT_ID_DUALSHOCK4_V1, VENDOR_ID_SONY};
    use nexus_virtual_controller::vigem::ViGEmBackend;
    use nexus_virtual_controller::{BackendStatus, VirtualControllerBackend};
    use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
    use std::sync::Arc;
    use std::time::Instant;

    /// Only 054C:05C4 game-controller collections that were **not** present
    /// when the benchmark started, so a physical DualSense or DualShock 4
    /// plugged in at the same time is never opened. NEXUS normally refuses
    /// to read virtual devices (it would read its own output); for this
    /// measurement the virtual pad stands in for a controller, so its
    /// ancestry is replaced by a USB one before the engine sees it.
    pub struct OwnVirtualDs4 {
        inner: Arc<dyn HidBackend>,
        before: Vec<String>,
    }

    impl OwnVirtualDs4 {
        pub fn new() -> Self {
            let inner = nexus_device_manager::platform_backend();
            let before = inner
                .enumerate(&[VENDOR_ID_SONY])
                .expect("HID enumeration")
                .into_iter()
                .map(|d| d.path)
                .collect();
            Self { inner, before }
        }
    }

    impl HidBackend for OwnVirtualDs4 {
        fn name(&self) -> &'static str {
            "windows-hid (benchmark's own virtual DualShock 4 only)"
        }
        fn enumerate(&self, vendor_ids: &[u16]) -> Result<Vec<HidDeviceInfo>, HidError> {
            Ok(self
                .inner
                .enumerate(vendor_ids)?
                .into_iter()
                .filter(|d| {
                    d.vendor_id == VENDOR_ID_SONY
                        && d.product_id == PRODUCT_ID_DUALSHOCK4_V1
                        && d.usage_page == 1
                        && d.usage == 5
                        && !self.before.contains(&d.path)
                })
                .map(|mut d| {
                    d.ancestor_instance_ids = vec![
                        r"USB\VID_054C&PID_05C4\benchmark".into(),
                        r"PCI\VEN_8086&DEV_A36D\benchmark".into(),
                    ];
                    d
                })
                .collect())
        }
        fn open(&self, d: &HidDeviceInfo) -> Result<Box<dyn HidConnection>, HidError> {
            self.inner.open(d)
        }
    }

    /// Creates the virtual DualShock 4 and sends a report every 4 ms on a
    /// fixed schedule (`std::thread::sleep` uses a high-resolution timer on
    /// current Windows), with R3/L3 pressed per `held`. Clearing `plugged`
    /// removes the device; setting it creates a new one.
    pub fn feeder(
        held: Arc<AtomicU8>,
        plugged: Arc<AtomicBool>,
        stop: Arc<AtomicBool>,
    ) -> std::thread::JoinHandle<()> {
        let mut vigem = ViGEmBackend::new();
        if let BackendStatus::Unavailable { reason } = vigem.status() {
            panic!("ViGEmBus is needed for this benchmark: {reason}");
        }
        std::thread::spawn(move || {
            let mut pad = None;
            let mut next = Instant::now();
            while !stop.load(Ordering::Acquire) {
                match (plugged.load(Ordering::Acquire), pad) {
                    (true, None) => {
                        pad = Some(
                            vigem
                                .connect(VirtualOutputKind::DualShock4)
                                .expect("create the virtual DualShock 4"),
                        );
                    }
                    (false, Some(h)) => {
                        let _ = vigem.disconnect(h);
                        pad = None;
                    }
                    _ => {}
                }
                if let Some(h) = pad {
                    let h_bits = held.load(Ordering::Acquire);
                    let mut s = ControllerState::default();
                    Button::RightStick.set(&mut s, h_bits & R3 != 0);
                    Button::LeftStick.set(&mut s, h_bits & L3 != 0);
                    vigem.update(h, &s).expect("submit a DualShock 4 report");
                }
                next += REPORT_EVERY;
                let now = Instant::now();
                if next > now {
                    std::thread::sleep(next - now);
                } else {
                    next = now;
                }
            }
            if let Some(h) = pad {
                let _ = vigem.disconnect(h);
            }
        })
    }
}

fn tap_macro(
    id: &str,
    trigger: MacroButton,
    button: MacroButton,
    hold_ms: u32,
    wait_ms: u32,
    mode: PlaybackMode,
) -> Macro {
    Macro {
        id: id.into(),
        name: id.into(),
        description: String::new(),
        enabled: true,
        steps: vec![MacroStep {
            id: "s".into(),
            buttons: vec![button],
            hold_ms,
            delay_after_ms: wait_ms,
            kind: StepKind::Tap,
        }],
        trigger: Some(trigger),
        mode,
        repeat_delay_ms: 0,
        block_trigger: true,
        activation_ms: 0,
        repeat_count: 1,
        created_at_ms: 0,
        updated_at_ms: 0,
    }
}

// ---- analysis -------------------------------------------------------------------------

#[derive(Default)]
struct Errors {
    press: Vec<i64>,
    release: Vec<i64>,
}

/// Matches the on/off edges of `bit` to a timeline that presses at
/// `k × cycle` and releases at `k × cycle + hold`, from the first press.
/// Edges at or after `until` (when the trigger was let go, which ends the
/// macro wherever it is) are not part of the timeline and are left out.
fn analyse(
    edges: &[(Instant, u16)],
    bit: u16,
    hold: Duration,
    cycle: Duration,
    until: Instant,
) -> Errors {
    let mut out = Errors::default();
    let mut prev = false;
    let mut start: Option<Instant> = None;
    for (t, b) in edges.iter().filter(|(t, _)| *t < until) {
        let on = b & bit != 0;
        if on == prev {
            continue;
        }
        prev = on;
        let Some(s) = start else {
            if on {
                start = Some(*t);
            }
            continue;
        };
        let since = t.saturating_duration_since(s).as_micros() as i64;
        let c = cycle.as_micros() as i64;
        let h = hold.as_micros() as i64;
        if std::env::var("NEXUS_TIMING_DEBUG").is_ok() {
            let k = (since + c / 2) / c;
            let err = if on {
                since - k * c
            } else {
                since - ((since - h + c / 2).div_euclid(c) * c + h)
            };
            if err > 1000 {
                eprintln!("DEBUG outlier on={on} since={since}us err={err}us cycle={c}us");
            }
        }
        if on {
            let k = (since + c / 2) / c;
            out.press.push(since - k * c);
        } else {
            let k = (since - h + c / 2).div_euclid(c);
            out.release.push(since - (k * c + h));
        }
    }
    out
}

fn pct(mut v: Vec<i64>) -> String {
    if v.is_empty() {
        return "no samples".into();
    }
    v.sort_unstable();
    let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
    let ms = |us: i64| us as f64 / 1000.0;
    // "Missed": later than one controller report (4 ms), the most a step
    // could be late before Phase 4's scheduled wake-ups.
    let late = |us: i64| v.iter().filter(|e| **e > us).count();
    format!(
        "n {:>4}  median {:>6.3} ms  p95 {:>6.3}  p99 {:>6.3}  max {:>6.3}  min {:>6.3}  >1ms {}  missed(>4ms) {}",
        v.len(),
        ms(at(0.5)),
        ms(at(0.95)),
        ms(at(0.99)),
        ms(*v.last().unwrap()),
        ms(v[0]),
        late(1000),
        late(4000)
    )
}

fn report(name: &str, e: Errors) {
    println!("MACROTIMING {name:<34} press   {}", pct(e.press));
    println!("MACROTIMING {name:<34} release {}", pct(e.release));
}

fn scale() -> f64 {
    std::env::var("NEXUS_TIMING_SCALE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1.0)
}

fn cycles(cycle: Duration) -> u32 {
    // About 40 edges for short cycles, at least 12 cycles for long ones.
    let n = (8_000.0 / cycle.as_millis() as f64).clamp(12.0, 40.0) * scale();
    n.max(4.0) as u32
}

/// Process CPU time (user + system) from /proc, where available.
fn cpu_time() -> Option<Duration> {
    let s = std::fs::read_to_string("/proc/self/stat").ok()?;
    let rest = &s[s.rfind(')')? + 2..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    let ticks: u64 = f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?;
    Some(Duration::from_millis(ticks * 10)) // USER_HZ = 100 on Linux
}

fn rss_kib() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = s.lines().find(|l| l.starts_with("VmRSS:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

// ---- scenarios --------------------------------------------------------------------------

fn repeat_while_held(rig: &Rig, name: &str, hold_ms: u32, wait_ms: u32) {
    rig.engine.set_macros(vec![tap_macro(
        "m",
        MacroButton::RightStick,
        MacroButton::South,
        hold_ms,
        wait_ms,
        PlaybackMode::RepeatWhileHeld,
    )]);
    std::thread::sleep(Duration::from_millis(60));
    rig.take_edges();
    let cycle = Duration::from_millis(u64::from(hold_ms + wait_ms));
    rig.hold(R3);
    std::thread::sleep(cycle * cycles(cycle) + Duration::from_millis(5));
    let until = Instant::now();
    rig.hold(0);
    std::thread::sleep(Duration::from_millis(40));
    let e = analyse(
        &rig.take_edges(),
        xusb::A,
        Duration::from_millis(hold_ms.into()),
        cycle,
        until,
    );
    report(name, e);
}

/// `NEXUS_TIMING_ONLY=<word>` runs only the sections whose name contains it.
fn wanted(section: &str) -> bool {
    std::env::var("NEXUS_TIMING_ONLY").map_or(true, |w| section.contains(&w))
}

#[test]
#[ignore = "benchmark: run with --release --ignored --nocapture"]
fn macro_timing_benchmark() {
    let rig = Rig::simulated();
    println!(
        "MACROTIMING setup: SIMULATED HID device; report every {:?}; read timeout 100 ms; timer quantum {}",
        REPORT_EVERY,
        std::env::var("NEXUS_TIMER_QUANTUM_US")
            .map_or("none (this machine)".into(), |v| format!("{v} us"))
    );
    run_scenarios(&rig);
}

/// The same scenarios through Windows itself: a ViGEmBus virtual DualShock 4
/// sends a report every 4 ms, Windows' HID stack delivers it, and NEXUS's
/// real Windows reader (overlapped reads, the high-resolution wait for macro
/// steps) reads it. Needs Windows 10 1803+ with ViGEmBus; no controller.
///
/// ```text
/// cargo test --release -p nexus-engine --test macro_timing macro_timing_windows -- --ignored --nocapture --test-threads=1
/// ```
#[cfg(windows)]
#[test]
#[ignore = "needs Windows with ViGEmBus; run with --release --ignored --nocapture"]
fn macro_timing_windows_hid() {
    let rig = Rig::windows_virtual_ds4();
    println!(
        "MACROTIMING setup: WINDOWS HID (ViGEmBus virtual DualShock 4 as the controller); report every {REPORT_EVERY:?}; read timeout 100 ms"
    );
    run_scenarios(&rig);
}

fn run_scenarios(rig: &Rig) {
    // Press lengths with a 50 ms wait, then short and long waits.
    if wanted("press") {
        for hold in [20u32, 30, 50, 100, 250, 500, 1000] {
            repeat_while_held(rig, &format!("repeat-while-held press {hold} ms"), hold, 50);
        }
        for wait in [10u32, 20, 100, 250, 500] {
            repeat_while_held(
                rig,
                &format!("repeat-while-held 50 ms, wait {wait} ms"),
                50,
                wait,
            );
        }
        back_to_back(rig);
        play_once(rig);
    }

    // Toggle: one press turns it on, a second turns it off.
    rig.engine.set_macros(vec![tap_macro(
        "t",
        MacroButton::RightStick,
        MacroButton::South,
        50,
        50,
        PlaybackMode::Toggle,
    )]);
    std::thread::sleep(Duration::from_millis(60));
    rig.take_edges();
    rig.hold(R3);
    std::thread::sleep(Duration::from_millis(20));
    rig.hold(0);
    std::thread::sleep(Duration::from_millis(100) * cycles(Duration::from_millis(100)));
    let until = Instant::now();
    rig.hold(R3);
    std::thread::sleep(Duration::from_millis(20));
    rig.hold(0);
    std::thread::sleep(Duration::from_millis(60));
    report(
        "toggle 50 ms / 50 ms",
        analyse(
            &rig.take_edges(),
            xusb::A,
            Duration::from_millis(50),
            Duration::from_millis(100),
            until,
        ),
    );

    // Two macros at once, different cycles.
    rig.engine.set_macros(vec![
        tap_macro(
            "a",
            MacroButton::RightStick,
            MacroButton::South,
            50,
            50,
            PlaybackMode::RepeatWhileHeld,
        ),
        tap_macro(
            "b",
            MacroButton::LeftStick,
            MacroButton::East,
            40,
            35,
            PlaybackMode::RepeatWhileHeld,
        ),
    ]);
    std::thread::sleep(Duration::from_millis(60));
    rig.take_edges();
    rig.hold(R3 | L3);
    std::thread::sleep(Duration::from_millis(4000).mul_f64(scale()));
    let until = Instant::now();
    rig.hold(0);
    std::thread::sleep(Duration::from_millis(40));
    let edges = rig.take_edges();
    report(
        "two macros: A (50/50)",
        analyse(
            &edges,
            xusb::A,
            Duration::from_millis(50),
            Duration::from_millis(100),
            until,
        ),
    );
    report(
        "two macros: B (40/35)",
        analyse(
            &edges,
            xusb::B,
            Duration::from_millis(40),
            Duration::from_millis(75),
            until,
        ),
    );

    // Stop All in the middle of a 500 ms press: time until the release.
    rig.engine.set_macros(vec![tap_macro(
        "s",
        MacroButton::RightStick,
        MacroButton::South,
        500,
        100,
        PlaybackMode::Toggle,
    )]);
    std::thread::sleep(Duration::from_millis(60));
    let mut stop_latency = Vec::new();
    for i in 0..((20.0 * scale()) as u32).max(3) {
        rig.take_edges();
        rig.hold(R3);
        std::thread::sleep(Duration::from_millis(20));
        rig.hold(0);
        std::thread::sleep(Duration::from_millis(100 + u64::from(i % 7) * 13));
        let asked = Instant::now();
        rig.engine.stop_all_macros();
        std::thread::sleep(Duration::from_millis(60));
        let released = rig
            .take_edges()
            .into_iter()
            .find(|(t, b)| *t >= asked && b & xusb::A == 0)
            .map(|(t, _)| t.saturating_duration_since(asked).as_micros() as i64);
        stop_latency.push(released.expect("Stop All released the button"));
        std::thread::sleep(Duration::from_millis(40));
    }
    println!(
        "MACROTIMING {:<34} {}",
        "Stop All mid-press -> release",
        pct(stop_latency)
    );

    // CPU and memory: idle (no input change), input streaming, macro playing.
    for (name, triggers, macros) in [
        ("cpu: controller idle", 0u8, false),
        ("cpu: macro playing (RWH 50/50)", R3, true),
    ] {
        rig.engine.set_macros(if macros {
            vec![tap_macro(
                "c",
                MacroButton::RightStick,
                MacroButton::South,
                50,
                50,
                PlaybackMode::RepeatWhileHeld,
            )]
        } else {
            Vec::new()
        });
        rig.hold(triggers);
        std::thread::sleep(Duration::from_millis(200));
        let (c0, w0) = (cpu_time(), Instant::now());
        std::thread::sleep(Duration::from_secs(5).mul_f64(scale().max(0.4)));
        match (c0, cpu_time()) {
            (Some(a), Some(b)) => println!(
                "MACROTIMING {name:<34} {:>5.2} % of one core (process, incl. the report feeder); RSS {} KiB",
                (b - a).as_secs_f64() / w0.elapsed().as_secs_f64() * 100.0,
                rss_kib().unwrap_or(0)
            ),
            _ => println!("MACROTIMING {name:<34} CPU time not available on this OS"),
        }
        rig.hold(0);
    }
    rig.engine.set_macros(Vec::new());

    // Disconnect in the middle of a press: time until the neutral frame.
    if !wanted("unplug") {
        return;
    }
    rig.engine.set_macros(vec![tap_macro(
        "d",
        MacroButton::RightStick,
        MacroButton::South,
        1000,
        50,
        PlaybackMode::RepeatWhileHeld,
    )]);
    // Let the reader adopt the macro with the trigger up (a trigger held
    // through a reload is latched until released, by design).
    rig.hold(0);
    std::thread::sleep(Duration::from_millis(60));
    let mut unplug_latency = Vec::new();
    for _ in 0..((8.0 * scale()) as u32).max(2) {
        rig.take_edges();
        rig.hold(R3);
        std::thread::sleep(Duration::from_millis(200));
        if std::env::var("NEXUS_TIMING_DEBUG").is_ok() {
            let st = rig.engine.status();
            let d = st.devices.first();
            eprintln!(
                "DEBUG before unplug: playing {:?}; output {:?}; processed south {:?}; macros armed {}",
                d.map(|d| d.playing_macros.clone()),
                d.map(|d| d.output.active),
                d.and_then(|d| d.processed.map(|p| p.buttons.south)),
                st.macros.armed
            );
        }
        let asked = Instant::now();
        rig.unplug();
        // Windows reports a removed device to a pending read within a few
        // milliseconds, but give it room.
        std::thread::sleep(Duration::from_millis(if cfg!(windows) { 600 } else { 150 }));
        let edges = rig.take_edges();
        let released = edges
            .iter()
            .find(|(t, b)| *t >= asked && b & xusb::A == 0)
            .map(|(t, _)| t.saturating_duration_since(asked).as_micros() as i64);
        let Some(released) = released else {
            panic!(
                "unplugging released the button; edges (ms from unplug, buttons): {:?}",
                edges
                    .iter()
                    .map(|(t, b)| (
                        t.saturating_duration_since(asked).as_micros() as i64
                            - asked.saturating_duration_since(*t).as_micros() as i64,
                        *b
                    ))
                    .collect::<Vec<_>>()
            );
        };
        unplug_latency.push(released);
        rig.hold(0);
        rig.replug();
    }
    println!(
        "MACROTIMING {:<34} {}",
        "unplug mid-press -> release",
        pct(unplug_latency)
    );

    // Profile switch (macros reloaded), output switched off, NEXUS closed,
    // each in the middle of a press: time until the button is released.
    release_after(
        rig,
        "profile switch mid-press -> release",
        |r| r.engine.set_macros(Vec::new()),
        |_| {},
    );
    release_after(
        rig,
        "output off mid-press -> release",
        |r| r.engine.set_output_mode(VirtualOutputKind::Disabled),
        |r| {
            r.engine.set_output_mode(VirtualOutputKind::Xbox360);
            std::thread::sleep(Duration::from_millis(200));
        },
    );
    rig.engine.set_macros(vec![long_press()]);
    rig.hold(0);
    std::thread::sleep(Duration::from_millis(60));
    rig.take_edges();
    rig.hold(R3);
    std::thread::sleep(Duration::from_millis(200));
    let asked = Instant::now();
    rig.engine.shutdown();
    let edges = rig.take_edges();
    let released = edges
        .iter()
        .find(|(t, b)| *t >= asked && b & xusb::A == 0)
        .map(|(t, _)| t.saturating_duration_since(asked).as_micros() as i64)
        .expect("closing NEXUS mid-press released the button");
    assert_eq!(
        edges.last().map(|e| e.1),
        Some(0),
        "nothing held after shutdown"
    );
    println!(
        "MACROTIMING {:<34} {}",
        "shutdown mid-press -> release",
        pct(vec![released])
    );
}

/// Repeat While Held, 1 s press: long enough that a release inside it can
/// only come from the action being measured.
fn long_press() -> Macro {
    tap_macro(
        "l",
        MacroButton::RightStick,
        MacroButton::South,
        1000,
        50,
        PlaybackMode::RepeatWhileHeld,
    )
}

fn release_after(rig: &Rig, name: &str, act: impl Fn(&Rig), restore: impl Fn(&Rig)) {
    let mut latency = Vec::new();
    for _ in 0..((8.0 * scale()) as u32).max(2) {
        rig.engine.set_macros(vec![long_press()]);
        // Trigger up while the macros load (one held through a reload is
        // latched until released, by design).
        rig.hold(0);
        std::thread::sleep(Duration::from_millis(60));
        rig.take_edges();
        rig.hold(R3);
        std::thread::sleep(Duration::from_millis(200));
        let asked = Instant::now();
        act(rig);
        std::thread::sleep(Duration::from_millis(150));
        let released = rig
            .take_edges()
            .into_iter()
            .find(|(t, b)| *t >= asked && b & xusb::A == 0)
            .map(|(t, _)| t.saturating_duration_since(asked).as_micros() as i64);
        latency.push(released.unwrap_or_else(|| panic!("{name}: the button was released")));
        rig.hold(0);
        restore(rig);
    }
    println!("MACROTIMING {name:<34} {}", pct(latency));
}

/// Two steps with no wait between them (A 50 ms, then B 50 ms, wait 50 ms):
/// A's release and B's press should reach the virtual controller in the
/// same frame.
fn back_to_back(rig: &Rig) {
    let mut m = tap_macro(
        "b2b",
        MacroButton::RightStick,
        MacroButton::South,
        50,
        0,
        PlaybackMode::RepeatWhileHeld,
    );
    m.steps.push(MacroStep {
        id: "s2".into(),
        buttons: vec![MacroButton::East],
        hold_ms: 50,
        delay_after_ms: 50,
        kind: StepKind::Tap,
    });
    rig.engine.set_macros(vec![m]);
    std::thread::sleep(Duration::from_millis(60));
    rig.take_edges();
    let cycle = Duration::from_millis(150);
    rig.hold(R3);
    std::thread::sleep(cycle * cycles(cycle) + Duration::from_millis(5));
    let until = Instant::now();
    rig.hold(0);
    std::thread::sleep(Duration::from_millis(40));
    let edges = rig.take_edges();
    // A released -> B pressed: frames between the two edges.
    let mut gaps = Vec::new();
    let mut a_off: Option<Instant> = None;
    let mut prev = 0u16;
    for (t, b) in edges.iter().filter(|(t, _)| *t < until) {
        if prev & xusb::A != 0 && b & xusb::A == 0 {
            a_off = Some(*t);
        }
        if prev & xusb::B == 0 && b & xusb::B != 0 {
            if let Some(off) = a_off.take() {
                gaps.push(t.saturating_duration_since(off).as_micros() as i64);
            }
        }
        prev = *b;
    }
    let ms50 = Duration::from_millis(50);
    report(
        "wait 0 ms: step A (50 ms)",
        analyse(&edges, xusb::A, ms50, cycle, until),
    );
    println!(
        "MACROTIMING {:<34} {}",
        "wait 0 ms: A release -> B press gap",
        pct(gaps)
    );
}

/// Play Once, "play 10 times per press": 30 ms press, 30 ms wait.
fn play_once(rig: &Rig) {
    let mut m = tap_macro(
        "once",
        MacroButton::RightStick,
        MacroButton::South,
        30,
        30,
        PlaybackMode::Once,
    );
    m.repeat_count = 10;
    m.repeat_delay_ms = 0;
    rig.engine.set_macros(vec![m]);
    std::thread::sleep(Duration::from_millis(60));
    let (hold, cycle) = (Duration::from_millis(30), Duration::from_millis(60));
    let mut all = Errors::default();
    for _ in 0..((4.0 * scale()) as u32).max(2) {
        rig.take_edges();
        rig.hold(R3);
        std::thread::sleep(Duration::from_millis(20));
        rig.hold(0);
        std::thread::sleep(cycle * 10 + Duration::from_millis(100));
        let e = analyse(&rig.take_edges(), xusb::A, hold, cycle, Instant::now());
        all.press.extend(e.press);
        all.release.extend(e.release);
    }
    report("play once x10 (30 ms / 30 ms)", all);
}
