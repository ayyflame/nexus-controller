# Phase 4: DS4 output validation, macro precision, mapping and customization (2026-11-28)

Baseline: `feature/core-expansion` at `bcd1645` plus the uncommitted Phase 3 work ([`phase-3-engineering.md`](phase-3-engineering.md)): 538 Rust tests and 224 frontend unit tests passing. Everything below was measured or tested in a Linux container with simulated controllers and drivers. **Nothing in this phase was run on Windows or with a physical controller**; see §8.

## 1. Architecture as audited

```
HID read (reader thread, one per controller)
  → parse (DualSense / DualShock 4 parser)          → ControllerState (physical)
  → processing (sticks, triggers, stick buttons,
    gyro, touchpad, combinations, layers, remap)    → ControllerState (output)
  → macros (read the *physical* triggers, press
    output buttons, hide their triggers)
  → virtual output (Xbox 360 or DualShock 4 report) → ViGEmBus
```

- **Order:** mapping runs before macros, on purpose. A macro's trigger is the physical button (remapping it doesn't move the macro), and a macro presses output buttons directly (they aren't remapped again).
- **Profiles** (SQLite schema v4): `profiles` (settings JSON, virtual output, games), `macros`, `profile_macros`, and `app_settings` (key/value). Per-game switching runs in the Tauri game watcher (`AutoSwitcher`). No schema change was needed in this phase.
- **Found and fixed in the audit:** a macro trigger that hides itself from games (*Hide the trigger button from games*, the default) still reached games **as its remap target** if it was also remapped: R3 remapped to Triangle and starting a macro sent Triangle while the macro played. Hidden triggers are now hidden from the remap stage too (`MacroRunner::hidden_triggers` → `InputProcessor::set_hidden_inputs`). Layers, combinations and gyro still see the physical button. Test: `a_hidden_macro_trigger_that_is_also_remapped_leaks_nothing`.

## 2. DualShock 4 virtual output

### Report correctness

- **Exhaustive translation tests** (`translate.rs`): an explicit vector for each of the 19 buttons (exact `buttons` and `special` bytes, triggers, sticks centred), every D-pad state including diagonals and all nine hat values, every raw stick byte on both axes of both sticks, every raw trigger byte with the L2/R2 bit rule, invalid values (NaN, ±∞, out of range), and 10 000 seeded random states decoded back by an independent decoder.
- **Fixed: stick bytes were off by one below centre.** Input reads `(raw − 128) / 127`, but DS4 output wrote `round((v + 1) × 127.5)`, so an unprocessed stick at 127 came out as 126 and 64 as 63 (the old test allowed ±1). Output is now the exact inverse, `round(128 + v × 127)`, with −1 written as 0. Every raw value passes through unchanged except raw 1, which input already reads as full travel (−1) and is sent as 0.

### Capabilities (ViGEmBus 1.22 through `vigem-client` 0.1.4)

| Feature | Status |
|---|---|
| Buttons, D-pad (hat), both sticks, both analog triggers, PS, touchpad click | **Supported** (basic `DS4_REPORT`) |
| Touch positions, gyroscope, accelerometer, battery level | **Possible with ViGEmBus, not implemented**: needs the extended report (`DS4_REPORT_EX`), which `vigem-client` 0.1.4 doesn't expose; adding it means our own IOCTL code (`unsafe`, in a crate that forbids it) that can't be verified here |
| Rumble and lightbar requests from games to the virtual DS4 | **Possible with ViGEmBus, not implemented**: DS4 notifications (`IOCTL_DS4_REQUEST_NOTIFICATION`) aren't exposed by `vigem-client` (it has Xbox notifications only) |
| Connection status | Always a wired USB device while it exists; NEXUS reports whether it exists |
| Bluetooth presentation, adaptive triggers, haptics | **Not supported by ViGEmBus** (would need a different driver or architecture) |

### Never reading its own output

- Classification by PnP ancestry, not VID/PID: a device under a `ROOT\…` or `SWD\…` bus is virtual and never opened. New regression vectors cover ViGEmBus children (several bus instances, lower case, a `ROOT\VIGEMBUS` bus), software devices, real USB through PCI / USB4 / ACPI host controllers, and *unknown* (no ancestry, USB nodes only, unknown buses such as USB-over-network).
- *Unknown* is never assumed physical: such a 054C:05C4 controller is still read, but gets no virtual DualShock 4, and a warning is logged naming Settings › HID Devices.
- Engine tests with the virtual DS4 appearing on the (mock) HID bus whenever it exists and disappearing when removed: repeated output switching Xbox ↔ DS4 ↔ off; replugging the physical controller three times with DS4 output on; a physical first-revision DS4 (also 054C:05C4) together with the virtual one, including a replug. In every case exactly one controller is read, the virtual pad is never opened, and there is one virtual device per connection.

### Lifecycle under stress

300 output switches from another thread while reports stream: never two virtual devices at once, every removal preceded by a neutral frame for that device, and the last request wins (`rapid_output_switching_from_another_thread_never_makes_two_devices`, 5/5 repeated runs). What a build can create (`supportedOutputs`) is independent of whether the driver is installed.

## 3. Macro engine

### Where the late edges came from (measured first)

`crates/engine/tests/macro_timing.rs`: the whole engine on a stand-in HID device that sends a report every 4 ms on a fixed schedule and whose read blocks until a report or the timeout (like Windows); a recording virtual controller timestamps every frame. Error = when a press/release reached the virtual controller minus when the macro's timeline put it.

Before: errors spread evenly from 0 to one report interval (≈ 4 ms). Macro evaluation and the driver call take microseconds (hot-path benchmark), so the delay was neither: **macros only changed when a report arrived**, and the read waited for the next report (or 100 ms).

### Change

- `MacroRunner::next_change()`: the next step boundary (press, release, next pass) or hold-to-activate time, counted from the latest evaluation, allocation-free.
- `SessionHandler::next_wake()`: the reader's read waits no longer than that; on wake an idle tick evaluates the macro (also while a hold-to-activate trigger is arming). Normal input is unchanged: without a playing macro the read waits for reports exactly as before.
- **Windows** (`device-manager/src/windows.rs`): a read timeout is now rounded **up** to whole milliseconds (a 0.4 ms wait used to become 0 and return at once). Read waits under 20 ms (a macro step is due) end on a per-connection high-resolution waitable timer (`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`), waited on together with the HID read; without it a plain wait only ends on the 15.6 ms system tick. No system-wide timer-resolution change, no thread-priority change, no busy waiting. Windows versions without such timers fall back to the plain wait. **Type-checked and linted for Windows only; not run on Windows.**
- A bug found by the benchmark and fixed before measuring "after": the next boundary was first computed from the time of asking, so a report handled 0.1 ms before a boundary made the reader skip that boundary until the next report.

### Measurements (simulation, release build, Linux, 4 ms reports)

Median / p95 / p99 / max error in ms, edge after its scheduled time:

| Scenario | Before | After |
|---|---|---|
| Repeat While Held, press 20 ms, presses | 1.985 / 4.006 / 4.067 / 4.067 | 0.088 / 0.148 / 0.188 / 0.188 |
| … releases | 2.000 / 4.002 / 4.203 / 4.203 | 0.089 / 0.142 / 0.155 / 0.155 |
| Press 50 ms, presses / releases (max) | 4.121 / 2.138 | 0.209 / 0.194 |
| Press 100 ms (max) | 3.999 / 4.034 | 0.168 / 0.202 |
| Press 250 ms (max) | 4.103 / 2.109 | 0.166 / 0.221 |
| Press 500 ms (max) | 4.053 / 4.021 | 0.146 / 0.127 |
| Press 1000 ms (max) | 3.973 / 3.925 | 0.106 / 0.123 |
| 50 ms, wait 20 ms (max) | 4.096 / 4.110 | 0.190 / 0.157 |
| 50 ms, wait 500 ms (max) | 2.113 / 3.998 | 0.209 / 0.151 |
| Toggle 50/50 (max) | 4.099 / 2.151 | 0.149 / 0.154 |
| Two macros at once, A / B presses (max) | 4.173 / 4.004 | 0.085 / 0.140 |
| Stop All mid-press → release (median / max) | 1.634 / 3.762 | 1.690 / 3.886 (unchanged: see below) |
| Unplug mid-press → release (median / max) | 0.055 / 0.081 | 0.044 / 0.059 |
| CPU, controller idle / macro playing (process, incl. the report feeder) | 2.2 % / 2.2 % | 1.8 % / 2.0 % (within the 0.2 % resolution: no measurable change) |
| Allocations per report / per idle tick / per `next_wake` | 0 / 0 / – | 0 / 0 / 0 |

How much of this reaches Windows depends on its timers, modelled by rounding read timeouts up to a granularity (`NEXUS_TIMER_QUANTUM_US`):

| Granularity (model) | Press 20 / 50 / 100 ms, max error |
|---|---|
| 15.6 ms (Windows default, plain waits) | 4.0 / 4.0 / 4.0 ms: **no gain**, same as before |
| 1 ms (a cautious stand-in for the high-resolution timer) | 1.1 / 0.4 / 1.1 ms |

This is why short waits use the high-resolution timer on Windows. The real Windows figure is unmeasured: `cargo test -p nexus-device-manager --lib short_read_wait_precision -- --ignored --nocapture` (Windows) prints how late a 2 ms wait ends with and without it.

**Stop All** still takes up to one report interval: it is requested from another thread and is applied on the reader's next report. It is a manual action; waking a blocked HID read from another thread was not worth the risk.

### Cancellation and overlap (tests)

Stop All on the exact frame of a press presses nothing; on the exact frame of a release it releases; one macro can't release a button another holds (Phase 3); stopping one leaves others playing; trigger release, profile switch (reload latches held triggers), output switch, output off, unplug and shutdown release first (engine tests).

## 4. Mapping and profiles

- **Remap matrix:** every button to every button and to *disabled* (19 × 20 cases): pressing the source produces exactly the target and nothing else, triggers fully pressed when targeted, nothing left on release. D-pad, stick clicks and analog triggers are buttons like any other, so D-pad ↔ button, stick-click and trigger ↔ button remaps were already supported; this proves it.
- **New conflict:** a button that starts a macro and is also remapped (base or layer): the remap has no effect while the macro hides its trigger, and the message says how to resolve it.
- **Profile per controller type** (Profiles › *Use for*): a profile can be chosen for "a DualSense (or Edge)" and/or "a DualShock 4". When the connected controllers change and they are all of one type, NEXUS switches to that type's profile, unless a game's profile is in effect (games win) or automatic switching is off.
  - Stored in `app_settings` (`controller_profile.dualSense`, `controller_profile.dualShock4`): **no schema migration**; older builds ignore the keys. A choice pointing at a deleted profile is ignored.
  - Per *type*, not per individual controller: Windows gives no identifier that stays stable for every controller across ports and reconnects (many have no USB serial), so a per-device choice could silently stop matching. Per-device profiles would need such an identifier first.
  - Tests: storage, validation, deleted/garbled values, persistence across reopen, the switching rules (mixed types, no controller, already active, game in effect), the game switcher's `game_profile_in_effect`, the UI (browser, mock store).

## 5. Controller customization

- **What the models allow:** the DualSense textures are painted white, and NEXUS already recoloured them in the shader by brightness bands (white plastic, grey printing, dark parts). That is now a general *finish*: plate and print colours as shader uniforms, with **Midnight Black**, **White** and **Custom** (body and lettering colours) in Settings › General › Controller appearance. The 3D swatch still toggles White / Midnight Black.
- **Persistence:** this PC's webview storage (a display preference, separate from profiles and controller settings), validated (`#rrggbb`), with the old White/Black choice carried over. Restore default resets it.
- **Limits:**
  - Button caps share the white-plastic band, so they take the body colour. Separate button / D-pad / stick colours need one material instance per control (the controls are already separate objects); not done.
  - Separate left/right grips: the grips are part of one shell mesh; not supported.
  - DualShock 4: its textures are black, so a multiplicative recolour can't lighten them; it is always shown in its own colours.
  - Per-profile skins: not done (would need a profile field and a migration plan).
- Verified: unit tests for the colour rule and persistence; a WebGL (SwiftShader) browser run drawing all three finishes with no shader errors.

## 6. Driver review (2026-11-28)

Unchanged recommendation: **keep ViGEmBus 1.22 for now** ([`virtual-driver-evaluation.md`](virtual-driver-evaluation.md)). ViGEmBus is archived (final release 1.22.0, Nov 2023). VIIPER documents Xbox 360 and DualShock 4 (V1) emulation over USB/IP but needs the usbip-win2 kernel driver on Windows, and projects using it label themselves experimental. The successor from ViGEm's author (VirtualPad) is proprietary, with redistribution limits reported second-hand. Next step when needed: a `ViiperBackend` prototype behind `VirtualControllerBackend`, measured with `macro_timing` and the XInput/HID loopback checks.

## 7. Files

- Engine/virtual output: `crates/virtual-controller/src/translate.rs`, `crates/engine/src/{lib.rs, tests.rs, hotpath_tests.rs, ds4_output_tests.rs}`, `crates/engine/tests/macro_timing.rs` (new).
- Device reading: `crates/device-manager/src/{session.rs, windows.rs}`, `crates/dualshock4/src/identify.rs`.
- Macros: `crates/macro-engine/src/playback.rs`. Mapping: `crates/input-processing/src/{lib.rs, processor.rs, config.rs, advanced_tests.rs, processing_tests.rs}`.
- Profiles: `crates/profile-manager/src/{controller.rs (new), lib.rs, meta.rs}`, `crates/app-detect/src/lib.rs`, `apps/desktop/src-tauri/src/{commands.rs, game_watch.rs, lib.rs}`.
- UI: `apps/desktop/src/{lib/appearance.ts (new), lib/dualsenseModel.ts, lib/controllerViewMode.ts, lib/profileManager.ts, lib/engine.ts, components/controller3d/{modelParts.ts, Controller3D.tsx}, components/profiles/Portability.tsx, pages/{Profiles.tsx, Settings.tsx}, styles/features/settings.css}` and tests.

## 8. Not verified (needs Windows, ViGEmBus and controllers)

Still true after Phase 5: the Windows code now also compiles and links for Windows (MinGW cross-build), but none of it has run on Windows. Status and the classified checklist: [`phase-5-engineering.md`](phase-5-engineering.md).

1. DS4 output on Windows: `ds4_hid_loopback`, hardware rows W1–W8 ([`tests/hardware-verification.md`](../tests/hardware-verification.md)).
2. The high-resolution read wait: `short_read_wait_precision` (Windows), then macro timing on Windows (rows M1–M4).
3. Per-controller-type profile switching with real controllers and a real game (rows P1–P3).
4. The Controller appearance colours in the real WebView2 window.
