# Windows validation procedure (Phase 6)

Everything in Phases 3–6 was built and tested in a Linux container. This page is the order in which to check it on a real Windows 11 PC. Results go into [`hardware-verification.md`](hardware-verification.md): the row IDs are given at each step.

Nothing here installs, removes, starts or stops a driver. ViGEmBus and HidHide are installed by you, from their official release pages, if you choose to ([`docs/windows-setup.md`](../docs/windows-setup.md), [`docs/hidhide-setup.md`](../docs/hidhide-setup.md)).

Commands are for **PowerShell**, run from the repository folder unless a step says otherwise. Save each command's output (`… 2>&1 | Tee-Object <file>.txt`), because those files are the evidence.

## 0. What you need

| For | Needed |
|---|---|
| Sections 1–4 (software) | Windows 11 x64, Git for Windows, Rust via rustup with the MSVC toolchain (CI uses 1.100.0), Visual Studio 2022 Build Tools with *Desktop development with C++* (MSVC + Windows SDK), Node 22.18 or newer (CI uses 22.23.5; `npm test` cannot start on Node 20), WebView2 (part of Windows 11) |
| Section 4 | ViGEmBus 1.22 installed (no controller needed) |
| Sections 5–9 | A DualSense on USB; a first-revision DualShock 4 (054C:05C4) for the DS4 rows; HidHide only for section 8 |

`powershell -ExecutionPolicy Bypass -File scripts\check-env.ps1` (after step 1) checks the software list read-only and says what is missing.

## 1. Put the Phase 3–6 work on the PC (row X17)

The work is not committed: it is in `nexus-phase3-6.patch`, which recreates every changed and new file on top of `bcd1645`. Clone with LF line endings so the patch applies exactly:

```powershell
git clone --config core.autocrlf=false --config core.eol=lf https://github.com/ayyflame/nexus-controller.git nexus-phase6
cd nexus-phase6
git checkout feature/core-expansion
git log -1 --format=%h          # must print bcd1645
git apply --check ..\nexus-phase3-6.patch
git apply ..\nexus-phase3-6.patch
git status --short              # the Phase 3–6 files, nothing else
```

If `git apply --check` reports an error, stop and send its output. Don't use `--reject` or edit files by hand.

## 2. Native MSVC build and tests (rows X1, X2, X6)

From a normal PowerShell window (rustup's MSVC toolchain finds the Build Tools itself):

```powershell
cargo fmt --all -- --check                                   2>&1 | Tee-Object fmt.txt
cargo clippy --workspace --all-targets --locked -- -D warnings 2>&1 | Tee-Object clippy.txt
cargo test --workspace --locked                              2>&1 | Tee-Object cargo-test.txt
cd apps\desktop
npm ci
npm run typecheck                                            2>&1 | Tee-Object ..\..\typecheck.txt
npm test                                                     2>&1 | Tee-Object ..\..\npm-test.txt
npx tauri build --debug                                      2>&1 | Tee-Object ..\..\tauri-debug.txt
npx tauri build                                              2>&1 | Tee-Object ..\..\tauri-release.txt
cd ..\..
```

Expected: no format differences, no clippy warnings, every test passes (two Windows-only tests are ignored by design), and the release build produces `target\release\bundle\nsis\*.exe` and `target\release\bundle\msi\*.msi`. The installers are **unsigned development builds**: Windows SmartScreen will warn. Do not share them.

## 3. Windows-only checks without ViGEmBus (row M1)

```powershell
cargo test --release -p nexus-device-manager --lib short_read_wait_precision -- --ignored --nocapture 2>&1 | Tee-Object m1.txt
cargo test --release --locked -p nexus-device-manager scheduling_probe -- --ignored --nocapture       2>&1 | Tee-Object scheduling.txt
```

M1 expected: the high-resolution wait ends well under 1 ms late for a 2 ms wait, and the plain wait several ms late.

## 4. Windows checks with ViGEmBus, no controller (rows WD1, WD2, M2)

Close NEXUS first, and any other program that creates virtual controllers.

```powershell
sc.exe query ViGEmBus                                        # read-only: STATE should be RUNNING
cargo test -p nexus-virtual-controller --test ds4_hid_loopback -- --ignored --nocapture --test-threads=1 2>&1 | Tee-Object wd1.txt
cargo test --release -p nexus-engine --test macro_timing macro_timing_windows -- --ignored --nocapture --test-threads=1 2>&1 | Tee-Object m2-windows.txt
```

- **WD1:** one 054C:05C4 device appears, is classified *virtual*, every control reads back, and it disappears. While it runs, Device Manager › Human Interface Devices or `joy.cpl` shows a *Wireless Controller* (WD2).
- **M2:** this is the real Windows macro-timing measurement. A virtual DualShock 4 stands in for the controller at 250 Hz and NEXUS's own Windows reader reads it. Each line prints median, p95, p99, max and *missed(>4ms)*. The scenarios are: presses of 20/30/50/100/250/500/1000 ms; waits of 0/10/20/50/100/250/500 ms; Play Once; Toggle; two overlapping macros; Stop All; unplug; profile switch; output off; and shutdown, each in the middle of a press. Compare with the simulation table in [`docs/phase-6-engineering.md`](../docs/phase-6-engineering.md#3-macro-timing). If a physical DualShock 4 is plugged in, it is left alone.

## 5. The app, without a controller (rows A1, X12, WI4, WI6–WI11)

Install `target\release\bundle\nsis\NEXUS_*_x64-setup.exe` (per user, no administrator rights), then:

1. Start NEXUS from the Start menu with **no controller**. The window renders (not blank), and the Dashboard says no controller. Task Manager shows one NEXUS process tree.
2. Visit every page: Dashboard, Profiles, Virtual Controller, Macro Library, Macro Editor, Settings, Live Viewer. Settings › General › Controller appearance: Midnight Black, White, Custom (body and lettering), Restore default. The 3D DualSense follows each change (A1). Look for blank or black 3D views, missing textures, flicker or wrong scaling.
3. Quit from the tray, start again five times. Each start is quick, the last appearance choice is kept, and no second copy appears (WI8).
4. Settings › **Copy diagnostics report**: save it as `diagnostics-no-controller.txt`.

## 6. DualSense input and Xbox 360 output (rows 1–21, V-rows, W-rows for DS4)

Order: plug the DualSense in **after** NEXUS is running (row 2), then close and start NEXUS with it plugged in (row 3). Then:

1. Live Viewer: every button, the D-pad, both sticks (centre and edges), both triggers (rest = 0), stick clicks, touchpad click, PS. Performance page: about 250 reports/s, no parse errors.
2. Virtual Controller: turn on **Xbox 360**. `joy.cpl` shows one *Controller (Xbox 360 For Windows)*; check every control in Properties (V-rows).
3. Switch to **DualShock 4** (W1–W7), then back, then Off. At most one virtual controller exists at a time, and nothing stays pressed.
4. Unplug and re-plug the DualSense three times with output on (row 10, W7).

## 7. Macros on hardware (rows M3, M4, X10, X11, X18)

A Repeat While Held macro (Cross 20 ms, wait 20 ms) on R3: hold it in a gamepad tester (M3). Watch Task Manager for a minute (M4). Then:
- Pull the USB cable mid-macro (X10).
- Start DS4Windows or similar *before* NEXUS (X11, optional).
- Put the PC to sleep while holding the trigger (X18). Do this one last.

## 8. HidHide and duplicate input (rows D1–D10, W8)

Run D1–D3 *before* installing HidHide; they record the duplicate-input problem. After installing it and hiding only the DualSense (NEXUS allowed, its virtual controllers **not** hidden): one press counts once in a gamepad tester and in Steam, with both Xbox and DS4 output. Unplug and re-plug: the DualSense stays hidden from games, and NEXUS still reads it.

## 9. Profiles, physical DS4, lifecycle (rows P1–P3, X13–X16, W10)

Per-type profiles with a DualShock 4 (P1–P3, X13, X14). The physical first-revision DS4 next to the virtual DS4 (W10). Sleep and resume (X15). Optionally, a ViGEmBus restart (X16).

## 10. What to send back

The `.txt` files from sections 2–4, both diagnostics reports, and the filled-in rows of `hardware-verification.md` (Actual + Status, date, and the line "patch applied on bcd1645").
