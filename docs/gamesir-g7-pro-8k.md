# GameSir G7 Pro 8K (XInput input)

Status (December 2026): **implemented and tested with simulated and stand-in controllers. First user reports with a real G7 Pro 8K (13–14 December 2026, cable): detected as 3537:1034 and read, with NEXUS's virtual output on; double input remained until the GameSir's XInput interface was hidden with HidHide's command-line tool, which passed every check except a real game (see below). Every other check, and the dongle, is still untested.** Every claim below about the real controller is marked as unverified until the checks in [`tests/hardware-verification.md`](../tests/hardware-verification.md#gamesir-g7-pro-8k-december-2026-needs-windows-and-the-controller) are done.

## What it does

```
GameSir G7 Pro 8K (wired USB, or its 2.4 GHz dongle)
  → Windows' Xbox controller driver (xusb22) → XInput (xinput1_4.dll)
  → NEXUS XInput backend: polls the controller's XInput slot on a timer
  → 20-byte NEXUS report → the same engine as the DualSense:
     processing (dead zones, curves, remap, layers, combos) → macros
  → virtual Xbox 360 controller (ViGEmBus) or virtual DualShock 4 → game
```

The GameSir is shown as **GameSir G7 Pro 8K** on the Dashboard, the sidebar, *Live Viewer*, *Mapping*, *Performance* and *Settings*. Live Viewer, mapping, profiles (including *Profiles › Use for › A GameSir G7 Pro 8K*), virtual output and Macro Studio work the same as with a DualSense. DualSense and DualShock 4 support is unchanged; both kinds can be connected at the same time.

## Controls

| GameSir control | XInput | NEXUS control | Notes |
|---|---|---|---|
| A / B / X / Y | A / B / X / Y | South / East / West / North | Shown with Xbox names for the GameSir |
| D-pad | D-pad bits | D-pad | Opposite directions pressed together cancel out |
| LB / RB | shoulders | L1 / R1 | |
| LT / RT | 0–255 triggers | L2 / R2, all 256 steps | Digital press from 30/255 (XInput's own threshold) |
| Both sticks | ±32767 per axis | −1 … 1, exact | The round trip to the virtual Xbox 360 controller is bit-exact (tested for every edge value) |
| Stick clicks | thumb bits | L3 / R3 | |
| View / Menu | Back / Start | Select / Start | |
| Home (Xbox) | Guide, only through `XInputGetStateEx` | Home | Read only where xinput1_4 offers the undocumented `XInputGetStateEx`; *Performance* says whether it does. The Xbox Game Bar may also open on it |
| Back buttons (L4/R4), M, profile and other extras | **not in XInput** | — | Can't be read or mapped by NEXUS. If you assign them to a normal button on the controller, they work as that button |
| Gyro, vibration, lights | not in XInput's input state | — | Not read; NEXUS sends no vibration to the GameSir |

NEXUS adds nothing XInput doesn't report. Unknown button bits that appear are counted on the *Performance* page (*Unknown button bits*) so they can be reported.

## How it is found

- **Only XInput slots that identify as a GameSir are read**: USB vendor ID **0x3537**, read per slot through the undocumented `XInputGetCapabilitiesEx` (xinput1_4 ordinal 108). The vendor ID comes from a public USB log of the older G7 Pro (3537:1022). **The 8K model's product ID and its dongle's IDs are not published and not assumed**: any 3537 product is accepted. First real report (13 December 2026, user-reported, cable): the G7 Pro 8K identifies as **3537:1034** by cable, and NEXUS read it. The dongle's ID is still unknown. Record IDs with check GS3.
- A slot Windows can't identify, or any other vendor (including every standard Xbox 360 controller, 045E:028E), is **never read**.
- **Wired and 2.4 GHz:** both connect through Windows' Xbox controller driver, so both should appear as an XInput slot (unverified; GS1, GS2). **Bluetooth** uses another mode in which XInput isn't available (per GameSir's FAQ); NEXUS doesn't support it.
- **Connect and disconnect:** NEXUS listens for Windows USB device notifications and rescans every 250 ms for up to 5 s while a GameSir USB device exists without an XInput slot yet; otherwise it scans every second. Unplugging is noticed at the next poll (XInput reports "not connected"); the virtual controller goes neutral and is removed. Reconnecting needs no restart.
- **No duplicates:** each slot is one device (`xinput:slot0` … `xinput:slot3`). The same controller on a cable *and* its dongle at the same time would be two slots and so two controllers; don't do that.
- *Settings › Devices › GameSir controllers (XInput)* lists all four slots and what NEXUS does with each.

## Never reading NEXUS's own virtual controller

NEXUS's virtual Xbox 360 controller is itself an XInput controller, so reading it back would create an input feedback loop. Three layers prevent that:

1. **Identity:** ViGEmBus's virtual Xbox 360 controller reports 045E:028E; only 3537 is read. A slot whose identity Windows doesn't report is never read. This layer alone keeps NEXUS's own controller out.
2. **Reported slots, checked against XInput:** whenever a virtual Xbox 360 controller is created or changes, the engine passes the player slot ViGEmBus reports for it to the XInput backend. Those slots are skipped, and a connection reading one re-checks the slot's identity at once (instead of at the next 250 ms re-check), **unless XInput identifies a GameSir in that slot**. Then the report is wrong and is ignored, and the GameSir keeps being read.
3. **Recheck while reading:** every 250 ms the slot's identity is read again. If the slot now identifies as something else, the connection ends at once.

### Why ViGEmBus's player slot can't be trusted on its own

ViGEmBus's "user index" is not a slot number Windows hands out. ViGEmBus works it out from the player LED that Windows' Xbox driver last lit on the virtual controller (the `01 03 02..05` LED command, see `XusbPdo.cpp` in the ViGEmBus source), so it is right only where that driver lights LED *n* for slot *n*.

On GitHub's Windows 11 ARM64 test machine (build 26200, Windows' own Xbox 360 driver `xusb22` loaded from the driver store) it wasn't. In [run 48816883005](https://github.com/ayyflame/nexus-controller/actions/runs/48816883005), the record test plugged up to four virtual pads with distinct USB IDs in different orders and across a reconnect. ViGEmBus reported **index 0 for every pad in every reading**, while XInput put them in slots 0 to 3. The index matched only when the pad really was in slot 0 (21 of 51 readings). The first sighting was [run 48715186308](https://github.com/ayyflame/nexus-controller/actions/runs/48715186308), attempt 2. Before this was fixed, NEXUS trusted the report over XInput, so on a PC behaving like that it would have stopped reading the GameSir, then reconnected it, over and over. Now a report that names a GameSir's slot is ignored, and the GameSir is read as normal. More generally, NEXUS's virtual controller always reports 045E:028E, so a reported slot in which XInput identifies any other USB ID (a GameSir, an Xbox One or Series pad) is a wrong report. *Settings › Devices* then shows that slot as the controller XInput identifies, marked "NEXUS's player-slot report ignored here", and the Output Check says it can't tell which slot is NEXUS's, rather than comparing NEXUS's output against another controller. Everywhere a player number is shown (sidebar, Dashboard, Virtual Controller page, *Get ready to play*), such a contradicted report reads "player slot unknown" instead of a number, and no "another controller holds player 1" warning is raised from it.

Elsewhere NEXUS still shows the slot ViGEmBus reports, and that can't be confirmed. On a machine like the ARM64 test runner, NEXUS's controller can be called "player 1" when XInput has it as player 2 or later, and NEXUS can't detect that unless the reported slot holds a controller with another USB ID. (A real wired Xbox 360 pad reports the same 045E:028E as NEXUS's controller, so it can't be told apart.)

Not yet known: whether x64 Windows 11 PCs, or other Windows builds, show the same mismatch. GitHub's x64 Windows machines are Windows Server, which has no Xbox 360 driver, so XInput can't see a virtual controller there at all. The record test (`vigem_player_index.rs`, below) prints both numbers for several plug orders on any machine it runs on. GS17 records it on your PC.

### Telling NEXUS's controller from a physical Xbox 360 pad

NEXUS's virtual controller and a wired Xbox 360 pad both report 045E:028E. What each source can tell apart:

| Source | Available per | Distinguishes virtual from physical? |
|---|---|---|
| `XInputGetCapabilitiesEx` (ordinal 108): vendor, product, revision, two undocumented fields | XInput slot | No. ViGEmBus copies the Microsoft pad's descriptor; the stand-in reported revision 0x0114, the value Microsoft's wired pad is generally reported to use (not measured on a physical pad here). The two undocumented fields aren't read or relied on |
| ViGEmBus's player index | NEXUS's own virtual pad | Not reliably: it is the player LED, and was 0 for every pad on Windows 11 ARM64 |
| Windows' device tree (PnP): a ViGEmBus pad is a child of the ViGEmBus bus device (`ROOT\SYSTEM\…`), a physical pad of a USB host controller | Device node | Yes, reliably; NEXUS already uses it for HID controllers (DualSense/DualShock 4 virtual-device check) |
| A link from an XInput slot to its device node | — | None documented. The Xbox driver's own interface could be asked for its LED state, but that is the same LED information shown to be unreliable above |

So there is no reliable way to know which 045E:028E *slot* is NEXUS's own, and NEXUS doesn't guess. It needs none for safety: no 045E:028E slot is ever read, physical or virtual, so no exclusion rule depends on telling them apart. What remains is display. *Settings › Devices* says "reported as NEXUS's own virtual controller" rather than claiming it. The player number shown for NEXUS's controller, and the slot the Output Check reads, may belong to a physical Xbox 360 pad when one is connected and ViGEmBus's index is wrong.

## Double input in games

The GameSir is a normal Xbox controller to Windows, so **games can read it directly** as well as NEXUS's virtual controller: one press may count twice (once unprocessed, once processed), and NEXUS's virtual controller is usually player 2. *Performance* shows a finding about this.

There is no setting inside NEXUS that hides the GameSir from games. HidHide hides devices from other programs, but an XInput controller is two things to Windows: a HID device (what HidHide's list shows, and what `joy.cpl` and DirectInput games read) and an XInput interface (what most games, and NEXUS, read). HidHide's own [setup guide](https://docs.nefarius.at/projects/HidHide/Simple-Setup-Guide/) says Xbox/XInput controllers may stay visible even when ticked, a known limitation of its configuration client. The first real report shows exactly this (cable, user-reported, 13 December 2026; details in GS16): with the GameSir's HID entry (`HID\VID_3537&PID_1034&IG_00`) ticked in HidHide, a program not on HidHide's list was refused the HID device (access denied) but still read the controller through XInput slot 0, and Steam listed both the GameSir (3537:1034) and a ViGEmBus virtual 045E:028E pad (most likely NEXUS's output, though which program created it isn't proven). So ticking the HID entry hides the GameSir from HID and DirectInput readers only, not from XInput games. Whether one press counts twice in a game is not yet confirmed. Don't tick NEXUS's own virtual controller (`HID\VID_045E&PID_028E&IG_…`) in HidHide: that hides NEXUS's output, the controller games are meant to see. **Hiding the XInput interface itself (owner-reported, 14 December 2026, cable, HidHide 1.5.230):** with the GameSir's USB XInput interface `USB\VID_3537&PID_1034&MI_00\…` hidden through HidHide's command-line tool (the workaround HidHide's documentation gives for XInput controllers), its HID entry hidden as well and NEXUS allowed, a program not on the allowed list saw no XInput slot and was refused both devices, before and after a replug; NEXUS kept reading every input; Steam's controller log and Windows Settings listed only the 045E:028E virtual controller; 10 taps of A gave exactly 10 presses; a browser Gamepad API check saw one pad (10 of 10 A, 5 of 5 D-pad down); unplugging and replugging with NEXUS running worked. **Not checked: a real game** (test E; every game on that PC uses anti-cheat), so this is not yet a confirmed fix for games, and GS16 stays open. The steps, undo and caveats are in [`docs/hidhide-setup.md`](hidhide-setup.md#gamesir-g7-pro-8k-xinput). Don't change HidHide for this without understanding the consequences: hiding the wrong device can leave NEXUS, or every game, without a controller.

## Polling

XInput has no notification for new input, so NEXUS polls: it calls `XInputGetState(Ex)` for the controller's slot, compares the result with the previous one, and passes on **every change** (no smoothing, no merging, nothing dropped between two polls that NEXUS saw). Unchanged state is repeated to the engine every 4 ms, so the engine's silent-controller fail-safe works as with a DualSense.

**One poll per interval, however the input changes.** A poll never starts sooner than one interval after the previous poll began, including across reads: the reader thread asks for the next report straight after processing one, and a poll that is already due (the thread was busy for longer than the interval) is made at once, so pacing adds no delay beyond the interval itself. Until December 2026, the read polled immediately whenever it was asked, and waited only between unchanged polls. While the input kept changing, that polled as fast as the reader could loop, whatever the mode: a busy loop (Standard reached 8,370 polls/s at 22 % CPU on the Windows stand-in test; 3.7 million polls/s at 99 % CPU in the local harness below). The device manager's skip of stale reports, which reads with a zero timeout up to 512 times, now gets nothing back until the next poll is due, instead of making a burst of polls.

Waits use a Windows high-resolution waitable timer (`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`, Windows 10 1803+), falling back to a normal timer and then `Sleep`, and never last less than 50 µs, so a slow call can't turn the loop into a spin. **There is no busy-waiting and no change to process priority.** The reader thread runs one step above normal priority (`THREAD_PRIORITY_ABOVE_NORMAL`), as the device manager does for every controller's reader thread; the GameSir's isn't raised further.

*Settings › Devices › GameSir controllers (XInput) › Polling*:

| Mode | Requested interval | When |
|---|---|---|
| **Automatic** (default) | 0.125 ms while the controller is in use, 1 ms after 2 s without any change | Fastest when it matters, little CPU when idle |
| Standard | 1 ms | Lowest CPU use |
| High Performance | 0.5 ms | |
| Maximum | 0.125 ms | Always |

The requested interval is a request. Windows timers usually wake no more often than about every 0.5 ms, sometimes later, so **the achieved rate is far below 8,000 Hz in every mode** and depends on the PC. The *Performance* page shows what is achieved, from NEXUS's own measurements every half second:

| Shown | Meaning |
|---|---|
| Measured polling rate | XInput reads per second |
| Time between polls | Median, 99th percentile and maximum spacing of reads |
| Timer lateness | How much later than requested each wait ended |
| XInputGetState call | Time per XInput call |
| Input changes seen | Reads whose input differed from the previous read: move a stick fast to see the highest rate the controller and its driver deliver to XInput |
| XInput packet number | How fast Windows' packet counter moved (whether it counts every USB report or only changes is driver-specific: compare it with *Input changes seen*) |
| Polls that missed packets | Reads where the packet number moved by more than one since the previous read: changes NEXUS didn't see individually |
| Reader CPU | CPU time of the polling thread, % of one core |

**The 8 kHz rating is the controller's USB report rate. NEXUS does not claim, and cannot deliver, 8,000 Hz end to end.** What reaches the game is limited by Windows' Xbox driver and XInput, NEXUS's polling (above), the virtual controller driver, and how often the game reads its controller (often once per frame). NEXUS does not measure game latency.

### Measured without hardware

| Measurement | Result | Where |
|---|---|---|
| NEXUS's own cost per poll (scripted XInput, no Windows call) | ~90 ns median, ~170 ns p99 | Linux container, release build: `cargo test --release -p nexus-engine xinput_benchmark -- --ignored --nocapture` |
| Parsing one XInput report | ~50 ns median | same |
| Whole engine handler per report (processing, macros, virtual output call to a test backend) | ~0.75 µs median | same |
| Heap allocations per poll and per report, steady state | 0 (tested at the 8 kHz worst case, statistics publishing included) | `hotpath_tests::xinput` (always runs) |
| Polls per second and reader CPU, before and after per-interval pacing (stand-in API whose state changes on every call, at a real 8 kHz, or never; `SleepPacer`; Linux, 4 cores) | Before: 3.7 million polls/s and 99 % CPU in every mode when the state changed on every call; Standard 1,887/s with 8 kHz input and 1,242/s idle. After: never above one poll per interval (Standard 898/s at 2.3 % CPU; Maximum 5,284/s at 7.9 %, limited by Linux sleep granularity), with the same number of changes seen per second as before | `cargo test --release -p nexus-xinput --test polling_load -- --ignored --nocapture --test-threads=1` |
| Real XInput call cost, achieved polling rate per mode, timer lateness, CPU on Windows | Stand-in on GitHub's Windows 11 ARM64 machine, before pacing (run 48821734426): XInput call ~10–20 µs median; rates were set by the test changing the input before every read, not by the mode. After pacing: **not measured on Windows yet** | Stand-in test (below) and GS12–GS14 |

## Configuration

- Polling mode: *Settings › Devices*, saved in NEXUS's settings (`xinput_polling_mode`), applied at once to connected controllers and at every start.
- Profiles: *Profiles › Use for › A GameSir G7 Pro 8K* switches to that profile when only GameSir controllers are connected.
- Everything else (mapping, curves, macros, output) is per profile, as for any controller. The default radial stick dead zone rounds the square corners of the GameSir's stick range; for exact pass-through choose an axial dead zone of 0.

## Code

| Part | Where |
|---|---|
| XInput calls (dynamic load of xinput1_4.dll, `XInputGetStateEx` ordinal 100, `XInputGetCapabilitiesEx` ordinal 108, battery, USB device list), timer pacer | `crates/xinput/src/windows.rs` |
| XInput calls as a trait, scripted implementation for tests | `crates/xinput/src/api.rs` |
| Polling loop, change detection, keep-alive, identity recheck | `crates/xinput/src/connection.rs` |
| Polling modes and scheduler | `crates/xinput/src/polling.rs` |
| Measurements (allocation-free histograms) | `crates/xinput/src/stats.rs` |
| Virtual-slot exclusion, slot overview | `crates/xinput/src/exclusion.rs` |
| Slot enumeration and identification | `crates/xinput/src/backend.rs`, `crates/xinput/src/driver.rs` |
| 20-byte report and conversion to the shared controller state | `crates/xinput/src/report.rs` |
| HID + XInput backends together | `CompositeBackend` in `crates/device-manager/src/backend.rs` |
| Engine wiring (virtual slots, status, polling mode) | `crates/engine/src/lib.rs` |
| App | `apps/desktop/src/components/XInputPanels.tsx`, `apps/desktop/src/lib/xinput.ts` |

Nothing in the shared engine assumes a PlayStation controller for the GameSir: it is a separate driver with its own report format (`ReportFormat::XInput`) feeding the shared `ControllerState`.

## Tests

- `cargo test -p nexus-xinput`: report encoding (every button, all trigger steps, axis extremes and round trip), d-pad, polling modes and scheduler, statistics, slot classification, exclusion, identity changes, errors, disconnect, keep-alive, and pacing on a fake clock: one poll per interval with the input changing on every poll and with an 8 kHz controller in every mode, no poll burst from zero-timeout reads, an overdue poll made at once, idle keep-alives without extra polls, mode changes applied on the next poll, no wait shorter than 50 µs.
- `cargo test -p nexus-engine xinput_tests`: a scripted GameSir through the whole engine into a recording virtual Xbox 360 controller: recognition, exact pass-through of every control and edge value, neutral frame on disconnect, reconnect without restart, never reading NEXUS's own virtual controller (identity and slot layers), a slot taken by NEXUS's own controller while open, a wrong ViGEmBus player index that names the GameSir's slot (one GameSir, two GameSirs, disconnect and reconnect, the Output Check), two GameSirs, macros, remapping, a DualSense beside a GameSir, statistics.
- `cargo test -p nexus-engine hotpath_tests::xinput`: no heap allocation per poll and per report.
- Frontend: `npm test` (`gamesir.test.ts`, `xinput.test.ts` and additions to existing tests).
- **Stand-in on real Windows** (`crates/xinput/tests/vigem_stand_in.rs`, ignored): ViGEmBus creates a virtual Xbox 360 controller that reports vendor 3537, and NEXUS's real XInput backend reads it. It checks the undocumented identity call, exact values through the real `XInputGetState`, the polling rate, timer lateness, call cost and CPU per mode, that an 045E:028E pad is never listed, and that ViGEmBus's player index never blocks the stand-in, whether it is right or names the stand-in's slot. It prints whether ViGEmBus's index matched the XInput slot but doesn't require it. It runs in the manual *XInput loopback check* workflow on a throwaway GitHub Windows machine (it installs ViGEmBus there, never on your PC), or locally where ViGEmBus is already installed:

  ```bash
  cargo test --release -p nexus-xinput --test vigem_stand_in -- --ignored --nocapture --test-threads=1
  ```

  It says nothing about the real controller's IDs, report rate or dongle.
- **Player index record on real Windows** (`crates/xinput/tests/vigem_player_index.rs`, ignored, same workflow): up to four virtual pads with distinct USB IDs, plugged in different orders, one unplugged and plugged back in. For each pad it prints its XInput slot (found by identity, not plug order) and ViGEmBus's index at 0, 0.5 and 2 s (`PLAYER-INDEX` lines, with a summary), and checks that NEXUS lists the stand-in under every reported index:

  ```bash
  cargo test --release -p nexus-xinput --test vigem_player_index -- --ignored --nocapture --test-threads=1
  ```

### Virtual controller delivery on GitHub's test machines (open)

The loopback workflow (`.github/workflows/xinput-loopback.yml`, Windows 11 ARM64) sends known sequences of 64 states through ViGEmBus and reads each back with `XInputGetState` (`vigem_delivery_check.rs`, `vigem_identity_compare.rs`). Most checks deliver every state. Some runs lose a few states, or stop delivering for seconds, and then recover. What the evidence shows so far:

- **Not caused by the GameSir path.** Delivery degrades with a plain 045E:028E pad as well as with the 3537:1022 stand-in, in either order, and in `xinput_loopback.rs`, which runs no NEXUS XInput input polling at all (runs 48846491763, 48851481897, 49835865878).
- **Not caused by Windows setting up a new device.** Earlier episodes all began 0–110 s after Windows' first-time setup of a new virtual pad ID (Kernel-PnP event 430), so a warm-up now creates every ID once and waits until Windows has set up nothing for 2 minutes (`vigem_warmup.rs`). With it, run 49835865878 attempt 1 (16 December 2026) still had two episodes and no first-time setup after the warm-up: the loopback test's pad showed no update for over 2 s, and right after a 3537:1022 pad was plugged in 2 of 64 states never arrived. Attempt 2, same commit, delivered everything.
- **Side by side on GitHub's machines (delivery soak, run 49842767981, 16 December 2026).** The same warm-up, then 25 rounds of each of two ViGEmBus-only checks per machine, no NEXUS input code: a fresh 045E:028E pad read back through `XInputGetState` (`vigem_delivery_check.rs`), and NEXUS's own output path as a virtual DualShock 4 read back through Windows HID (`ds4_hid_loopback.rs`).

  | Machine | XInput rounds (64 states each) | HID rounds (DualShock 4) |
  |---|---|---|
  | Windows 11 ARM64 (Cobalt 200) | 24 healthy, 1 partial: 2 of 1,600 states never arrived (round 8, 851 ms to send) | 25 of 25 passed |
  | Windows Server 2025 x64 | not measurable: no Xbox 360 controller driver (xusb22), so the virtual pad never started (WinError 483) | 25 of 25 passed |
  | Windows Server 2022 x64 | not measured: ViGEmBus's installer failed (exit code 1603) | not measured |

- **What that settles, and what it doesn't.**
  - *Seen only on ARM64 so far, but not shown to be ARM64-specific.* GitHub offers no Windows 11 x64 machine, and its x64 Server machines have no Xbox 360 controller driver, so the XInput path can't be compared on x64 there.
  - *In the ViGEmBus → Xbox 360 driver → XInput path, not in NEXUS's code.* It happens in a check that only plugs a ViGEmBus pad and calls `XInputGetState`. Which part of that path (ViGEmBus, Windows' Xbox 360 driver or XInput on ARM64, or the shared virtual machine) is not known.
  - *ViGEmBus itself delivered every HID state.* 50 of 50 HID rounds passed, on both ARM64 and x64.
  - *Environmental on this evidence, not proven.* Nothing points at NEXUS, and the same commit passes and fails. It has not been seen or tested on a user's PC; if it happens there, a game would miss or hold a state for a moment.
  - No production change was made for it.
- **What would settle it:** the same XInput rounds on a Windows 11 x64 PC with ViGEmBus already installed. That can only be done on a real PC, not on GitHub's machines.

The loopback workflow therefore fails from time to time without a code change; its delivery verdict and setup-event steps show which case a failure is. To repeat the side-by-side comparison, run the same workflow with mode `delivery-soak`.

## When the controller arrives

Run these on the Windows 11 PC, in order, and fill in the GameSir section of [`tests/hardware-verification.md`](../tests/hardware-verification.md#gamesir-g7-pro-8k-december-2026-needs-windows-and-the-controller).

1. Update the GameSir firmware with GameSir's own app if it asks, then close GameSir's app (and Steam) so nothing else is remapping.
2. Plug the controller in **by cable**, in XInput (PC/Xbox) mode. Within a second or two the Dashboard should say **GameSir G7 Pro 8K**.
3. *Settings › Devices › GameSir controllers (XInput)*: note the slot's line (vendor:product, description). If it says *Another controller …* instead, write down the IDs shown: the controller isn't using vendor 3537 and support needs that ID. If the controller doesn't appear at all, run `joy.cpl` (Win + R) and note what Windows lists.
4. *Live Viewer › Test*: run every step. *Live Viewer › Live*: check sticks rest at 0 and reach every edge, triggers 0–100 %.
5. *Virtual Controller*: turn Xbox 360 output on; `joy.cpl` should list the virtual controller too. Press each button and check it once in `joy.cpl`'s virtual controller. Note whether games see two controllers (double input).
6. *Performance*: with the stick moving continuously, note *Measured polling rate*, *Time between polls*, *Input changes seen*, *XInput packet number*, *Reader CPU*, for each polling mode (*Settings › Devices*). Then leave the controller untouched for 5 s in Automatic and note the CPU again.
7. Unplug the cable while holding A and while a macro plays; plug it back in. Then repeat 2–7 with the **2.4 GHz dongle**, starting with [the dongle's ID](#the-dongles-id-gs2-gs3) below.
8. *Settings › HID devices › Copy diagnostics report*, save it, and attach it to the results.

### The dongle's ID (GS2, GS3)

The dongle's USB IDs aren't published, and NEXUS doesn't assume them. Record them from Windows itself, so the result doesn't depend on what NEXUS makes of them. Everything here only reads; it changes no setting.

1. Unplug the cable. In NEXUS, turn the virtual output **off** (Virtual Controller page) and leave NEXUS open. NEXUS's own virtual pad is a USB device with Microsoft's Xbox 360 ID (045E:028E); with it gone it can't be mistaken for the dongle.
2. In PowerShell (no administrator rights needed), list the USB devices before the dongle:

   ```powershell
   Get-PnpDevice -PresentOnly | Where-Object InstanceId -like 'USB\VID_*' | Select-Object -ExpandProperty InstanceId | Sort-Object | Set-Content "$env:TEMP\usb-before.txt"
   ```

3. Plug in the dongle, turn the controller on in 2.4 GHz (XInput/PC) mode, wait 10 s, and list them again and compare:

   ```powershell
   Get-PnpDevice -PresentOnly | Where-Object InstanceId -like 'USB\VID_*' | Select-Object -ExpandProperty InstanceId | Sort-Object | Set-Content "$env:TEMP\usb-after.txt"
   Compare-Object (Get-Content "$env:TEMP\usb-before.txt") (Get-Content "$env:TEMP\usb-after.txt")
   ```

   Lines marked `=>` are what the dongle added (`USB\VID_xxxx&PID_yyyy…`). Write them all down.
4. In NEXUS (output still off), *Settings › Devices › GameSir controllers (XInput)* shows what XInput itself reports for the dongle's slot:
   - **3537:xxxx, read**: NEXUS supports the dongle as is. Continue with GS2 and steps 2–7.
   - ***Another controller*, 045E:028E or another non-3537 ID (not read)**: the dongle presents itself as a different controller. NEXUS deliberately doesn't read it: with Microsoft's Xbox 360 ID it can't be told apart from a ViGEmBus virtual pad by its ID alone. Report the IDs from steps 3 and 4; supporting it needs a change in NEXUS.
   - **Nothing in any slot**: note what `joy.cpl` lists.
5. A HidHide entry made for the cable doesn't cover the dongle: Windows lists the dongle as another device.
