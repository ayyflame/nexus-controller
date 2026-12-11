# Phase 6: Windows deployment readiness (2026-11-28)

Baseline: `feature/core-expansion` at `bcd1645` plus the uncommitted Phase 3–5 work ([`phase-5-engineering.md`](phase-5-engineering.md)), identical to the Phase 5 final inventory.

## 1. Where this phase could run

| Question | Answer |
|---|---|
| Operating system of this session | Linux (cloud container) |
| A Windows 11 PC reachable from it | **No.** No computer of the owner's is connected (Remote Control lists no folders) |
| USB / HID devices, controllers | None |
| MSVC, Windows SDK | Not installed: Microsoft's licence would have to be accepted on the owner's behalf |
| GitHub's Windows runners | They exist (`windows-release.yml`, `xinput-loopback.yml`), but would need the uncommitted work pushed, which this phase forbids; they have no USB controller either |

So **nothing in Phase 6 ran on Windows or with a controller.** This phase did what can be done without them, and prepared the Windows run: [`tests/windows-validation.md`](../tests/windows-validation.md), plus a patch that puts the uncommitted work on the PC (§5).

## 2. Native MSVC target (without the SDK)

`cargo clippy -p <crate> --all-targets --target x86_64-pc-windows-msvc -- -D warnings`, crate by crate:

| Result | Crates |
|---|---|
| Clean | app-detect, button-mapping, controller-core, device-manager, dualsense, dualshock4, engine (including the new Windows benchmark), input-processing, macro-engine, telemetry, virtual-controller, test-alloc-counter, updates (13 of 15) |
| Blocked | profile-manager (bundled SQLite's C build needs `cl.exe`), desktop (`ring`, through the updater's HTTPS client, needs `cl.exe`) |

Together with Phase 5's MinGW link of every test executable, the Rust code is as checked for Windows as it can be without Microsoft's toolchain. The app itself has not been linked with MSVC since `bcd1645` (row X6). `Cargo.lock` matches (`cargo check --locked`).

## 3. Macro timing

### The Phase 5 Windows benchmark would not have measured NEXUS

Row M2 ran `macro_timing` on Windows. Its stand-in controller waits with a condition variable, and on Windows that follows the default 15.6 ms timer, not NEXUS's Windows reader. M2 would have measured the stand-in, not the high-resolution wait that Phase 4 added to `windows.rs`.

**Fix:** `macro_timing_windows_hid` (Windows only, `#[ignore]`) runs the same scenarios through Windows itself:
- A ViGEmBus **virtual DualShock 4** is fed a report every 4 ms (`std::thread::sleep` uses a high-resolution timer on current Windows).
- Windows' HID stack delivers it, and NEXUS's real Windows backend reads it: overlapped reads and the high-resolution wait.
- The output is timestamped where NEXUS submits it.
- A test-only wrapper limits the backend to the device the benchmark created, so a physical controller is never opened. It gives that device a USB ancestry, because NEXUS otherwise rightly refuses to read virtual devices.
- No production code changed. It needs ViGEmBus but no controller, so M2 is now a real **WINDOWS** measurement. It compiles, lints (`-D warnings`) and links for Windows; it has **not run**.

### Scenarios added (both benchmarks)

- **Presses:** 30 ms added, giving 20, 30, 50, 100, 250, 500 and 1000 ms.
- **Waits:** 0, 10, 100 and 250 ms added, giving 0, 10, 20, 50, 100, 250 and 500 ms. "0 ms" is two steps back to back; it measures the gap between A's release and B's press.
- **Modes:** Play Once (×10 per press) added; Toggle and two overlapping macros were already there.
- **Mid-press release:** profile switch, output switched off and NEXUS closed, as well as the existing Stop All and unplug.
- **Statistics:** every line prints median, p95, p99, max, min, the number over 1 ms, and *missed(>4ms)*: later than one controller report, which is the most a step could be late before Phase 4.

### Simulation results (Linux, release build, 2026-11-28)

These are **not** Windows numbers; they are the reference for M2.

| Scenario | Median | p99 | Max | Missed (>4 ms) |
|---|---|---|---|---|
| Presses 20–1000 ms (press / release edges) | 0.04–0.14 ms | ≤ 0.66 ms | 0.66 ms | 0 |
| Waits 10–500 ms | 0.07–0.13 ms | ≤ 0.58 ms | 0.58 ms | 0 |
| Wait 0: A release → B press | 0 (same frame) | 0 | 0 | 0 |
| Play Once ×10 (30/30) | 0.08 ms | 0.20 ms | 0.20 ms | 0 |
| Toggle (50/50) | 0.10 ms | 0.30 ms | 0.30 ms | 0 |
| Two macros at once | 0.08–0.16 ms | 0.89 ms | 1.05 ms | 0 |
| Stop All mid-press → release | 1.76 ms | 3.97 ms | 3.97 ms | 0 |
| Profile switch mid-press → release | 2.05 ms | 3.56 ms | 3.56 ms | 0 |
| Output off mid-press → release | 1.42 ms | 3.22 ms | 3.22 ms | 0 |
| Unplug mid-press → release | 0.08 ms | 0.10 ms | 0.10 ms | 0 |
| Shutdown mid-press → release (one sample) | 1.42 ms | | | 0 |
| CPU (process, including the report feeder) | idle 2.4 %, macro playing 1.8 % of one core; RSS 3.6 MB | | | |

Stop All, profile switch and output off take effect on the next controller report (up to 4 ms), by design. Nothing was left held in any scenario (the benchmark fails if a release is missing). This matches Phase 4 (median ≈ 0.1 ms).

## 4. Lifecycle review

- **Startup and single instance:** `tauri-plugin-single-instance` is in place. Startup repair is a release-only Windows path (Phase 5).
- **Hot-plug:** `CM_Register_Notification`, with a 5 s periodic rescan as fallback.
- **Sleep and resume:** NEXUS has **no power-event handling**. It relies on Windows removing and re-adding the USB device, or on reports resuming. While no reports arrive, NEXUS deliberately keeps the last frame and keeps macro timing running (`the_last_frame_is_kept_alive_while_no_reports_arrive` and the stall tests). During sleep nothing runs. After resume, the first report (trigger up), or a re-enumeration (neutral frame), releases everything.
- **Remaining risk:** a controller that stays connected but sends nothing would keep a held Repeat While Held macro going until Stop All. Changing that would change a tested design rather than fix a reproduced bug, so it was not changed. Row X18 tests it on hardware, and the fix if it fails is a silence timeout for USB controllers.
- **Orphaned virtual controllers:** ViGEmBus removes a target when the client handle closes, which includes process exit. On a clean quit, NEXUS sends a neutral frame and removes it first (engine tests).

## 5. Getting the work onto Windows without committing

`nexus-phase3-6.patch` is a `git diff` of the tracked changes, plus every new file except the two review files. Applied to a fresh clone at `bcd1645` it reproduced all changed and new files **byte for byte** (checked on Linux). Instructions: [`tests/windows-validation.md`](../tests/windows-validation.md) §1. Cloning with LF line endings avoids any line-ending mismatch under the repository's `text=auto` rule.

## 6. Not verified (everything that matters for release)

1. MSVC build of the app and installers (X6).
2. App startup in WebView2, the 3D view in WebView2 (A1).
3. ViGEmBus and HidHide on a real PC (WD1–WD2, D1–D10, W8).
4. DualSense input, Xbox 360 and DS4 output with real controllers (rows 1–21, V-rows, W1–W10).
5. Macro timing through Windows (M1, M2), with hardware (M3, M4).
6. Profiles with real controllers (P1–P3, X13, X14). Lifecycle (X15, X16, X18).
7. Installer install, upgrade and uninstall on a real PC (WI10, WI11, RP4).
