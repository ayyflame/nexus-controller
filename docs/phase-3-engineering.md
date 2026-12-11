# Phase 3: core functionality and controller output (2026-11-27)

What this phase changed, what it measured, and what is still unverified. Baseline: `feature/core-expansion` at `bcd1645`, 505 Rust tests passing.

## 1. DualShock 4 virtual output

### What blocked it

The pieces were mostly there: the `VirtualControllerBackend` boundary, the one-device-per-controller `VirtualOutputManager`, and a tested `translate::to_ds4`. Three things stopped it:

1. `ViGEmBackend::supports` and `connect` accepted only Xbox 360.
2. `set_virtual_output` (Tauri) rejected `dualShock4` outright.
3. The UI hard-coded DualShock 4 as "not available in this version".

The real hazard was not in that list. A virtual DualShock 4 has Sony's IDs (054C:05C4), and NEXUS reads DualShock 4 controllers with those IDs. If NEXUS read its own output, it would create another virtual pad for it, again and again.

### Research and decision

| Question | Finding |
|---|---|
| Does ViGEmBus support DS4? | Yes: it is one of its two target types (`DualShock4Wired`, type 2). The Milestone 1 approval already covered "both Xbox 360 and DualShock 4" ([`virtual-driver-evaluation.md`](virtual-driver-evaluation.md)). |
| Maintenance | Unchanged: ViGEmBus is retired (archived Nov 2023), signed 1.22.0 is final. DS4 output adds no new driver risk beyond what Xbox output already has. |
| Rust interface | `vigem-client` 0.1.4 (MIT, already used) has DS4 behind its `unstable_ds4` feature. Before enabling it, its structures were checked against ViGEmBus's own definitions: `IOCTL_DS4_SUBMIT_REPORT` = `0x2AA80C` (`CTL_CODE(FILE_DEVICE_BUS_EXTENDER, 0x801 + 0x202, METHOD_BUFFERED, FILE_WRITE_DATA)`), target type 2, `DS4_SUBMIT_REPORT` = Size, SerialNo, 9-byte `DS4_REPORT` (padded to 10), 20 bytes in all. |
| Alternatives | As in the 2026-11-20 evaluation: a VHF driver of our own could present DS4 but needs EV signing; libvirtualhid is paid on Windows; VIIPER is the next backend to evaluate. None is needed for DS4 now. |
| New dependencies | None. A feature flag on an existing crate; two workspace crates as test-only dependencies of the Windows loopback check. |

### Architecture (what maps to what)

The requested shape (`ControllerOutput`, `Xbox360Output`, `DualShock4Output`, `OutputReport`, `OutputDeviceManager`) already existed under other names. It was extended rather than duplicated:

| Concept | In NEXUS |
|---|---|
| Normalized controller state | `nexus_controller_core::ControllerState` (after processing and macros) |
| Output selection | `VirtualOutputKind` (profile + consent switch → `Engine::set_output_mode`) |
| Report construction | `translate::to_xusb`, `translate::to_ds4`, and the new `translate::OutputReport` (one frame in the format of the device that receives it) |
| Device lifecycle and policy | `VirtualOutputManager` (one device per physical controller, neutral before removal, retry after failure), now with `active_kind()` and `refuse()` |
| Driver | `VirtualControllerBackend` → `vigem::ViGEmBackend` (one `Pad` enum: Xbox or DS4 target) |
| What a build can create | `supported_kinds(backend)` → `EngineStatus.supportedOutputs` → UI and `set_virtual_output` |

Input processing is untouched and shared: both output types receive the same processed state.

### Mapping

By position, not by Xbox letter: Cross/Circle/Square/Triangle, L1/R1, L3/R3, Share (Create)/Options, PS and touchpad click (special bits), D-pad as a hat (8 = neutral, diagonals included), sticks 0–255 (centre 128, Y down), triggers 0–255 with the L2/R2 bits set above 0. Mute is not sent. Neutral: sticks 128, hat 8, nothing pressed. Touch positions, motion, battery and the game's lightbar/rumble are not passed through (basic report).

### Never reading its own output

1. `classify_origin` marks HID devices under a root-enumerated bus (ViGEmBus is `ROOT\SYSTEM\…`) as virtual; they are never opened.
2. If a 054C:05C4 controller's ancestry can't be read (origin *unknown*), NEXUS refuses DS4 output for that controller and says why; Xbox output still works.

### Tests

- `translate`: every control at once, release to neutral, trigger bits across the range, stick ends and centre, PlayStation positions, `OutputReport`.
- `VirtualOutputManager`: refusal removes the device after a neutral frame and is not retried; `supported_kinds`.
- Engine (`ds4_output_tests.rs`, synthetic reports, recording backend): every button by position, D-pad, sticks and triggers; status (active, no XInput slot, supported list); switching Xbox ↔ DS4 ↔ off keeps one device and releases held buttons; unplug and shutdown release first; a macro-held button moves cleanly between devices; **NEXUS never opens its own virtual DS4** (the mock HID bus gains the virtual device when it is created); unknown-origin refusal; a physical first-revision DS4 can use DS4 output; repeated-frame counting follows the output format.
- Zero allocations per report with DS4 output.
- Tauri: `check_output_request`.
- UI: options from `supportedOutputs`, DS4 active/selected/refused states, the `joy.cpl` hint, HidHide steps, sidebar and Dashboard checklist wording; browser suite `p2-vc-e2e` (87 checks).

### Not verified

No Windows run of DS4 output has happened. `crates/virtual-controller/tests/ds4_hid_loopback.rs` (Windows only, `#[ignore]`) is the check; it was added to the manual *XInput loopback check* workflow and type-checks for `x86_64-pc-windows-msvc`. Hardware steps W1–W8 are in [`tests/hardware-verification.md`](../tests/hardware-verification.md). Until those pass, DS4 output is **unverified**.

## 2. Macro engine audit

How it works: each controller's `MacroRunner` evaluates every macro as a pure function of the time since it started (`sequence_state_at`) on each report, ORs the results, then hides blocked triggers that no macro presses. Nothing about a button is stored between frames.

| Question | Answer | Evidence |
|---|---|---|
| Can one macro release a button another holds? | No: presses are recomputed and ORed every frame; a Release step affects only its own macro's hold | `a_macro_never_releases_a_button_another_macro_holds` |
| Does stopping one macro affect another? | No | `stopping_one_macro_leaves_the_others_playing` |
| Ordering | Deterministic (OR is order-independent; block-before-press is fixed) | existing `several_macros_combine…` |
| Repeat While Held | Starts on press, stops on the first frame the trigger is up; 500 press/release cycles at report pace leave nothing held | `repeat_while_held_survives_rapid_press_release_cycles` |
| Toggle | One toggle per press however long it is held; second press stops | `toggle_held_down_for_a_long_time_toggles_once` |
| Drift | None: passes are counted from the start time, so an hour in, a pass still starts on its exact boundary | `long_running_repeat_has_no_timing_drift` |
| Stop All | Ends every mode, including Play Once mid-sequence; needs a fresh press | `stop_all_also_ends_a_play_once_macro_mid_sequence` and existing tests |
| Disconnect, shutdown, output switch, profile switch | Neutral frame before any removal; macros stop on disconnect and on reload; a trigger held through a reload is latched | engine tests (existing and `ds4_output_tests`) |

**Fixed:**
- Idle ticks while a macro played allocated on every tick (`playing()` built a list of IDs to test for emptiness). **Measured: 2 allocations per idle tick → 0** (`idle_ticks_while_a_macro_plays_make_no_heap_allocations`), via the new `MacroRunner::is_playing()`.
- The editor's "presses may merge" warning ignored the loop boundary of Play Once with a repeat count above 1. It now checks it (`macroTiming.test.ts`).

**Timing precision (not changed in Phase 3; done in Phase 4, see [`phase-4-engineering.md`](phase-4-engineering.md#3-macro-engine)).** Macro output changes when a frame is produced: on each controller report (about every 4 ms over USB) or an idle tick. A step boundary is therefore late by up to one report interval (0–4 ms), never early, and never cumulative. Waking at the exact boundary would need a high-resolution waitable timer (`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`) waited on together with the HID read in `windows.rs`: a plain short read timeout doesn't help, because whole-millisecond timeouts and Windows' default ~15.6 ms timer resolution end the wait no earlier than the next report. That change is worth trying only with before/after measurements on Windows (Output Check timing or the CI loopback), so it is left as a recommendation. Macro file formats are unchanged.

## 3. Input pipeline performance

The pipeline was audited and optimised earlier ([`latency-audit.md`](latency-audit.md)). This phase checked that its changes cost nothing:

`hotpath_benchmark` (release, Linux container, mock HID and a mock virtual pad, Repeat While Held macro playing, Xbox output), 6 interleaved runs of each build:

| | `bcd1645` (before) | this phase (after) |
|---|---|---|
| Report → virtual submit, p50 (median of runs; range) | 308 ns (293–472) | 322 ns (295–355) |
| Whole handler, p50 (median; range) | 562 ns (533–860) | 595 ns (546–653) |
| Allocations per report | 0 | 0 |

The ranges overlap almost completely: no measurable change, which was the goal (the per-report path now builds a kind-aware `OutputReport` instead of always an Xbox report). Simulation only; not Windows, not USB.

Polling: unchanged. NEXUS reads every report the controller sends; it does not raise or fake a polling rate. The Performance page keeps report spacing, processing, driver call and end-to-end separate (end-to-end is labelled *Not measured*).

## 4. Customization

- **Conflicts** (`find_conflicts`): messages now use the names players know (L1, R3, Cross; previously Rust names like `LeftShoulder`). New checks: a button remapped more than once (only the first rule runs, now said so, also inside layers), a combination button that also starts a macro, and a gyro button that also starts a macro.
- **Profiles:** switching profiles already stops macros, latches held triggers and sends a neutral frame while the controller is silent (existing tests). Profiles apply to every connected controller; **per-controller profiles don't exist** and were not added here (it needs a profile-to-controller binding in storage and the engine).
- **Skins (assessment, no code):**
  - DualSense: textures are painted for a white controller and the Midnight Black finish recolours them in the shader by brightness bands (white plastic → plate colour, grey printing → print colour). Replacing the two fixed colours with uniforms gives any body/print colour with no new textures. Controls are already separate objects, so button colours are possible once each control gets its own material instance.
  - DualShock 4: textures are black, so the same recolouring can darken but not lighten; a custom colour needs an albedo replacement or a white base texture.
  - Saveable/per-profile skins need a stored setting (a profile field would need a migration plan); custom textures need a size and format limit and must stay local files.
  - Recommended first step: parametric plate/print colours for the DualSense finish (two uniforms, a pure colour function shared with the tests, as `blackFinishPixel` is now), stored as an app setting. Not done in this phase.

## 5. Installer and updater (review)

- Installer: NSIS per-user plus MSI, WebView2 bootstrapper, startup clean-up on uninstall. It installs **no drivers** (hooks checked); ViGEmBus and HidHide stay user-installed with consent.
- Updater: implemented (signature check before install, backup first), but **off**: `plugins.updater.pubkey` and `endpoints` are empty and the app refuses to check unless a valid public key is configured. No key is in the repository. Turning it on needs the owner's accounts ([`release-setup-checklist.md`](release-setup-checklist.md)); no signed update has been tested end to end with production keys.
- Nothing was changed in this phase.

## 6. Still to verify on Windows

1. `ds4_hid_loopback` with ViGEmBus installed (one device, classified virtual, every control reads back, removed cleanly).
2. Hardware rows W1–W8 (DS4 output with a DualSense and with a physical DualShock 4).
3. The browser suites ran in headless Chromium on Linux, not in the Tauri WebView2 window.
