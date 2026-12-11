//! Controlled comparison: does the USB identity of the polled virtual pad
//! matter for the intermittent ViGEmBus -> XInput delivery degradation seen
//! after the GameSir stand-in step on the loopback runner?
//!
//! Two runs of the same code, differing only in the identity ViGEmBus gives
//! the pad under test:
//!
//! - `identity_gamesir`: `3537:1022`, the stand-in's identity;
//! - `identity_xbox360`: `045E:028E`, the standard Xbox 360 identity the
//!   ViGEmBus-only delivery check uses (`TargetId::XBOX360_WIRED`).
//!
//! Each run, as in `vigem_stand_in.rs`: an idle standard 045E:028E pad is
//! plugged first, then the pad under test. Then:
//!
//! 1. the 64-state delivery check on the pad under test (the same code as
//!    `vigem_delivery_check.rs`, `support/delivery.rs` in
//!    nexus-virtual-controller);
//! 2. for each polling mode, the stand-in's polling workload, unchanged:
//!    for 2.6 s, update the pad (`thumb_lx` += 97) and call `read_report`
//!    with a 1 ms timeout, in a loop; then the 64-state delivery check
//!    again, on the same pad, with the reader idle.
//!
//! Recorded per check: states delivered on the first send, after re-sends,
//! never; re-sends; p50 and max latency. Per mode: updates sent, reports
//! read, input changes the reader actually saw (a report whose stick value
//! differs from the previous report), and NEXUS's polling statistics.
//!
//! **The reader.** NEXUS's backend only opens GameSir controllers (and
//! refuses 045E:028E: production identity logic, unchanged here), so the
//! stand-in test can't read a standard pad. Both runs therefore build
//! NEXUS's production `XInputConnection` (pacing, statistics, the 250 ms
//! identity re-check) directly, over a copy of the production xinput1_4.dll
//! calls and high-resolution waitable timer (`src/windows.rs`, private to
//! the crate). The same reader for both identities; it never goes through
//! GameSir detection or exclusion.
//!
//! Everything is unplugged, and confirmed gone from XInput, before any
//! assertion; the pads' destructors unplug them if anything panics earlier.
//! Every check must deliver every state and the reader must see input
//! changes in every mode, else the run fails, listing everything that went
//! wrong. Results are also appended to `NEXUS_DELIVERY_LOG` for the
//! workflow's verdict step (`delivery` and `mode` lines).
//!
//! Needs Windows with ViGEmBus, so it is `#[ignore]`d:
//!
//! ```text
//! cargo test --release -p nexus-xinput --test vigem_identity_compare -- --ignored --nocapture --test-threads=1 --exact identity_gamesir
//! cargo test --release -p nexus-xinput --test vigem_identity_compare -- --ignored --nocapture --test-threads=1 --exact identity_xbox360
//! ```
#![cfg(windows)]

#[path = "../../virtual-controller/tests/support/delivery.rs"]
mod delivery;

use nexus_controller_core::HidConnection;
use nexus_xinput::api::{
    ApiError, BatteryInfo, BatteryKind, BatteryLevel, Gamepad, Sample, SlotIdentity, UsbDevice,
    XInputApi,
};
use nexus_xinput::connection::{Pacer, XInputConnection};
use nexus_xinput::report::{decode, REPORT_LEN};
use nexus_xinput::{set_polling_mode, stats, PollingMode, VirtualSlots, VENDOR_ID_GAMESIR};
use std::sync::Arc;
use std::time::{Duration, Instant};
use vigem_client::{Client, TargetId, XButtons, XGamepad, Xbox360Wired};

/// How long each polling mode runs, as in `vigem_stand_in.rs`.
const MODE_RUN: Duration = Duration::from_millis(2_600);

// ---------------------------------------------------------------------------
// Copy of the production XInput calls and timer (src/windows.rs).

mod win {
    use super::*;
    use std::mem::zeroed;
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HMODULE, WAIT_FAILED};
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    use windows_sys::Win32::System::Threading::{
        CreateWaitableTimerExW, GetCurrentThread, GetThreadTimes, SetWaitableTimer,
        WaitForSingleObject, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS,
    };

    const ERROR_SUCCESS: u32 = 0;
    const ERROR_DEVICE_NOT_CONNECTED: u32 = 1167;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct XInputGamepad {
        buttons: u16,
        left_trigger: u8,
        right_trigger: u8,
        thumb_lx: i16,
        thumb_ly: i16,
        thumb_rx: i16,
        thumb_ry: i16,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct XInputState {
        packet: u32,
        gamepad: XInputGamepad,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct XInputCapabilitiesEx {
        kind: u8,
        sub_type: u8,
        flags: u16,
        gamepad: XInputGamepad,
        vibration_left: u16,
        vibration_right: u16,
        vendor_id: u16,
        product_id: u16,
        product_version: u16,
        unknown1: u16,
        unknown2: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct XInputBatteryInformation {
        kind: u8,
        level: u8,
    }

    const _: () = assert!(std::mem::size_of::<XInputState>() == 16);
    const _: () = assert!(std::mem::size_of::<XInputCapabilitiesEx>() == 32);

    type GetStateFn = unsafe extern "system" fn(u32, *mut XInputState) -> u32;
    type GetCapabilitiesExFn =
        unsafe extern "system" fn(u32, u32, u32, *mut XInputCapabilitiesEx) -> u32;
    type GetBatteryFn = unsafe extern "system" fn(u32, u8, *mut XInputBatteryInformation) -> u32;

    pub struct TestXInput {
        get_state: Option<GetStateFn>,
        get_state_ex: Option<GetStateFn>,
        get_capabilities_ex: Option<GetCapabilitiesExFn>,
        get_battery: Option<GetBatteryFn>,
    }

    // SAFETY: plain function pointers into a DLL that is never unloaded;
    // XInput functions may be called from any thread.
    unsafe impl Send for TestXInput {}
    unsafe impl Sync for TestXInput {}

    fn proc(
        module: HMODULE,
        name: Result<&[u8], u16>,
    ) -> Option<unsafe extern "system" fn() -> isize> {
        let ptr = match name {
            Ok(n) => n.as_ptr(),
            Err(ordinal) => ordinal as usize as *const u8,
        };
        // SAFETY: loaded module; NUL-terminated name or an ordinal.
        unsafe { GetProcAddress(module, ptr) }
    }

    impl TestXInput {
        pub fn load() -> Self {
            let name: Vec<u16> = "xinput1_4.dll\0".encode_utf16().collect();
            // SAFETY: NUL-terminated name, System32 only, never freed.
            let module =
                unsafe { LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
            assert!(!module.is_null(), "xinput1_4.dll did not load");
            // SAFETY (transmutes): the signatures production uses.
            Self {
                get_state: proc(module, Ok(b"XInputGetState\0"))
                    .map(|f| unsafe { std::mem::transmute::<_, GetStateFn>(f) }),
                get_state_ex: proc(module, Err(100))
                    .map(|f| unsafe { std::mem::transmute::<_, GetStateFn>(f) }),
                get_capabilities_ex: proc(module, Err(108))
                    .map(|f| unsafe { std::mem::transmute::<_, GetCapabilitiesExFn>(f) }),
                get_battery: proc(module, Ok(b"XInputGetBatteryInformation\0"))
                    .map(|f| unsafe { std::mem::transmute::<_, GetBatteryFn>(f) }),
            }
        }
    }

    impl XInputApi for TestXInput {
        fn check(&self) -> Result<(), String> {
            match self.get_state {
                Some(_) => Ok(()),
                None => Err("xinput1_4.dll has no XInputGetState".into()),
            }
        }

        fn state(&self, slot: u8) -> Result<Sample, ApiError> {
            let Some(f) = self.get_state_ex.or(self.get_state) else {
                return Err(ApiError::NotConnected);
            };
            let mut s = XInputState::default();
            // SAFETY: valid, writable XINPUT_STATE.
            match unsafe { f(slot as u32, &mut s) } {
                ERROR_SUCCESS => Ok(Sample {
                    packet: s.packet,
                    pad: Gamepad {
                        buttons: s.gamepad.buttons,
                        left_trigger: s.gamepad.left_trigger,
                        right_trigger: s.gamepad.right_trigger,
                        thumb_lx: s.gamepad.thumb_lx,
                        thumb_ly: s.gamepad.thumb_ly,
                        thumb_rx: s.gamepad.thumb_rx,
                        thumb_ry: s.gamepad.thumb_ry,
                    },
                }),
                ERROR_DEVICE_NOT_CONNECTED => Err(ApiError::NotConnected),
                other => Err(ApiError::Failed(other)),
            }
        }

        fn guide_supported(&self) -> bool {
            self.get_state_ex.is_some()
        }

        fn identity(&self, slot: u8) -> Option<SlotIdentity> {
            let f = self.get_capabilities_ex?;
            let mut caps = XInputCapabilitiesEx::default();
            // SAFETY: valid, writable XINPUT_CAPABILITIES_EX; first argument 1.
            let r = unsafe { f(1, slot as u32, 0, &mut caps) };
            (r == ERROR_SUCCESS && (caps.vendor_id != 0 || caps.product_id != 0)).then_some(
                SlotIdentity {
                    vendor_id: caps.vendor_id,
                    product_id: caps.product_id,
                    revision: caps.product_version,
                },
            )
        }

        fn battery(&self, slot: u8) -> Option<BatteryInfo> {
            let f = self.get_battery?;
            let mut b = XInputBatteryInformation::default();
            // SAFETY: valid, writable XINPUT_BATTERY_INFORMATION; gamepad type 0.
            if unsafe { f(slot as u32, 0, &mut b) } != ERROR_SUCCESS {
                return None;
            }
            let kind = match b.kind {
                0x00 => BatteryKind::Disconnected,
                0x01 => BatteryKind::Wired,
                0x02 => BatteryKind::Alkaline,
                0x03 => BatteryKind::Nimh,
                _ => BatteryKind::Unknown,
            };
            let level = match b.level {
                0 => BatteryLevel::Empty,
                1 => BatteryLevel::Low,
                2 => BatteryLevel::Medium,
                _ => BatteryLevel::Full,
            };
            Some(BatteryInfo { kind, level })
        }

        /// Not used by a connection (only by the backend's device scan).
        fn usb_devices(&self, _: u16) -> Vec<UsbDevice> {
            Vec::new()
        }
    }

    /// The production `TimerPacer`: a high-resolution waitable timer,
    /// falling back to a normal one, then to `sleep`.
    pub struct TestTimerPacer {
        timer: HANDLE,
    }

    // SAFETY: owned handle, used by one thread at a time.
    unsafe impl Send for TestTimerPacer {}

    impl TestTimerPacer {
        pub fn new() -> Self {
            // SAFETY: unnamed timer, no attributes; null on failure.
            let mut timer = unsafe {
                CreateWaitableTimerExW(
                    null(),
                    null(),
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS,
                )
            };
            if timer.is_null() {
                // SAFETY: as above, without the high-resolution flag.
                timer = unsafe { CreateWaitableTimerExW(null(), null(), 0, TIMER_ALL_ACCESS) };
            }
            Self { timer }
        }
    }

    impl Drop for TestTimerPacer {
        fn drop(&mut self) {
            if !self.timer.is_null() {
                // SAFETY: the handle this value owns.
                unsafe { CloseHandle(self.timer) };
            }
        }
    }

    fn filetime(f: FILETIME) -> Duration {
        let ticks = ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
        Duration::from_nanos(ticks.saturating_mul(100))
    }

    impl Pacer for TestTimerPacer {
        fn now(&self) -> Instant {
            Instant::now()
        }

        fn wait(&mut self, d: Duration) {
            if !self.timer.is_null() {
                let due = -((d.as_nanos() / 100).max(1) as i64);
                // SAFETY: valid timer handle; no completion routine.
                if unsafe { SetWaitableTimer(self.timer, &due, 0, None, null(), 0) } != 0 {
                    let cap = (d.as_millis() as u32).saturating_add(50);
                    // SAFETY: valid handle.
                    if unsafe { WaitForSingleObject(self.timer, cap) } != WAIT_FAILED {
                        return;
                    }
                }
            }
            std::thread::sleep(d);
        }

        fn thread_cpu(&self) -> Option<Duration> {
            // SAFETY: zeroed POD out-params; this thread's pseudo-handle.
            let (mut c, mut e, mut k, mut u): (FILETIME, FILETIME, FILETIME, FILETIME) =
                unsafe { (zeroed(), zeroed(), zeroed(), zeroed()) };
            // SAFETY: valid pseudo-handle and out-pointers.
            let ok = unsafe { GetThreadTimes(GetCurrentThread(), &mut c, &mut e, &mut k, &mut u) };
            (ok != 0).then(|| filetime(k) + filetime(u))
        }
    }
}

use win::{TestTimerPacer, TestXInput};

// ---------------------------------------------------------------------------

type Pad<'a> = Xbox360Wired<&'a Client>;

fn plug(client: &Client, id: TargetId) -> Pad<'_> {
    let mut pad = Xbox360Wired::new(client, id);
    pad.plugin()
        .expect("ViGEmBus refused the virtual controller");
    pad.wait_ready()
        .expect("virtual controller never became ready");
    pad
}

fn connected(api: &TestXInput) -> Vec<u8> {
    (0..4u8).filter(|s| api.state(*s).is_ok()).collect()
}

/// The XInput slot that appeared since `before`.
fn new_slot(api: &TestXInput, before: &[u8], what: &str) -> u8 {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(s) = connected(api).into_iter().find(|s| !before.contains(s)) {
            return s;
        }
        assert!(Instant::now() < deadline, "{what} never appeared in XInput");
        std::thread::sleep(Duration::from_millis(10));
    }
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

/// The 64-state check on the pad under test, through raw XInput (the reader
/// is idle meanwhile).
fn check(pad: &mut Pad<'_>, api: &TestXInput, slot: u8, label: &str) -> delivery::Tally {
    let t = delivery::run(&mut |g| pad.update(g).is_ok(), &mut || {
        api.state(slot).ok().map(|s| xgamepad(s.pad))
    });
    t.report(label);
    t
}

#[derive(Debug, Default)]
struct ModeRun {
    mode: &'static str,
    updates: u64,
    update_errors: u64,
    reports: u64,
    changes: u64,
    read_error: Option<String>,
    stats: Option<stats::PollDiagnostics>,
}

/// The stand-in's polling workload in `mode`, unchanged.
fn workload(
    pad: &mut Pad<'_>,
    conn: &mut XInputConnection,
    mode: PollingMode,
    slot: u8,
) -> ModeRun {
    set_polling_mode(mode);
    let mut r = ModeRun {
        mode: mode.as_str(),
        ..Default::default()
    };
    let mut buf = [0u8; 64];
    let mut last: Option<Gamepad> = None;
    let start = Instant::now();
    let mut i: i16 = 0;
    while start.elapsed() < MODE_RUN {
        i = i.wrapping_add(97);
        r.updates += 1;
        if pad
            .update(&xgamepad(Gamepad {
                thumb_lx: i,
                ..Default::default()
            }))
            .is_err()
        {
            r.update_errors += 1;
        }
        match conn.read_report(&mut buf, Duration::from_millis(1)) {
            Ok(n) if n == REPORT_LEN => {
                r.reports += 1;
                let pad_now = decode(&buf[..n]).expect("NEXUS's own report").sample.pad;
                if last != Some(pad_now) {
                    r.changes += 1;
                }
                last = Some(pad_now);
            }
            Ok(_) => {}
            Err(e) => {
                r.read_error = Some(e.to_string());
                break;
            }
        }
    }
    r.stats = stats::diagnostics(slot);
    r
}

fn run_identity(name: &str, target: TargetId) {
    let tag = format!("{:04X}:{:04X}", target.vendor, target.product);
    let client = Client::connect().expect("ViGEmBus is not installed");
    let api = Arc::new(TestXInput::load());
    assert!(api.check().is_ok(), "XInput is not usable");
    set_polling_mode(PollingMode::Automatic);

    // An idle standard pad first, as in the stand-in test.
    let before = connected(&api);
    let mut companion = plug(&client, TargetId::XBOX360_WIRED);
    let companion_slot = new_slot(&api, &before, "the idle standard pad");
    let before = connected(&api);
    let mut pad = plug(&client, target);
    let slot = new_slot(&api, &before, "the pad under test");
    let identity = {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(id) = api.identity(slot) {
                break id;
            }
            assert!(
                Instant::now() < deadline,
                "XInput never reported slot {slot}'s identity"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let reported = format!("{:04X}:{:04X}", identity.vendor_id, identity.product_id);
    println!(
        "COMPARE {name}: pad under test {tag} in XInput slot {slot} (XInput reports {reported}); idle standard pad in slot {companion_slot}"
    );

    let mut checks: Vec<(String, delivery::Tally)> = vec![];
    let mut runs: Vec<ModeRun> = vec![];
    let label = format!("{tag}/plugged");
    checks.push((label.clone(), check(&mut pad, &api, slot, &label)));

    let mut conn = XInputConnection::new(
        api.clone(),
        slot,
        identity,
        Box::new(TestTimerPacer::new()),
        VirtualSlots::new(),
    );
    for mode in PollingMode::ALL {
        let r = workload(&mut pad, &mut conn, mode, slot);
        let s = r.stats.as_ref();
        println!(
            "MODE {tag} {:<16} updates {:>6} (rejected {})  reports {:>6}  changes seen {:>6}  polls/s {:>7.0}  interval p50 {:>5.0} µs p99 {:>5.0} µs  changes/s {:>6.0}  cpu {:?}%  read error {:?}",
            r.mode, r.updates, r.update_errors, r.reports, r.changes,
            s.map_or(0.0, |d| d.polls_per_second),
            s.map_or(0.0, |d| d.poll_interval.p50_us),
            s.map_or(0.0, |d| d.poll_interval.p99_us),
            s.map_or(0.0, |d| d.changes_per_second),
            s.and_then(|d| d.thread_cpu_percent),
            r.read_error,
        );
        delivery::append_log(&[
            "mode",
            &tag,
            r.mode,
            &r.updates.to_string(),
            &r.reports.to_string(),
            &r.changes.to_string(),
            &format!("{:.0}", s.map_or(0.0, |d| d.polls_per_second)),
            &format!("{:.0}", s.map_or(0.0, |d| d.changes_per_second)),
            &s.and_then(|d| d.thread_cpu_percent)
                .map_or("-".to_owned(), |c| format!("{c:.1}")),
        ]);
        runs.push(r);
        let label = format!("{tag}/after-{}", mode.as_str());
        checks.push((label.clone(), check(&mut pad, &api, slot, &label)));
    }
    set_polling_mode(PollingMode::Automatic);
    drop(conn);

    // Clean up before asserting anything.
    let _ = pad.update(&XGamepad::default());
    let unplugged = pad.unplug().is_ok() & companion.unplug().is_ok();
    drop(pad);
    drop(companion);
    let gone_by = Instant::now() + Duration::from_secs(5);
    let removed = loop {
        let now = connected(&api);
        if !now.contains(&slot) && !now.contains(&companion_slot) {
            break true;
        }
        if Instant::now() >= gone_by {
            break false;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    println!("COMPARE {name}: unplugged {unplugged}, gone from XInput {removed}");

    // Summary, then every failure at once.
    println!("COMPARE {name}: check                         first  re-sent  never  re-sends  p50 us  max us  class");
    for (label, t) in &checks {
        println!(
            "COMPARE {name}: {label:<30} {:>5}  {:>7}  {:>5}  {:>8}  {:>6}  {:>6}  {}",
            t.first_send,
            t.after_resend,
            t.missed,
            t.resends,
            t.p50_us().map_or("-".into(), |v| v.to_string()),
            t.max_us().map_or("-".into(), |v| v.to_string()),
            t.class(),
        );
    }
    let mut failures = vec![];
    if reported != tag {
        failures.push(format!("XInput reported {reported} for the {tag} pad"));
    }
    for (label, t) in &checks {
        if t.missed > 0 {
            failures.push(format!(
                "{label}: {} of {} states never arrived ({})",
                t.missed,
                delivery::STATES,
                t.class()
            ));
        }
    }
    for r in &runs {
        if r.changes == 0 {
            failures.push(format!(
                "{}: the reader saw no input changes while {} updates were sent",
                r.mode, r.updates
            ));
        }
        if r.update_errors > 0 {
            failures.push(format!(
                "{}: ViGEmBus rejected {} updates",
                r.mode, r.update_errors
            ));
        }
        if let Some(e) = &r.read_error {
            failures.push(format!("{}: the reader stopped: {e}", r.mode));
        }
        match &r.stats {
            Some(d) => {
                if d.polls_per_second <= 100.0 {
                    failures.push(format!(
                        "{}: polling far too slow ({:.0}/s)",
                        r.mode, d.polls_per_second
                    ));
                }
                if d.call_errors != 0 {
                    failures.push(format!("{}: {} XInput call errors", r.mode, d.call_errors));
                }
            }
            None => failures.push(format!("{}: no polling statistics published", r.mode)),
        }
    }
    if !removed {
        failures.push("the virtual pads were not removed from XInput".into());
    }
    assert!(
        failures.is_empty(),
        "COMPARE {name} ({tag}):\n  {}",
        failures.join("\n  ")
    );
}

#[test]
#[ignore = "needs Windows with ViGEmBus"]
fn identity_gamesir() {
    run_identity(
        "identity_gamesir",
        TargetId {
            vendor: VENDOR_ID_GAMESIR,
            product: 0x1022,
        },
    );
}

#[test]
#[ignore = "needs Windows with ViGEmBus"]
fn identity_xbox360() {
    run_identity("identity_xbox360", TargetId::XBOX360_WIRED);
}
