# Phase 5: Windows integration, hardware validation and reliability (2026-11-28)

Baseline: `feature/core-expansion` at `bcd1645` plus the uncommitted Phase 3 and Phase 4 work ([`phase-3-engineering.md`](phase-3-engineering.md), [`phase-4-engineering.md`](phase-4-engineering.md)): 566 Rust tests and 229 frontend unit tests passing.

**Where this phase ran:** a Linux development container. No Windows PC was reachable from it and no controller was attached. Nothing below is a Windows run or a hardware test unless it says so, and nothing is. What *was* new this phase is a Windows **cross-build**: every crate and test executable was compiled and linked for Windows with MinGW-w64, so the Windows-only code now type-checks and links against the real Windows API, not only for the MSVC lint target used before. That proves the code builds. It does not prove how it behaves.

The checklist for the owner, with each row classified AUTOMATED / WINDOWS / HARDWARE / BLOCKED, is [`tests/hardware-verification.md`](../tests/hardware-verification.md#phase-5-classified-checklist-windows-integration-and-hardware-validation).

## 1. What could and could not be run here

| Check | Result | Class |
|---|---|---|
| `cargo test --workspace` (Linux) | 569 passed, 0 failed, 2 ignored (Windows-only) | AUTOMATED |
| `cargo clippy --workspace --all-targets -D warnings` (Linux) | Clean | AUTOMATED |
| `cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu` | Compiles; 5 dead-code warnings in `startup.rs`, debug only (the start-up repair runs only in release builds on Windows, on purpose); `--release` clean | AUTOMATED (cross-build) |
| Link every test executable for Windows, including `ds4_hid_loopback` and the `short_read_wait_precision` probe | Links | AUTOMATED (cross-build) |
| Link the desktop app for Windows with MinGW | `export ordinal too large`: the Tauri library exports more than 65,535 symbols, a limit of the GNU toolchain's DLL format. Not a code fault; the MSVC linker used by CI and releases has no such limit | BLOCKED |
| Build with the MSVC toolchain in the container | Needs Microsoft's CRT/SDK, whose licence must be accepted. Not accepted on the owner's behalf | BLOCKED |
| Run the Windows test executables under Wine 9.0 | Wine aborts at start-up (`free(): invalid pointer`), even for `wine cmd /c echo`. It would have had no ViGEmBus or USB access anyway | BLOCKED |
| Frontend: typecheck, 230 unit tests, production build | Pass | AUTOMATED |
| Browser suites (headless Chromium, mocked engine) | All pass (§6) | AUTOMATED |
| Anything with ViGEmBus, HidHide, a DualSense or a DualShock 4 | Not possible here | WINDOWS / HARDWARE |

No driver was installed, removed or changed. No timer resolution, thread priority or polling rate was changed.

## 2. Windows-specific code review

Read again with the Windows build in hand:

- **Read wait (`device-manager/src/windows.rs`).** Waits under 20 ms (`PRECISE_BELOW`, a macro step is due) use a per-connection high-resolution waitable timer waited on together with the overlapped HID read; the timer handle is created once per connection, not per read, and is closed with it. Timeouts round **up** to whole milliseconds. If the timer can't be created (older Windows), the plain wait is used. Pending reads are cancelled and drained before the buffer is reused. No change needed.
- **Known, accepted:** waits of 20 ms or more use the plain wait and can end up to one system tick (about 15.6 ms) late. That only matters when no report arrives for that long; a USB DualSense sends one every 4 ms, so a report always ends the wait first. Documented; not changed.
- **Driver probes (`drivers.rs`):** read-only (service and file queries); nothing installs, starts or stops a driver.
- **Event subscriptions:** only the UI bridge subscribes to engine events; no listener is registered twice when pages change.

## 3. Bugs found and fixed

### 3.1 Raw Rust errors reached the user

Several messages showed Rust error names or `Debug` output:

| Where | Before | After |
|---|---|---|
| Device events (Dashboard, Live Viewer) | `Controller lost: device disconnected: …`, `Could not open the controller: access denied (os error 5)` | *Controller lost: it was unplugged or lost power*; *Could not open the controller: another program is using it exclusively (for example DS4Windows or Steam's controller support). Close it, then unplug and re-plug the controller*; anything else: *a USB connection problem…; details are in Settings › Diagnostics*. The engine's original text is kept as the entry's tooltip for support |
| Virtual output errors | `Unavailable(…)`, `UnsupportedMode(DualShock4)` style text | Plain sentences: *DualShock 4 output isn't available with this virtual controller driver.*; *The virtual controller stopped working: … NEXUS will try again.* |
| Unexpected ViGEmBus error | The bare variant name | *ViGEmBus reported an unexpected problem (name). If it keeps happening, restart Windows or reinstall ViGEmBus 1.22.* |
| Profile store | `database error: …`, `profile not found` | *Your profiles and macros couldn't be read or saved. Restart NEXUS; if it keeps happening, use Profiles › Restore points. (detail)*; *That profile no longer exists. Reopen Profiles and try again.*; same for macros; a newer data version says which versions and what to do |

Tests: `errors_shown_to_users_are_plain_sentences` (virtual-controller), `store_errors_shown_to_users_are_sentences` (profile-manager), device-event wording in `controllerModel.test.ts`.

### 3.2 Turning automatic switching off and on didn't re-check the controllers

The per-type profile switch (Phase 4) remembered which controllers were connected so that it acts only when they change. The memory survived turning automatic switching off: turn it off, then on again with the same DualShock 4 still plugged in, and its profile never applied. The logic also lived inline in the Tauri watcher, where it had no test.

Fix: `ControllerSwitch` (profile-manager) holds that memory, acts only when the set of connected controllers changes, and is reset when automatic switching is off. Test `switching_happens_once_per_change_in_the_connected_controllers` covers plug-in, no repeat while unchanged, unplug (profile kept), swapping type, mixed types, 20 quick unplug/re-plug cycles, a game's profile in effect, and the reset. Hardware rows X13 and X14.

## 4. Macro timing (simulation, re-run)

`crates/engine/tests/macro_timing.rs` (simulated HID device at 250 Hz, real engine, recording virtual controller), release build, three runs:

| Measure | Phase 5 |
|---|---|
| Median lateness of presses/releases | 0.03–0.10 ms (same as Phase 4) |
| Stop All | ≤ 3.9 ms (up to one report interval, by design) |
| Release on unplug | 0.05 ms |
| CPU / memory while macros play | 2.2 % of one core, 3.6 MB resident |
| Largest single lateness per run | 9.0 ms, 1.6 ms, 0.7 ms |

The rare maxima appeared in a different scenario on each run, on an idle 4-core container (load average under 0.6), and no Phase 5 change touches the timing path. They are attributed to the container's scheduling, not to NEXUS, and are recorded rather than discarded. Whether Windows shows a similar tail is exactly what rows M1–M2 measure.

## 5. Areas reviewed with no change needed

- **DualSense input, Xbox 360 and DS4 output, HidHide:** no new findings without hardware. Existing automated coverage (report vectors, origin classification, lifecycle) passes; the hardware rows are W1–W10, V-rows and D1–D10.
- **Macro cancellation and release:** neutral frame before every device removal; Stop All, unplug, output switch, profile switch and shutdown release held buttons (engine tests, all passing).
- **Lifecycle:** sleep/resume and a driver restart are not simulated anywhere; added as hardware rows X15–X16.
- **Performance:** hot path still makes zero allocations per report (tests pass); no change to it this phase.

## 6. Browser suites

Headless Chromium against `vite preview` with a mocked engine: Macro Studio (save, pages, editor, picker, keyboard, delete, remediation, L5), Profiles, functional QA, Virtual Controller (87 checks), Performance (50), Live Viewer (50), page search, overflow at 1440/1100/900, and the Phase 4 profile and appearance suites: all pass. This is not the WebView2 window (row A1).

## 7. Still unverified

Phase 6 update: row M2 as first written would not have measured NEXUS's Windows reader; it now runs through Windows' HID stack ([`phase-6-engineering.md`](phase-6-engineering.md#3-macro-timing)). The Windows procedure is [`tests/windows-validation.md`](../tests/windows-validation.md).

1. A Windows build of this tree with MSVC (X6): the last one is `bcd1645`, before Phases 3–5.
2. Everything in WD1–WD2, W1–W10, M1–M4, P1–P3, A1 and X10–X16.
3. Whether the new error wording matches what Windows actually reports (X10–X11): the mapping is by the engine's error text, checked in tests, but the real Windows error for an exclusively-held controller has not been seen.
