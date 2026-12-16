# Hardware Verification Checklist

NEXUS supports the DualSense over **USB only**. Rows marked *Out of scope* concern Bluetooth and are no longer tested.

NEXUS is developed in a Linux container without access to Windows or a controller. Only the owner can fill in these results. Known so far (owner reports): USB input works, with 73,835 reports, 0 parse errors and about 250 Hz. Rows marked **Pass (owner, date)** were reported by the owner. Every other row is unverified until recorded here. Simulation, cross-build and CI-machine results are never entered as Windows or hardware results: they appear only in **AUTOMATED** or **BLOCKED** rows, marked "(Linux)" or "(cross-build)". Background for DS4 output: [`docs/virtual-output.md`](../docs/virtual-output.md#dualshock-4-output); Phase 5 details: [`docs/phase-5-engineering.md`](../docs/phase-5-engineering.md).

**Current pass:** follow [`m4.5-test-plan.md`](m4.5-test-plan.md) for the testing order, exact steps and PASS/FAIL criteria. Record results in the *Result* column below (Pass or Fail, date, build).

### Status summary

| Status | Rows |
|---|---|
| Physically verified (owner) | V3, V4, V6, V7, V14 (build `711f0d4`; V14 game title pending); USB input in general |
| Re-check on build B `9d00fa2` | V6, V7 |
| Outstanding (M4.5 pass, build B) | 22, 24–27, 35, 36, 53–62, V1–V2 (optional), V5, V8–V13, V15–V21, D1–D10, T1–T10 |
| Outstanding (latency A/B) | L1–L6, on build A `b862b6a` and build B `9d00fa2` |
| Outstanding (DualShock 4 output) | WD1–WD2, W1–W10 |
| Outstanding (Phase 4) | M1–M4, P1–P3, A1 |
| Outstanding (Phase 5–6) | WINDOWS: X6, X12, X17; HARDWARE: X10, X11, X13–X16, X18; blocked in the container: X5, X7 — see [Phase 5: classified checklist](#phase-5-classified-checklist-windows-integration-and-hardware-validation) |
| Outstanding (later) | 1–5, 10–21 (1–5 and 21 are covered by 53–55, 58 and 61 when those are run), 28–34, 38–52 |
| Out of scope (Bluetooth) | 6–9, 23, 37 |

Setup steps: `docs/windows-setup.md`. Useful tools: **Settings → HID Devices (Sony)** (what Windows reports and how NEXUS classified it; **Copy diagnostics report**), **Raw HID Reports** (enable auto-refresh) and **Engine Log**.

## Discovery and connection

| # | Step | Expected | Result |
|---|---|---|---|
| 1 | Start NEXUS with no controller | "No controller"; no device in the event list | |
| 2 | Plug in by USB | Within ~1 s: *DualSense connected (USB)*; dashboard shows **Connected** | |
| 3 | Quit NEXUS, keep USB plugged, start NEXUS | Detected at launch | |
| 4 | Unplug USB | *Controller disconnected*; dashboard returns to "No controller" | |
| 5 | Re-plug USB 10× quickly | Each time exactly one connect; never two devices listed | |
| 6 | Pair via Bluetooth, connect | *connected (Bluetooth)*; report format shows **Bluetooth report 0x31** (not "basic") within a second | *Out of scope (Bluetooth)* |
| 7 | Turn the controller off (hold PS 10 s) while on Bluetooth | Disconnect detected (record how long it takes) | *Out of scope (Bluetooth)* |
| 8 | Turn back on | Automatic reconnect | *Out of scope (Bluetooth)* |
| 9 | Plug USB while connected over Bluetooth | Record behaviour: one controller listed, which transport? | *Out of scope (Bluetooth)* |
| 10 | With DS4Windows / Steam running | Note whether NEXUS can still open the device (exclusive access) | |
| 11 | With ViGEmBus + DS4Windows emulating a DS4 | Virtual DS4 is not listed; if a virtual DualSense exists, the log says "Ignored virtual" | |

## Input parsing (USB)

| # | Step | Expected | Result |
|---|---|---|---|
| 12 | Sticks at rest | LX/LY/RX/RY ≈ 0 (record actual resting values) | |
| 13 | Each stick to all 4 extremes | ±1.0, with **up = positive Y** | |
| 14 | L2/R2 full travel | 0 → 255; trigger glows when the digital bit sets | |
| 15 | Each face button, L1, R1, L3, R3, Create, Options, PS, mute, touchpad click | Only the matching element lights | |
| 16 | D-pad, all 8 directions | Correct direction, including diagonals | |
| 17 | One and two fingers on the touchpad | Points track the finger positions | |
| 18 | Battery while charging and unplugged | Plausible percentage and status | |
| 19 | Performance page | Record the report rate and the parse-error count (should stay 0) | |
| 20 | Save 5 raw USB reports (Settings › Raw HID Reports) | Attach to the repository as `tests/fixtures/` for regression tests | |

## Shutdown

| # | Step | Expected | Result |
|---|---|---|---|
| 21 | Close the window while connected | Process exits within 1 s; controller usable by other apps immediately | |

## Macro Studio (with the controller connected)

| # | Step | Expected | Result |
|---|---|---|---|
| 22 | Macro Library → **＋ New macro** → empty sequence → **Create and edit** → Record → press Square, Triangle → **Stop Recording** | Two actions with roughly your timing | |
| 23 | Repeat over Bluetooth | Same result | *Out of scope (Bluetooth)* |
| 24 | Assign R3, Play Once (it saves by itself: wait for ✓ Saved); press R3 | The **Test** panel shows *Running*, action 1 (Square) then action 2 (Triangle) | |
| 25 | Repeat While Held / Toggle | Repeats while held / until pressed again | |
| 26 | Unplug the controller while a Toggle macro plays | Macro stops; nothing stays pressed after reconnect | |
| 27 | Close NEXUS during recording, then reopen | App closes cleanly; saved macros still listed | |

## Controller settings and profiles (Milestone 2)

| # | Step | Expected | Result |
|---|---|---|---|
| 28 | Live Viewer › Live: move each stick and trigger | "Your controller" and "Sent to the game" both move; deadzone circle visible | |
| 29 | Sticks: set deadzone 30%, move the stick slightly | Gold dot stays centred until past the circle | |
| 30 | Sticks: Precise curve, then Custom (drag a point) | Output follows the curve shown | |
| 31 | Triggers: deadzone 20%, Full press at 60% | Output 0 below 20%, 100% from 60% | |
| 32 | Buttons: Cross → Circle, Touchpad → Disabled | Live "Sent to the game" shows Circle; touchpad does nothing | |
| 33 | Profiles: create, rename, duplicate, switch, delete | Settings follow the profile; nothing from the old profile stays active | |
| 34 | Quit and reopen NEXUS | Last-used profile and its settings load | |
| 35 | Plug/unplug USB | Connect/disconnect appears instantly (Settings shows "Instant (Windows device notifications)") | |
| 36 | Macro Studio: start a Toggle macro, press **Stop all macros** | Playing stops immediately; holding the trigger does not restart it | |
| 37 | Repeat 28–32 and 36 over Bluetooth | Same results | *Out of scope (Bluetooth)* |

## Milestone 3 (USB)

| # | Step | Expected | Result |
|---|---|---|---|
| 38 | Sticks › Calibrate (both sticks) | Rest reads 0,0 afterwards; full circle reaches the edge | |
| 39 | Triggers › Calibrate; set Click point 20% | L2 counts as pressed at a light pull (Buttons tab lights) | |
| 40 | Gyro › Live motion: turn, tilt, roll | Correct bars move; record the sign of each | |
| 41 | Gyro on, While holding L2; turn right | Right stick moves right (else note: inverted) | |
| 42 | Gyro › Calibrate on a table | "Calibrated"; resting stick output stays at 0 | |
| 43 | Touchpad › Four zones; click each corner | Assigned button for each zone | |
| 44 | Touchpad swipes in each direction | Assigned button pulses once | |
| 45 | Buttons: layer on L1 (hold) mapping Square → D-pad Up | Holding L1 changes Square; L1 hidden | |
| 46 | Lighting: enable lightbar, change colour | Controller lightbar follows | |
| 47 | Player lights pattern | LEDs match | |
| 48 | Test vibration at 100% and 30% | Vibrates ~0.6 s, then stops; strength differs | |
| 49 | Profiles: add your game's .exe, enable auto-switch, launch the game | Profile switches within ~1 s; returns when you leave | |
| 50 | Export a profile, Import on another PC (or after deleting it) | Same settings restored | |
| 51 | Create backup, change things, Restore backup | Everything restored; safety backup in the data folder | |
| 52 | Two controllers, both by USB | Both listed; selector switches the view | |

## Milestone 4: USB reliability (Performance page and Settings → Copy diagnostics report)

The automated tests for these run against a simulated HID backend. They prove the logic, not the behaviour of Windows or the controller.

| # | Step | Expected | Result |
|---|---|---|---|
| 53 | Start NEXUS with the controller already plugged in | Connected within ~1 s | |
| 54 | Start NEXUS with nothing plugged in, then plug in | "No controller" first, then connected within ~1 s | |
| 55 | Unplug | Disconnected within ~1 s (note the time) | |
| 56 | Re-plug into the **same** port | One controller, input works | |
| 57 | Re-plug into a **different** USB port (Windows assigns a new device path) | One controller, input works, no duplicate in Settings → HID Devices | |
| 58 | Re-plug 20 times quickly (about 1 s apart) | Each time exactly one controller; engine log shows matching connect/disconnect counts; no errors | |
| 59 | 10-minute soak: leave connected, move sticks occasionally; open **Performance** | Rate 245–255 Hz; input errors 0; dropped reports 0; time between reports average ≈ 4.0 ms; late over 50 ms = 0. Record min/avg/max and late counts. | |
| 60 | During the soak, open and close other apps (browser, a game launcher) | Late-report counters stay low; record values | |
| 61 | Close NEXUS while connected, reopen | Exits within 1 s; reconnects on start; no "access denied" | |
| 62 | Copy diagnostics report after 59 | Attach it (includes report intervals and connection stats) | |

## Milestone 4: ModdedZone MZ Titan back paddles (Settings → Report Inspector)

Do every capture with the controller lying still, pressing only what the step says. Export after each configuration (**Export captures** saves to `Documents\NEXUS\Captures`) and send the files.

| # | MZ Titan configuration | Steps in NEXUS | Record |
|---|---|---|---|
| T1 | Any | **List interfaces** | Number of interfaces, their type (Gamepad / Vendor-defined / Keyboard…), VID:PID, declared buttons. Screenshot. |
| T2 | Paddles **mapped** to Cross / Circle | Record baseline. Choose *Left paddle* → Record while holding. Then *Right paddle*. Then *Cross (reference)*. | Expected: left paddle shows "Reported as Cross", identical to the Cross capture. Export. |
| T3 | Paddles set to **independent / native** mode (MZ Titan app) | Unplug, re-plug, **List interfaces** again | Did the interfaces, PID or declared buttons change? |
| T4 | Native mode | Record baseline, then *Left paddle* | Verdict and changed bytes, or "No change" |
| T5 | Native mode | *Right paddle* | Same |
| T6 | Native mode | *Both paddles* | Same; are the bits independent (left + right combined)? |
| T7 | Native mode | Repeat T4 twice more | Same byte and bit every time? |
| T8 | Native mode | Custom label "Cross while paddle held": hold left paddle **and** press Cross | Cross still reported normally |
| T9 | Native mode | Windows *Set up USB game controllers* (`joy.cpl`) → Properties; press paddles | Do extra button numbers light up? |
| T10 | — | **Export captures** for T2 and T4–T8 | Send the JSON files |

**Interpretation.** NEXUS will add Paddle Left and Paddle Right as inputs only if T4–T7 show consistent bits that NEXUS does not decode yet, or an extra interface from T1/T3 carries them. "Reported as Cross" means mapped mode, which already works as Cross. "No change" with no extra interface means the paddles are not visible to Windows in that mode. That would be documented, not worked around.

## Macro beta: experimental virtual Xbox 360 controller (USB)

Prerequisites:

- ViGEmBus 1.22 installed by you (`docs/virtual-output.md`);
- DualSense connected by USB;
- Virtual Controller → **Use the experimental virtual controller** on, then **Xbox 360**.

Use Windows tools and offline or single-player games only.

Re-test V6–V12 on each new build that changes macro or output code. M4.5 changed: a held trigger now needs a fresh press after a profile switch; the virtual controller recovers by itself after a driver hiccup; "Check again" re-creates it after installing ViGEmBus.

| # | Step | Expected | Result |
|---|---|---|---|
| V1 | *(Optional: only after reinstalling ViGEmBus)* Virtual Controller page before installing ViGEmBus | "Not installed" with install steps; Xbox 360 cannot be selected while the switch is off | |
| V2 | *(Optional)* Install ViGEmBus, click **Check again** | "Installed and ready" | |
| V3 | Switch on, choose Xbox 360 | "Xbox 360 connected" | **Pass** (owner, 2026-11-16, build 711f0d4, CI run 43817242201) |
| V4 | `joy.cpl` (Win+R) | **Controller (XBOX 360 For Windows)** listed. Properties: buttons, sticks and triggers follow the DualSense (Cross = button 1 / A) | **Pass**: Windows recognises the virtual Xbox 360 controller (owner, 2026-11-16, build 711f0d4, CI run 43817242201) |
| V5 | Browser gamepad tester (e.g. a "gamepad tester" site) | An Xbox 360 controller shows input. Note whether the physical DualSense also appears (duplicate input) | |
| V6 | Macro Studio: Repeat While Held macro (e.g. Cross, hold 50 ms, wait 50 ms) on R3 or a mapped paddle; hold the trigger 5 s in `joy.cpl` Properties | Button 1 blinks repeatedly; the trigger itself never lights | **Pass**: repeats while held (owner, 2026-11-16, build 711f0d4, CI run 43817242201) |
| V7 | Release the trigger | Blinking stops at once; nothing stays lit | **Pass**: release stops the macro (owner, 2026-11-16, build 711f0d4, CI run 43817242201) |
| V8 | Tap the trigger quickly 20 times | No button stays lit afterwards; no extra repeats after release | |
| V9 | Hold the trigger, unplug USB | Virtual controller disappears from `joy.cpl`; on re-plug it returns with nothing pressed | |
| V10 | Hold the trigger, switch output to Disabled, then back to Xbox 360 | Removed, then re-created; nothing pressed | |
| V11 | Hold the trigger, close NEXUS | Virtual controller disappears; nothing stays pressed | |
| V12 | Turn the switch off | Virtual controller removed at once | |
| V13 | Steam running (Big Picture → Controller settings) | Record which controllers Steam lists, and whether input doubles | |
| V14 | One offline or single-player game you choose | Record the title, whether the game uses the Xbox controller, macro behaviour, and any double input | **Pass**: macro output works in an offline/single-player game; title to be recorded (owner, 2026-11-16, build 711f0d4, CI run 43817242201) |
| V15 | Two profiles with the same Repeat While Held macro. Hold the trigger, switch profile (Profiles page or game auto-switch) | Macro stops and does **not** restart while still held; releasing and pressing again starts it | |
| V16 | Two macros on different triggers (e.g. R3 and L3), hold both, then release one | Both repeat; releasing one stops only that one; nothing stays lit | |
| V17 | NEXUS running, output on: Device Manager › System devices › **Nefarius Virtual Gamepad Emulation Bus** › Disable device; watch the Virtual Controller page; then Enable device and click **Check again** | While disabled: virtual controller shown as not connected, with a message (no crash or freeze). After Enable + **Check again**: **Xbox 360 connected** again, without re-plugging or restarting NEXUS | |
| V18 | Record a macro, then edit one action's press time and wait (Exact timing), save; hold its trigger with `joy.cpl` Properties open | Timing visibly follows the edit (e.g. 2× slower is clearly slower); no re-recording needed | |
| V19 | Select all actions, **2× faster**, save, test again; then Ctrl+Z | Faster playback; undo restores the recorded timing | |
| V20 | Record: tap Square, then Triangle quickly (Square released before Triangle) | Two separate actions, not one "Square + Triangle" action | |
| V21 | Build YY (Triangle, Triangle) with wait 0 ms and pause between repeats 0 ms | ⚠ on the wait and two warnings under the timeline. After setting both to 50 ms, warnings disappear and `joy.cpl` shows Y blinking in pairs while held | |
| V22 | New macro from the **Hold L2 while tapping** template (template button Cross), Play Once on L1. Press L1 with `joy.cpl` Properties open | The Z axis (left trigger) moves and stays while Button 1 blinks twice, then Z returns to rest. Test panel: *Running*, action 1–4, then *Waiting* | |
| V23 | Same macro, hold L1 to start it, then unplug the USB cable while L2 is held by the macro | Nothing stays pressed in `joy.cpl` after reconnecting; the macro does not restart until L1 is pressed again | |
| V24 | Same macro: turn it off with the switch while it runs (Repeat While Held, hold L1) | Left trigger released at once | |
| V25 | Record: hold L2, tap Cross twice, release L2 | Review shows *Press & keep held* L2, two Cross presses, *Release* L2; playback matches | |
| V26 | Play Once, **Play 3 times per press**, pause between repeats 100 ms | One press of the trigger plays the sequence three times; Test panel shows *pass 1/2/3 of 3* | |
| V27 | Macro Studio › **Show in Mapping**, then **Edit in Macro Studio**; then in Mapping **Remove from L1** | Mapping opens with L1 selected on its Macro tab; the editor reopens the same macro; after removing, the macro is still in Macro Studio with *No button* | |

## Phase 5: classified checklist (Windows integration and hardware validation)

Every row below has one **classification**:

| Class | Meaning | Who runs it |
|---|---|---|
| **AUTOMATED** | Runs anywhere with `cargo test` / `npm test` or the headless browser suites. No Windows, no controller. | Development container or CI |
| **WINDOWS** | Needs a real Windows 11 PC (and ViGEmBus where stated), but no controller. | Owner, or GitHub's Windows machine for the CI workflows |
| **HARDWARE** | Needs Windows 11, ViGEmBus and a physical controller on USB. | Owner only |
| **BLOCKED** | Tried in the development container and could not be run there; the reason is in *Notes*. The row stays open until it is run where it can be. | — |

Rules for *Actual* and *Status*: a Linux simulation or a cross-compiled build is never written as a Windows or hardware pass. *Status* is one of **Pass**, **Fail**, **Not run**, **Blocked**. Results from the development container carry "(Linux)" or "(cross-build)".

### Phase 5 rows

| ID | Class | Description | Required hardware/software | Procedure | Expected | Actual | Status | Notes |
|---|---|---|---|---|---|---|---|---|
| X1 | AUTOMATED | Rust test suite | Rust toolchain (any OS) | `cargo test --workspace` | All tests pass | 569 passed, 0 failed, 2 ignored (Windows-only); `cargo fmt --check` and clippy `-D warnings` clean (Linux, 2026-11-28) | Pass | Includes the new error-wording and `ControllerSwitch` tests |
| X2 | AUTOMATED | Frontend checks | Node 22.18+ | `npm run typecheck`, `npm test`, `npm run build` in `apps/desktop` | No type errors; all tests pass; build succeeds | Typecheck clean; 230 tests pass; build succeeds (Linux, 2026-11-28) | Pass | |
| X3 | AUTOMATED | Browser suites (mocked engine) | Headless Chromium | Scratch harness against `vite preview` | All checks pass | All 18 suites pass, including Virtual Controller 87 checks, Performance 50, Live Viewer 50, Phase 4 profiles 9 and appearance 9 (Linux, 2026-11-28) | Pass | Headless Chromium on Linux, **not** the WebView2 window (see A1) |
| X4 | AUTOMATED | Windows cross-compile of every crate and test binary | MinGW-w64, Rust target `x86_64-pc-windows-gnu` | `cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu` (debug and `--release`) | Compiles; no warnings except known ones | Compiles and links every crate and test executable (including `ds4_hid_loopback`). Debug: 5 dead-code warnings in `startup.rs` (the reconcile code is used only in release builds on Windows); release: clean (cross-build, 2026-11-28) | Pass | Proves the Windows-only code (`windows.rs` timer wait, `drivers.rs`, `vigem.rs`) type-checks and links against the Windows API; says nothing about how it behaves |
| X5 | BLOCKED | Link the desktop app with MinGW | MinGW-w64 | `cargo build -p nexus-desktop --target x86_64-pc-windows-gnu` | Links | `ld: error: export ordinal too large` (the Tauri library has more than 65,535 exports, a GNU toolchain limit) | Blocked | Not a code fault; the MSVC linker has no such limit. Covered by X6 |
| X6 | WINDOWS | Build the installer from this tree with MSVC | Windows 11 or GitHub's Windows machine, Visual Studio Build Tools, Node 22.18+ | `npm run tauri build` (or the *Windows build* workflow on the pushed branch) | NSIS and MSI installers built; app starts | | Not run | The last MSVC build is `bcd1645` (CI). Phase 3–5 changes are uncommitted, so no CI build includes them. The container could not do it: the MSVC CRT/SDK needs Microsoft's licence accepted, which is the owner's decision |
| X7 | BLOCKED | Run the Windows test executables under Wine | Wine 9.0 (container) | `wine target/x86_64-pc-windows-gnu/debug/deps/<test>.exe` | Tests run | Wine aborts at start-up (`free(): invalid pointer`), even for `wine cmd /c echo` | Blocked | Wine would not have had ViGEmBus or USB access anyway. WD1 and M1 are the real checks |
| X8 | AUTOMATED | Macro timing benchmark (simulated HID at 250 Hz) | Rust, Linux | `cargo test --release -p nexus-engine --test macro_timing -- --ignored --nocapture --test-threads=1` | Median lateness well under 1 ms; Stop All within one report interval; release on unplug immediate | Medians 0.03–0.10 ms; Stop All ≤ 3.9 ms (one report interval); unplug release 0.05 ms; CPU 2.2 %, RSS 3.6 MB. Rare maxima of 1–9 ms appear in a different scenario on each run (three runs: largest 9.0, 1.6, 0.7 ms) (Linux, 2026-11-28) | Pass | The tail is random across runs on an idle 4-core container, so it is attributed to container scheduling, not NEXUS; recorded, not hidden. M2 is the Windows equivalent |
| X9 | AUTOMATED | Messages shown to users are sentences, not Rust error names | Rust, Node | Tests `errors_shown_to_users_are_plain_sentences`, `store_errors_shown_to_users_are_sentences`, `controllerModel.test.ts` (device events) | No `Error`, `Io(`, `Rusqlite`, `{:?}` text in user messages | Pass (Linux, 2026-11-28) | Pass | The original text stays available as a tooltip on Dashboard and Live Viewer event entries |
| X10 | HARDWARE | Unplug wording | DualSense, USB | With NEXUS open, pull the USB cable; look at Dashboard › recent events; hover the entry | Entry reads *Controller lost: it was unplugged or lost power*; the tooltip shows the engine's original text | | Not run | |
| X11 | HARDWARE | Controller held by another program | DualSense, a program that opens it exclusively (e.g. DS4Windows with *Hide DS4 controller*) | Start that program first, then NEXUS | Entry reads *Could not open the controller: another program is using it exclusively…*; after closing the other program and re-plugging, NEXUS connects | | Not run | If Windows reports a different error, record its tooltip text |
| X12 | WINDOWS | ViGEmBus missing | Windows 11 **without** ViGEmBus | Open Virtual Controller | A plain explanation with the install link; no Rust error text; the switch stays off | | Not run | Do not uninstall ViGEmBus only for this row; run it on a PC that never had it, or skip |
| X13 | HARDWARE | Turning automatic switching off and on re-checks the connected controllers | DualShock 4 on USB, a profile chosen for "A DualShock 4" | With the DS4 connected and a different profile active: automatic switching off, wait 2 s, on | Within about a second of turning it on, the DS4's profile applies | | Not run | Phase 5 fix: before it, the remembered controller set survived the off period, so nothing happened |
| X14 | HARDWARE | A hand-picked profile is not overridden while the controllers are unchanged | DualShock 4, automatic switching on | After P1 switched to profile B, pick profile A by hand; wait 10 s | Profile A stays | | Not run | `ControllerSwitch` acts only when the set of connected controllers changes |
| X15 | HARDWARE | Sleep and resume | DualSense, ViGEmBus, output on | Hold nothing; Start › Power › Sleep; wake the PC | One controller and one virtual controller afterwards; nothing pressed; macros still start | | Not run | Not covered by any automated test (Windows power events are not simulated) |
| X17 | WINDOWS | Phase 3–6 work on the Windows PC | Git for Windows, `nexus-phase3-6.patch` | [`tests/windows-validation.md`](windows-validation.md) §1: clone with LF line endings, `git checkout bcd1645`, `git apply --check`, `git apply` | Applies with no errors; `git status` lists the 71 Phase 3–6 files | | Not run | The work is uncommitted and exists only in the development container; the patch was checked to reproduce it byte for byte on a fresh clone at `bcd1645` (Linux, 2026-11-28) |
| X18 | HARDWARE | A controller that goes silent while a macro plays | DualSense, ViGEmBus, Xbox output, a Repeat While Held macro | Hold the macro's trigger, then put the PC to sleep (Start › Power › Sleep) **while still holding it**; wake the PC and let go | After waking: the macro stops as soon as the trigger reads as up, or the controller reconnects; nothing stays pressed in `joy.cpl` | | Not run | By design NEXUS keeps the last frame and keeps macro timing running while no reports arrive (`the_last_frame_is_kept_alive_while_no_reports_arrive`). A controller that stayed connected but silent would keep a held macro going until Stop All. If this row fails, the fix is a silence timeout for USB controllers (they report every 4 ms) |
| X16 | HARDWARE | Virtual controller failure and retry | DualSense, ViGEmBus, output on | Optional, only if comfortable: in an administrator prompt `sc stop ViGEmBus`, wait 5 s, `sc start ViGEmBus` | Page shows *The virtual controller stopped working: … NEXUS will try again.*; output returns after the driver starts; nothing stays pressed | | Not run | NEXUS itself never stops, starts or installs drivers. Skip if the service cannot be stopped while in use |

### Carried forward from Phases 3 and 4

| ID | Class | Description | Required hardware/software | Procedure | Expected | Actual | Status | Notes |
|---|---|---|---|---|---|---|---|---|
| A-1 | AUTOMATED | DS4 report vectors and lifecycle | Rust | `cargo test --workspace` | DS4 report vectors (every button, hat value, raw stick/trigger byte, 10 000 random states), origin regression vectors, engine feedback-loop and lifecycle tests pass | Pass (Linux, 2026-11-28; re-run in Phase 5 as X1) | Pass | |
| WD1 | WINDOWS | DS4 HID loopback | Windows 11, ViGEmBus 1.22 | `cargo test -p nexus-virtual-controller --test ds4_hid_loopback -- --ignored --nocapture --test-threads=1` | Exactly one 054C:05C4 device appears; NEXUS classifies it as virtual from the real PnP tree; every button, D-pad direction, both sticks and both triggers read back; it disappears when removed | | Not run | Cross-compiles for Windows (X4); could not be executed here (X7). Also runs in the manual *XInput loopback check* workflow |
| WD2 | WINDOWS | DS4 visible to Windows | Windows 11, ViGEmBus | Device Manager › Human Interface Devices / `joy.cpl` while WD1 runs (or with output on) | A *Wireless Controller* appears while the virtual DS4 exists and goes when it is removed | | Not run | |
| W1 | HARDWARE | Turn on DS4 output | DualSense or DS4, ViGEmBus | Virtual Controller: switch on, choose **DualShock 4** | Option shows **Active**; *Games see* tile: DualShock 4; Technical details: *Wireless Controller, 054C:05C4*, no XInput slot | | Not run | |
| W2 | HARDWARE | Every control through DS4 output | as W1 | `joy.cpl` › Wireless Controller › Properties: press every button, each D-pad direction **and the four diagonals**, move both sticks to every edge, pull both triggers slowly | Each control lights; Cross = button 2 (DirectInput DS4 order Square 1, Cross 2, Circle 3, Triangle 4); sticks reach the edges and rest centred; triggers move smoothly | | Not run | |
| W3 | HARDWARE | Release to neutral | as W1 | Release everything | Sticks centred, triggers at rest, no button lit | | Not run | |
| W4 | HARDWARE | NEXUS ignores its own output | as W1 | NEXUS's controller list (Dashboard, sidebar) and Settings › HID Devices | Still **one** controller; the 054C:05C4 virtual device is listed as *virtual* | | Not run | |
| W5 | HARDWARE | Switching output type | as W1 | Switch Xbox 360 → DualShock 4 → Xbox 360 → Off while holding a macro trigger | `joy.cpl` shows at most one virtual controller at a time; nothing stays pressed after each switch | | Not run | |
| W6 | HARDWARE | Repeat While Held via DS4 | as W1, a Repeat While Held macro | Hold the trigger; release; tap it 20 times quickly | Repeats while held, stops on release, nothing stays lit | | Not run | |
| W7 | HARDWARE | Unplug and quit with output on | as W1 | Hold a macro trigger, unplug USB; re-plug; then close NEXUS with output on | The Wireless Controller disappears each time; nothing stays pressed; on re-plug one virtual controller returns | | Not run | |
| W8 | HARDWARE | HidHide with DS4 output | as W1, HidHide | Hide the DualSense, leave NEXUS's *Wireless Controller* unticked ([`docs/hidhide-setup.md`](../docs/hidhide-setup.md)) | Games/`joy.cpl` see only NEXUS's Wireless Controller; NEXUS keeps reading the DualSense | | Not run | Optional |
| W9 | HARDWARE | How Steam/games see it | as W1, Steam or a game with PlayStation support | Steam Big Picture › Controller | Record what it shows (PlayStation icons?) and whether input doubles without HidHide | | Not run | Observation, no pass/fail |
| W10 | HARDWARE | Physical DS4 with DS4 output | **Physical DualShock 4**, ViGEmBus | DS4 output on; unplug and re-plug it twice | NEXUS reads the physical one, never its own virtual pad; one virtual controller per connection | | Not run | If the page says it couldn't confirm the controller is physical, record that and the HID Devices classification |
| M1 | WINDOWS | Read-wait precision | Windows 11 | `cargo test -p nexus-device-manager --lib short_read_wait_precision -- --ignored --nocapture` | High-resolution timer well under 1 ms late for a 2 ms wait; the plain wait several ms | | Not run | Cross-compiles (X4). Waits of 20 ms or more deliberately use the plain wait (up to ~15.6 ms late); harmless while the controller sends a report every 4 ms |
| M2 | WINDOWS | Macro timing through Windows' own HID stack | Windows 11, ViGEmBus 1.22 (no controller) | `cargo test --release -p nexus-engine --test macro_timing macro_timing_windows -- --ignored --nocapture --test-threads=1` | Every scenario prints median/p95/p99/max and *missed(>4ms)*. Expected: step presses and releases with *missed(>4ms)* 0 and medians under 1 ms; Stop All, profile switch and output off within one report (≤ 4 ms); nothing left held | | Not run | Phase 6: a ViGEmBus virtual DualShock 4 sends a report every 4 ms and NEXUS's **real** Windows reader (overlapped HID reads, high-resolution wait) reads it; output is timestamped where NEXUS submits it. Without a filter the simulated benchmark runs too; on Windows its stand-in device waits with ordinary timers, so **only the `macro_timing_windows_hid` lines count as Windows results**. Compare with the simulation table in [`docs/phase-6-engineering.md`](../docs/phase-6-engineering.md) |
| M3 | HARDWARE | Macro rhythm at the output | DualSense, ViGEmBus, a gamepad tester that timestamps presses (or Live Viewer › Output Check for Xbox output) | Macro: Repeat While Held, Cross 20 ms / wait 20 ms; hold the trigger | Presses every ≈ 40 ms, no merged presses, nothing left held on release | | Not run | |
| M4 | HARDWARE | CPU while a macro plays | DualSense, Task Manager | Task Manager while a macro plays for a minute | NEXUS's CPU use about the same as without a macro | | Not run | |
| P1 | HARDWARE | Profile per controller type | DualShock 4 on USB, two profiles | Profiles: choose profile B for "A DualShock 4"; automatic switching on; connect only the DS4 | NEXUS switches to B within about a second | | Not run | |
| P2 | HARDWARE | Game profile wins | as P1, a game linked to profile C | With the game focused, connect the DS4 | Profile C stays; B applies only when the controllers change again after the game | | Not run | |
| P3 | HARDWARE | Mixed controllers | DualSense and DualShock 4 | Connect both | No switch (mixed types) | | Not run | |
| A1 | WINDOWS | Appearance in the app window | Windows 11 (WebView2) | Settings › General › Controller appearance: Midnight Black, White, Custom (body and lettering colours); Restore default; restart NEXUS | The 3D DualSense follows each choice on every page at once; the choice survives a restart; the DualShock 4 model keeps its own colours | | Not run | The browser suite checks the same in headless Chromium (X3); WebGL in WebView2 has not been seen. The DS4 part needs a DS4 connected (HARDWARE) |

### Index: classification of the older sections

The rows further down keep their original format. Their classification:

| Section | Rows | Class |
|---|---|---|
| Discovery and connection, Input parsing, Shutdown | 1–21 | HARDWARE (6–9 out of scope: Bluetooth) |
| Macro Studio, Controller settings and profiles, Milestone 3 | 22–52 | HARDWARE (23, 37 out of scope) |
| Milestone 4 USB reliability | 53–62 | HARDWARE |
| MZ Titan back paddles | T1–T10 | HARDWARE (needs the MZ Titan) |
| Virtual Xbox 360 output | V1–V27 | HARDWARE (V3, V4, V6, V7, V14 passed, owner) |
| Duplicate input / HidHide | D1–D10 | HARDWARE |
| Latency before and after | L1–L6 | HARDWARE |
| Core functionality, stick mapping, driver stalls | CF1–CF7, SM1–SM8, DS1 | HARDWARE |
| Windows integration (tray, startup, single copy, uninstall) | WI1–WI11 | WINDOWS for WI4, WI6–WI11; HARDWARE for WI1–WI3 and WI5 (they check the controller or virtual pad) |
| Release preparation | RP1–RP5 | HARDWARE for RP1–RP3; WINDOWS for RP4 (needs the updater switched on) and RP5 |
| Everyday use, Game performance, Input feel | EU1–EU6, WZ1–WZ3, IT1–IT4 | HARDWARE |
| DualShock 4 input | D41–D48 | HARDWARE (physical DS4) |
| Profile Manager | PM1–PM7 | HARDWARE |

## Duplicate input, with and without HidHide (optional)

Virtual output must be on (Xbox 360). Run D1–D3 **before** installing HidHide. Steps are in `docs/hidhide-setup.md`. NEXUS never changes HidHide settings.

| # | Step | Expected | Result |
|---|---|---|---|
| D1 | No HidHide. `joy.cpl` | Record which controllers are listed (expected: DualSense **and** Xbox 360) | |
| D2 | No HidHide. Browser gamepad tester; press Cross once | Record whether both controllers register the press (double input) | |
| D3 | No HidHide. Steam running (Settings › Controller) | Record which controllers Steam lists and whether a press counts twice | |
| D4 | Install HidHide from the official release page; click **Check again** | The Virtual Controller page shows HidHide **Installed**; NEXUS still works | |
| D5 | Configuration Client: add NEXUS (path copied from the Virtual Controller page) to Applications; tick the DualSense in Devices; enable hiding | NEXUS keeps showing the DualSense connected; macros still work | |
| D6 | Repeat D1–D3 | Only the Xbox 360 controller is visible; one press counts once | |
| D7 | Close NEXUS with hiding on; open `joy.cpl` | No controller listed (expected, documented) | |
| D8 | Remove NEXUS from Applications (hiding still on), restart NEXUS | NEXUS shows no controller **and** the hint "HidHide may be hiding it from NEXUS too"; adding NEXUS back restores it | |
| D9 | Plug the DualSense into a different USB port with hiding on | Record whether it stays hidden or needs ticking again | |
| D10 | Untick **Enable device hiding**, then uninstall HidHide | The DualSense is visible to games again; NEXUS keeps working | |

## Latency, before and after (no pass/fail; run each row on build A `b862b6a` and build B; see `docs/latency-audit.md` §6)

**Only real Windows PC + DualSense results go in this table.** The Linux simulation and the Windows CI virtual-machine probe (no USB controller) are reported in `docs/latency-audit.md` §7 and are not hardware results. Write each result as "A: … / B: …".

| # | Step | Record | Result |
|---|---|---|---|
| L1 | Controller connected, output on, no game; after 2 min open **Performance** | Report rate; time between reports min/avg/max; late > 8 ms and > 50 ms; NEXUS processing time p50/p99/max | |
| L2 | Same while holding a Repeat While Held macro for 30 s | Same values | |
| L3 | Open **Performance**, then play a demanding single-player game 5 min using the macro, windowed or borderless so the page stays visible. Read processing time **while still playing** (it covers only the last second). Fullscreen only: Alt+Tab and read within 1 s, and say so | Processing time p50/p99/max during play; then the other values | |
| L4 | Task Manager › Processes › **NEXUS** row (includes its WebView2 processes), controller sending input: (a) window visible on Dashboard, (b) window **minimised** (not just behind another window: P6 pauses the UI only when minimised) | CPU % for (a) and (b) on A and on B | |
| L5 | End of L3, before unplugging | Late > 8 ms and > 50 ms since connect; max time between reports (main evidence under load) | |
| L6 | **Copy diagnostics report** at the end of L3, with the game still running if possible | Send the file (B's file includes processing time; A's does not) | |

## Known limitations (current build)

| Area | Limitation |
|---|---|
| Connection | USB only. Bluetooth is out of scope. |
| Virtual controller | Experimental: ViGEmBus (retired upstream, user-installed, never bundled). Xbox 360 only; DualShock 4 not enabled. |
| Xbox 360 protocol | No touchpad, gyro, mute, adaptive triggers or haptics. Use touchpad zones and gyro-to-stick mappings instead. |
| Duplicate input | Without HidHide, the physical DualSense stays visible to games and Steam, and some may react to both controllers. Optional: HidHide set up by the user (`docs/hidhide-setup.md`), or turn off PlayStation controller support in the game or Steam. Rows D1–D10 not yet run. |
| Multiple controllers | Each physical controller gets its own virtual controller, but all share one profile, settings and macro set (per-controller settings are planned for M5). |
| MZ Titan paddles | Mapped mode works as the mapped button. Independent paddles are **not** supported; no capture evidence exists yet (T1–T10). |
| Driver installed while NEXUS runs | Click **Check again** on the Virtual Controller page. |
| Online games | Not tested and not targeted. Many online games prohibit macros. NEXUS does not try to avoid anti-cheat detection. |
| Installer | Not code-signed (personal use); SmartScreen shows a warning on first install. |

## Core functionality (November 2026): needs a real DualSense on Windows

Simulated and CI tests cover the logic; these confirm it on hardware.

| # | Check | Expected |
|---|---|---|
| CF1 | Virtual output on (Xbox 360), **Live Viewer › Output Check**, press every button, pull both triggers, move both sticks | Every row stays green; "Windows receives exactly what NEXUS sends" |
| CF2 | Same, with a game (e.g. Warzone) running in the background | Still green; no differences that stay while input is held still |
| CF3 | **Performance**, play for 30+ minutes | *Virtual controller driver call* p99 stays well under 1 ms; *Slow driver calls* shows 0 over 50 ms and almost none over 4 ms; report rate ~250 Hz; late reports over 50 ms stay at or near 0. Note any spikes: any call over 50 ms means the latest-frame handoff in `docs/driver-performance.md` should be built |
| CF4 | **Mapping › Button combinations**: L1 + R1 → Triangle, hide on | Holding L1+R1 gives Y in `joy.cpl`/Output Check, not LB/RB; releasing one doesn't flash LB/RB; L1 alone still gives LB |
| CF5 | Macro with **Hold to activate** 300 ms, each mode | A quick tap does nothing; holding fires it; releasing stops Repeat While Held at once |
| CF6 | Profiles › **Make default**, switch to another profile, restart NEXUS | NEXUS starts on the default profile |
| CF7 | Unplug the controller while a macro is running and a button is held | The virtual controller is removed; Output Check / `joy.cpl` show nothing stuck; reconnect resumes |

## Windows integration and stick mapping (November 2026): needs Windows, the DualSense for SM checks

The rules are unit-tested and the installer check runs in CI on a GitHub Windows machine; these confirm behaviour on a real PC.

| # | Check | Expected |
|---|---|---|
| WI1 | Close the window (default settings) while a game uses the controller | NEXUS stays in the tray; the game keeps the controller; clicking the tray icon brings the window back where it was |
| WI2 | Tray right-click › **Quit NEXUS** while holding a button / while a macro plays | NEXUS exits within ~2 s; `joy.cpl` shows the Xbox controller gone, nothing stuck in the game |
| WI3 | *Settings › Windows*: Close button → *Quit NEXUS*, close the window | NEXUS exits and releases the controller (as WI2) |
| WI4 | *Minimise → Hide to the tray*, minimise | No taskbar button; tray click restores it |
| WI5 | **Start with Windows** on, sign out and in | NEXUS starts in the tray (no window), the DualSense and virtual controller work without opening it |
| WI6 | Same with *When started with Windows → Open the window* | The window opens at sign-in |
| WI7 | Task Manager › Startup apps › NEXUS → Disabled, then open *Settings › Windows* | *Start with Windows* shows off with the Task Manager note; turning it on works at the next sign-in |
| WI8 | Start NEXUS from the Start menu while it already runs (hidden or not) | No second copy (Task Manager shows one `nexus-desktop.exe`); the existing window comes to the front |
| WI9 | Resize/move the window, go to Performance, quit and start again | Same size, position and page |
| WI10 | Uninstall from Windows Settings › Apps with Start with Windows on | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` has no `NEXUS` value; `%APPDATA%\com.nexus.controllerengine` is still there |
| WI11 | Update to a newer build with Start with Windows on | Still starts with Windows afterwards; profiles kept |
| SM1 | *Sticks › Stick swap › Swap sticks*, move each stick in `joy.cpl` / Output Check | Left stick moves the right axes and the other way round, with the full range; L3/R3 unchanged |
| SM2 | Left stick deadzone 30 %, right 5 %, swapped | The left stick's drift is still hidden (its deadzone travels with it) |
| SM3 | Gyro on, sticks swapped | Gyro still aims with the game's right stick |
| SM4 | *Stick to buttons* on the left stick, *Use as d-pad*, analog off | Pushing the stick presses the d-pad in the game; the game's left stick stays centred |
| SM5 | Same, threshold 50 %, release margin 10 %: rest the stick near half travel and wobble it | No flicker of the d-pad button (Output Check / `joy.cpl`) |
| SM6 | 4 directions, roll the stick from up to right | Never both buttons at once; up releases before right presses |
| SM7 | *Also move the stick in games* on, Precise curve | The d-pad presses and the stick still moves with the curve applied |
| SM8 | Switch to a profile without stick mapping while a stick-button is held | The button releases at once; nothing stuck |
| DS1 | **Performance** during 30+ minutes of play | *Stale reports skipped after slow calls* stays at 0 (any skips mean NEXUS fell 8 ms or more behind, almost always because of slow driver calls: note when) |

## Release preparation (November 2026): needs Windows, a DualSense for RP1–RP3

| # | Check | Expected |
|---|---|---|
| RP1 | Fresh install, first start, follow the welcome guide and the Dashboard's **Get ready to play** checklist from nothing | Each step turns green in order; every failing step's advice is accurate (no ViGEmBus, output off, controller unplugged, a second Xbox controller holding player 1) |
| RP2 | Start Warzone (or any game) once, then *Profiles* › a profile › **Pick a recently used program** | The game's program is listed; picking it links it; switching happens when the game is in front |
| RP3 | *Profiles* › **Restore points**: restore yesterday's daily backup, then the *Saved before a restore* point | Profiles and macros go back each time; nothing is lost |
| RP4 | Install an update with the updater (once it is switched on), then *Restore points* › *Saved before updating* | The pre-update data restores |
| RP5 | *Settings* › **Copy diagnostics report**, paste into a text editor | No Windows account name, serial number, MAC address or profile/macro names appear |

## Everyday use (November 2026): needs Windows and the DualSense

| # | Check | Expected |
|---|---|---|
| EU1 | Toggle a shift layer on (or toggle gyro on), then change a slider in *Sticks* | The layer (or gyro) stays on |
| EU2 | Hold a toggle-layer button while a game gains focus and switches the profile | The layer doesn't toggle by itself |
| EU3 | Use a combination with *hide*, release one button, change a setting while still holding the other | No stray LB/RB reaches the game |
| EU4 | Sidebar › *Active profile*: switch profiles from any page | Mappings change at once; the sidebar, Dashboard and Profiles agree on the active profile |
| EU5 | Edit a setting, and within half a second alt-tab into a game linked to another profile | The edit is saved to the profile you were editing; the game's profile is unchanged |
| EU6 | Sidebar footer with ViGEmBus off, output off, another Xbox controller as player 1, and everything working | *Xbox output* reads no driver / off / player 2 / on; hovering explains the fix |

## Game performance (November 2026): needs Windows, the DualSense and Warzone

Procedure, tools and what to record: `docs/performance-investigation.md` §5.

| # | Check | Expected |
|---|---|---|
| WZ1 | Scenarios A–F, old build and new build, NEXUS placed where it is during play | With the new build, C–F are within run-to-run variation of A (average FPS and 1% lows); WebView2 near 0% GPU while the game has focus |
| WZ2 | D-min and D-3D (new build) | D-3D ≈ D-min: the 3D view doesn't redraw while the game is focused, and the status lines update about 4 times a second |
| WZ3 | Click NEXUS while D-3D runs, then back into the game | NEXUS shows the current state at once and updates smoothly while focused; back in the game, it slows down again |

## Input feel through NEXUS (November 2026): needs Windows, the controller and Warzone

Procedure and how to read the numbers: `docs/input-timing.md` §5.

| # | Check | Expected |
|---|---|---|
| IT1 | `joy.cpl` while playing | Only *Controller (XBOX 360 For Windows)* is listed (no double input from the PlayStation controller) |
| IT2 | Performance page after a minute of play, scenarios B–D | Time between reports and between frames sent: median ≈ 4 ms, 99th < 5 ms; reports already waiting 0; stale reports skipped 0; processing 99th < 1 ms |
| IT3 | Compare A (controller used directly) with B, then C and D | Note which feels different and the Performance numbers for it |
| IT4 | NEXUS stick deadzone at 0 vs the default 5 %, same Warzone settings | Note whether small aim movements feel closer to A |

## DualShock 4 (November 2026): needs Windows and a DualShock 4 on USB

Report format and how it was checked: `docs/dualshock4-protocol.md`. Note the revision (*Settings › Device scan*: CUH-ZCT1 or CUH-ZCT2) with each result.

| # | Check | Expected |
|---|---|---|
| D41 | Plug in the DualShock 4 with a Micro-USB data cable | Within about a second the Dashboard and sidebar say **DualShock 4**; *Live Viewer › Health* shows *DualShock 4 USB report 0x01* and about 250 reports/s |
| D42 | *Live Viewer › Test* | Every step passes (there's no Mute step); Share, Options and PS register; both triggers reach 0 and 100 %; both sticks reach every edge and return to centre |
| D43 | *Live Viewer › Live* with nothing touched; then each stick to each edge; then a finger on the touchpad's corners | Sticks rest at (or within a few steps of) 0; up is positive; touch reaches about 1919 × 941 |
| D44 | `joy.cpl` with Xbox output on: every button, d-pad diagonals, sticks, triggers | Each lights the matching Xbox control; nothing stays pressed after release |
| D45 | Remap Cross → B, a hold-to-activate macro, a combination, switch profiles from the sidebar | Same behaviour as with a DualSense |
| D46 | Unplug while holding a button and while a macro plays; plug back in | The Xbox controller goes neutral and is removed; after replugging it starts neutral and nothing is held |
| D47 | DualSense and DualShock 4 plugged in together | Both are listed with their own model; each one's input shows only on its own entry |
| D48 | *Lighting & Haptics*: light bar on with a colour, *Test vibration* | The light bar changes colour; both motors run and stop |

## Profile Manager (November 2026): needs Windows, a controller and two games

Simulated-engine and unit tests cover the store, the switching rules and the page; these checks need real games in front.

| # | Check | Expected | Result |
|---|---|---|---|
| PM1 | Link game A to profile A, auto switching on; start game A, wait 2 s | Profile A becomes active (sidebar and *Profiles*), its mapping works in the game | |
| PM2 | Alt-tab to the desktop for 2 s, then back | The profile before the game returns on the desktop; profile A again in the game | |
| PM3 | Close game A | The previous profile returns | |
| PM4 | Link game B to profile B; switch straight from game A to game B | Profile B in game B; after closing both, the original profile | |
| PM5 | In game A, pick another profile by hand | It stays; leaving the game does not override your choice | |
| PM6 | Hold a button while a game switches the profile (e.g. hold R2 while alt-tabbing in) | No stuck or doubled input; the new profile's mapping applies from the next press | |
| PM7 | Duplicate profile A, change the copy's mapping; switch between them | Each keeps its own settings; the original is unchanged | |

## GameSir G7 Pro 8K (December 2026): needs Windows and the controller

How it works, what each number means and the exact steps: [`docs/gamesir-g7-pro-8k.md`](../docs/gamesir-g7-pro-8k.md#when-the-controller-arrives). **User-reported results with the real controller (13–14 December 2026, cable only) are in the Result column of GS1, GS3 and GS16; no status has changed, and every other check is still open.** Note the connection (cable or 2.4 GHz dongle), the polling mode and the NEXUS commit with each result, and attach the diagnostics report.

Status labels:
- **Automated and passed:** covered by a test that ran and passed (scripted XInput, no controller). It shows NEXUS's own logic, not the controller.
- **Automated and failed:** a test ran and failed. None at the moment.
- **Requires physical hardware:** only the real G7 Pro 8K can answer it.
- **Requires further investigation:** an automated check exists but hasn't run (it needs Windows with ViGEmBus), or the answer is unknown.

| # | Check | Expected | Automated | Status | Result |
|---|---|---|---|---|---|
| GS1 | Wired detection: plug in by cable (XInput mode) | Dashboard and sidebar say **GameSir G7 Pro 8K** within about 2 s; *Settings › Devices* lists its slot as read | Scripted detection, `xinput_tests::a_gamesir_is_recognised_…` | Automated and passed (scripted); **Requires physical hardware** | Cable: detected, and NEXUS created its virtual output (User report, 13 Dec 2026, dev build `c8479c8`). Time to detection and the Dashboard/sidebar labels not reported, so not yet confirmed against *Expected*. |
| GS2 | 2.4 GHz detection: dongle plugged in, controller on in 2.4 GHz mode; record its IDs first with [the read-only steps](../docs/gamesir-g7-pro-8k.md#the-dongles-id-gs2-gs3) (virtual output off) | Same as GS1 | — | **Requires physical hardware** | |
| GS3 | Identification: *Settings › Devices › GameSir controllers* line for its slot | Vendor **3537**; write down the product ID for cable **and** dongle. If the line says *Another controller …*, it isn't read: note the IDs | Identity layout through `XInputGetCapabilitiesEx`: confirmed with a ViGEmBus stand-in (3537:1022) on GitHub's Windows 11 ARM64 machine (runs 48715186308 attempt 2, 48816883005, 48818710100). Says nothing about the real controller's IDs | Layout automated and passed (Windows 11 ARM64 stand-in); **Requires physical hardware** | Cable: **3537:1034** (User report, 13 Dec 2026, dev build `c8479c8`). Dongle: not checked. Incomplete until the dongle ID is recorded. |
| GS4 | Every button: *Live Viewer › Test* and *Live* | A, B, X, Y, D-pad (incl. diagonals), LB, RB, both stick clicks, View, Menu, Home each register once and release; back buttons/M aren't listed (not in XInput) | Every bit round-trips exactly, scripted end to end | Automated and passed (scripted); **Requires physical hardware** | |
| GS5 | Sticks | Rest at (or within a few steps of) 0; reach ±1 at every edge; up is positive | Every edge value round-trips bit-exactly to the virtual Xbox 360 controller | Automated and passed (scripted); **Requires physical hardware** | |
| GS6 | Triggers | 0 % released, 100 % fully pulled, smooth in between (256 steps) | All 256 steps, scripted | Automated and passed (scripted); **Requires physical hardware** | |
| GS7 | Live Viewer | Model, connection, live input, Health; the note about the Xbox-layout picture shows | Labels and control lists unit-tested | Automated and passed (unit); **Requires physical hardware** | |
| GS8 | Virtual Xbox output: `joy.cpl` with Xbox 360 output on | Every GameSir control lights the matching Xbox control on NEXUS's virtual controller | Scripted GameSir → recording output backend. NEXUS → ViGEmBus → XInput output is covered by the loopback workflow's engine steps with synthetic DualSense reports, not with GameSir input | Automated and passed (scripted); **Requires physical hardware** | |
| GS9 | Disconnect and reconnect: unplug while holding A and during a macro; plug back in; same with the dongle (turn the controller off) | The virtual controller goes neutral and is removed; after reconnecting nothing is held, no restart needed | `xinput_tests::disconnect_ends_output_with_a_neutral_frame_…` | Automated and passed (scripted); **Requires physical hardware** | |
| GS10 | Macros: a macro triggered by R3, a remap A → B | Same behaviour as with a DualSense | `xinput_tests::a_macro_runs_from_a_gamesir_button`, `processing_runs_on_gamesir_input` | Automated and passed (scripted); **Requires physical hardware** | |
| GS11 | Stability: 30 minutes of play, cable, then dongle | No disconnects, *Failed XInput calls* 0, no findings on *Performance* other than the double-input note | — | **Requires physical hardware** | |
| GS12 | Actual polling frequency, each mode, stick moving continuously | Note *Measured polling rate*, *Time between polls*, *Input changes seen*, *XInput packet number*, *Polls that missed packets*. Expect well below 8,000/s | Stand-in on Windows 11 ARM64 printed rates per mode before per-interval pacing (run 48818710100: 2.5k–9.4k polls/s while the stand-in changed every read, Standard included; fixed since, not yet re-measured on Windows). Pacing on a fake clock: one poll per interval up to 8,000/s, unit-tested; locally (Linux harness `polling_load`) never above the interval. A virtual machine and a virtual pad, not the controller | **Requires physical hardware**; Windows timer behaviour **Requires further investigation** | |
| GS13 | Input-to-output latency | *Performance › Processing in NEXUS* median and 99th %; NEXUS can't measure controller or game latency | Per-report cost benchmarked without Windows (~0.75 µs median handler); allocation-free path tested | Automated and passed (NEXUS's part, scripted); **Requires physical hardware** | |
| GS14 | CPU per mode: *Reader CPU* while moving the stick, then 5 s idle in Automatic | Note each; Automatic idle should be about Standard's | Stand-in on Windows 11 ARM64 printed reader CPU per mode before per-interval pacing (run 48818710100; virtual machine, input changing every read). Locally (Linux harness `polling_load`, after pacing): Standard 2.3 %, Maximum ~8 % of one core with input changing on every poll, against 99 % before | **Requires physical hardware** | |
| GS15 | Feedback-loop prevention: Xbox 360 output on | *Settings › Devices* shows NEXUS's own controller as *never read* or as another controller 045E:028E; only one GameSir entry; no second virtual controller appears | Identity and slot layers, scripted (`nexus_never_reads_its_own_virtual_xbox_controller`, `a_slot_taken_by_nexus_virtual_controller_…`); a wrong ViGEmBus index never blocks a GameSir, scripted (`a_wrong_player_index_…`) and on Windows 11 ARM64 with a stand-in (see GS17) | Automated and passed (scripted); **Requires physical hardware** | |
| GS16 | Double input: in a game, press A once with Xbox 360 output on | Note whether the game reacts twice / sees two controllers. **Don't change HidHide for this without reading the consequences first** (`docs/gamesir-g7-pro-8k.md#double-input-in-games`) | — | **Requires further investigation** | Cable, user-reported, read on the PC on 13 Dec 2026. **HidHide:** cloaking on, inverse mode off; ticked entry `HID\VID_3537&PID_1034&IG_00` (the GameSir's HID gamepad); NEXUS on the allowed list. **HID side hidden:** a process not on the list got Windows error 5 (access denied) opening that HID device. **XInput side not hidden:** the same process still read the GameSir through XInput slot 0 (`XInputGetState` returned 0). NEXUS was not running for this test. **Two controllers seen:** Steam's controller log, 12 Dec 2026 13:00:03–13:01:24, listed 3537:1034 at index 0 and 045E:028E at index 1. That 045E:028E pad was a ViGEmBus virtual pad, not a physical one (user-reported from the Windows device record): `HID\VID_045E&PID_028E&IG_01\3&15121632&0&0000`, under `USB\VID_045E&PID_028E\01`, parent `ROOT\SYSTEM\0001` (ViGEmBus); last arrival 13:00:02, last removal 13:01:24. Which program created it is not proven; NEXUS is the likely one, but that is inferred. **Not confirmed:** whether one press counts twice inside a game. **Setup note:** HidHide was also hiding four of NEXUS's own ViGEmBus pads (`HID\VID_045E&PID_028E&IG_00` to `IG_03`); removed from the list on 13 Dec 2026; `joy.cpl` not re-checked since. HidHide's own guide says Xbox/XInput controllers may stay visible even when ticked. **14 Dec 2026 (owner-reported, cable, HidHide 1.5.230):** the GameSir's XInput interface `USB\VID_3537&PID_1034&MI_00\6&1B8FF127&0&0000` hidden with HidHide's command-line tool, NEXUS allowed. **A passed:** a program not on the allowed list sees no XInput slot, and opening the XUSB and HID devices gets Windows error 5, before and after a replug. **B passed:** NEXUS read every input (87 s run). **C passed:** only 045E:028E visible; 10 taps of A gave exactly 10 presses. **D passed:** Steam's `controller.txt` lists only 045e 028e; Windows Settings shows one Xbox 360 Controller. **Browser Gamepad API passed:** one pad, 10/10 A, 5/5 D-pad down. **Replug with NEXUS running passed.** **E (press A once in a real game) not run: blocked**, every installed game uses anti-cheat. The owner keeps the entry hidden for daily use. No code was changed. **Open until E passes**; GS16 is not passed. Steps and caveats: [`docs/hidhide-setup.md`](../docs/hidhide-setup.md#gamesir-g7-pro-8k-xinput). |
| GS17 | ViGEmBus player slot vs the real XInput slot: Xbox 360 output on, GameSir connected (cable, then dongle) | Note which *Player* row in *Settings › Devices* shows the GameSir, which shows 045E:028E (NEXUS's controller), what the sidebar says NEXUS's controller is, whether any row says "NEXUS's player-slot report ignored here", and whether the sidebar or Virtual Controller page says "player slot unknown". The GameSir must keep working either way | ViGEmBus's index is the LED the Xbox driver lit, not a guaranteed slot. On GitHub's Windows 11 ARM64 machine (build 26200) it was 0 for every pad, whatever its slot: 21 of 51 readings matched (run 48816883005, `vigem_player_index.rs`). A contradicted report reads "player slot unknown" in the UI (unit-tested) | **Requires physical hardware**; agreement on x64 Windows 11 **Requires further investigation** | |

## Release gate

No release (versioned or announced) until all of these are done on a real Windows 11 PC with a USB DualSense, and the results are recorded here with the date and NEXUS commit:

1. **CF1–CF3, CF7** (Output Check, with Warzone running, 30+ minutes of play on the Performance page, unplug with a held button and a running macro).
2. **DS1**: no stale skips and no slow driver calls over 50 ms during that play session. Any call over 50 ms means the output-thread design in `docs/driver-performance.md` is needed before a release.
3. **WI1, WI2, WI5, WI8, WI10** (close to tray during a game, Quit releases everything, start with Windows, single copy, uninstall cleanup).
4. **SM1, SM4, SM5** (stick swap, stick as d-pad, no flicker near the threshold), if those features are to be used.
5. **WZ1–WZ3** (Warzone frame rate with NEXUS running).
6. **D41–D48** if NEXUS is to be used with a DualShock 4.
7. **GS1–GS17** if NEXUS is to be used with a GameSir G7 Pro 8K.
8. A Warzone session with the profile you'll actually play: inputs respond normally, nothing stays pressed after alt-tab, after closing NEXUS to the tray, or after quitting it. NEXUS does not try to avoid anti-cheat; if Warzone rejects virtual controllers or macros, stop using NEXUS there.

Automated results (unit, simulated-engine and installer tests on GitHub's Windows machines) do not count towards this gate.
