# GameSir G7 Pro 8K (XInput input)

Status (December 2026): **implemented and tested with simulated and stand-in controllers only. Not yet tested with a real GameSir G7 Pro 8K.** Every claim below about the real controller is marked as unverified until the checks in [`tests/hardware-verification.md`](../tests/hardware-verification.md#gamesir-g7-pro-8k-december-2026-needs-windows-and-the-controller) are done.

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

- **Only XInput slots that identify as a GameSir are read**: USB vendor ID **0x3537**, read per slot through the undocumented `XInputGetCapabilitiesEx` (xinput1_4 ordinal 108). The vendor ID comes from a public USB log of the older G7 Pro (3537:1022). **The 8K model's product ID and its dongle's IDs are not published and not assumed**: any 3537 product is accepted. Record the real IDs with check GS3.
- A slot Windows can't identify, or any other vendor (including every standard Xbox 360 controller, 045E:028E), is **never read**.
- **Wired and 2.4 GHz:** both connect through Windows' Xbox controller driver, so both should appear as an XInput slot (unverified; GS1, GS2). **Bluetooth** uses another mode in which XInput isn't available (per GameSir's FAQ); NEXUS doesn't support it.
- **Connect and disconnect:** NEXUS listens for Windows USB device notifications and rescans every 250 ms for up to 5 s while a GameSir USB device exists without an XInput slot yet; otherwise it scans every second. Unplugging is noticed at the next poll (XInput reports "not connected"); the virtual controller goes neutral and is removed. Reconnecting needs no restart.
- **No duplicates:** each slot is one device (`xinput:slot0` … `xinput:slot3`). The same controller on a cable *and* its dongle at the same time would be two slots and so two controllers; don't do that.
- *Settings › Devices › GameSir controllers (XInput)* lists all four slots and what NEXUS does with each.

## Never reading NEXUS's own virtual controller

NEXUS's virtual Xbox 360 controller is itself an XInput controller, so reading it back would create an input feedback loop. Three independent layers prevent that:

1. **Identity:** ViGEmBus's virtual Xbox 360 controller reports 045E:028E; only 3537 is read.
2. **Known slots:** whenever a virtual Xbox 360 controller is created or changes, the engine publishes the XInput slot Windows gave it (ViGEm's user index) to the XInput backend. Those slots are never opened, whatever they report.
3. **Recheck while reading:** every poll checks layer 2 and every 250 ms the slot's identity is read again. If the slot became NEXUS's own, or now identifies as something else, the connection ends at once.

If ViGEm's user index were wrong and named the GameSir's own slot, NEXUS would stop reading the GameSir (it fails safe: no loop, but no input). Whether ViGEm's index matches the XInput slot is checked by the stand-in test below and by GS15.

## Double input in games

The GameSir is a normal Xbox controller to Windows, so **games can read it directly** as well as NEXUS's virtual controller: one press may count twice (once unprocessed, once processed), and NEXUS's virtual controller is usually player 2. *Performance* shows a finding about this.

There is no setting inside NEXUS that hides the GameSir from games. HidHide hides devices from other programs, but whether it can hide an XInput controller from games while NEXUS still reads it through XInput **has not been tested**. Don't change HidHide for this without understanding the consequences: hiding the wrong device can leave NEXUS, or every game, without a controller. This is check GS16 and stays open until tested.

## Polling

XInput has no notification for new input, so NEXUS polls: it calls `XInputGetState(Ex)` for the controller's slot, compares the result with the previous one, and passes on **every change** (no smoothing, no merging, nothing dropped between two polls that NEXUS saw). Unchanged state is repeated to the engine every 4 ms, so the engine's silent-controller fail-safe works as with a DualSense.

Waits use a Windows high-resolution waitable timer (`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`, Windows 10 1803+), falling back to a normal timer and then `Sleep`. **There is no busy-waiting and no change to process or thread priority.**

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
| Real XInput call cost, achieved polling rate per mode, timer lateness, CPU | **not measured yet** | Stand-in test on Windows (below) and GS12–GS14 |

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

- `cargo test -p nexus-xinput`: report encoding (every button, all trigger steps, axis extremes and round trip), d-pad, polling modes and scheduler, statistics, slot classification, exclusion, identity changes, errors, disconnect, keep-alive.
- `cargo test -p nexus-engine xinput_tests`: a scripted GameSir through the whole engine into a recording virtual Xbox 360 controller: recognition, exact pass-through of every control and edge value, neutral frame on disconnect, reconnect without restart, never reading NEXUS's own virtual controller (identity and slot layers), a slot that becomes NEXUS's own while open, two GameSirs, macros, remapping, a DualSense beside a GameSir, statistics.
- `cargo test -p nexus-engine hotpath_tests::xinput`: no heap allocation per poll and per report.
- Frontend: `npm test` (`gamesir.test.ts`, `xinput.test.ts` and additions to existing tests).
- **Stand-in on real Windows** (`crates/xinput/tests/vigem_stand_in.rs`, ignored): ViGEmBus creates a virtual Xbox 360 controller that reports vendor 3537, and NEXUS's real XInput backend reads it. It checks the undocumented identity call, exact values through the real `XInputGetState`, the polling rate, timer lateness, call cost and CPU per mode, that ViGEm's user index is the XInput slot, and that a slot marked as NEXUS's own is dropped. It runs in the manual *XInput loopback check* workflow on a throwaway GitHub Windows machine (it installs ViGEmBus there, never on your PC), or locally where ViGEmBus is already installed:

  ```bash
  cargo test --release -p nexus-xinput --test vigem_stand_in -- --ignored --nocapture --test-threads=1
  ```

  It says nothing about the real controller's IDs, report rate or dongle.

## When the controller arrives

Run these on the Windows 11 PC, in order, and fill in the GameSir section of [`tests/hardware-verification.md`](../tests/hardware-verification.md#gamesir-g7-pro-8k-december-2026-needs-windows-and-the-controller).

1. Update the GameSir firmware with GameSir's own app if it asks, then close GameSir's app (and Steam) so nothing else is remapping.
2. Plug the controller in **by cable**, in XInput (PC/Xbox) mode. Within a second or two the Dashboard should say **GameSir G7 Pro 8K**.
3. *Settings › Devices › GameSir controllers (XInput)*: note the slot's line (vendor:product, description). If it says *Another controller …* instead, write down the IDs shown: the controller isn't using vendor 3537 and support needs that ID. If the controller doesn't appear at all, run `joy.cpl` (Win + R) and note what Windows lists.
4. *Live Viewer › Test*: run every step. *Live Viewer › Live*: check sticks rest at 0 and reach every edge, triggers 0–100 %.
5. *Virtual Controller*: turn Xbox 360 output on; `joy.cpl` should list the virtual controller too. Press each button and check it once in `joy.cpl`'s virtual controller. Note whether games see two controllers (double input).
6. *Performance*: with the stick moving continuously, note *Measured polling rate*, *Time between polls*, *Input changes seen*, *XInput packet number*, *Reader CPU*, for each polling mode (*Settings › Devices*). Then leave the controller untouched for 5 s in Automatic and note the CPU again.
7. Unplug the cable while holding A and while a macro plays; plug it back in. Then repeat 2–7 with the **2.4 GHz dongle**.
8. *Settings › HID devices › Copy diagnostics report*, save it, and attach it to the results.
