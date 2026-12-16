# Avoiding double input with HidHide (optional)

When NEXUS's virtual Xbox 360 controller is on, Windows still shows your physical DualSense too. Games with PlayStation support, and Steam Input, may react to **both**, so one press counts twice. A **GameSir G7 Pro 8K** is itself an Xbox-type (XInput) controller, so with it every XInput game can see both: see [GameSir](#gamesir-g7-pro-8k-xinput) below, because the usual steps don't hide it.

**HidHide** is a free, optional driver by Nefarius, the developer of ViGEmBus. It can hide the DualSense from every program except the ones you allow, such as NEXUS.

- NEXUS **never installs HidHide and never changes its settings.** You set it up once in HidHide's own app.
- HidHide is **not required**. Without it, NEXUS works normally. If you see double input, turn off PlayStation controller support in the game or in Steam instead.
- NEXUS itself never needs administrator rights. Only HidHide's installer asks for them.

The same steps are shown in NEXUS: **Virtual Controller › Avoid double input (optional)**. That page also shows NEXUS's exact program path with a **Copy** button.

## 1. Install (once)

1. Open the official release page: <https://github.com/nefarius/HidHide/releases>. Only the GitHub repository and the nefarius.at sites are official.
2. Download the latest `HidHide_…_x64.exe` and run it. Approve the Windows administrator prompt.
3. Restart Windows if the installer asks.
4. In NEXUS, click **Check drivers again** on the Virtual Controller page. HidHide should show as **Installed**. NEXUS can only see that HidHide is installed, not whether your controller is hidden: check that in HidHide's own app.

## 2. Configure: keep NEXUS allowed, hide the DualSense from games

1. Start **HidHide Configuration Client** from the Start menu.
2. **Applications** tab: click **+** and select the NEXUS program. Copy the path from NEXUS (Virtual Controller page → *NEXUS program path*).
   - Add **only NEXUS**. Do not add Steam or games, or they would see the DualSense again.
3. **Devices** tab: tick **DualSense Wireless Controller**. The *Gaming devices only* filter helps you find it.
   - Do **not** tick the Xbox 360 controller: that is NEXUS's output, which games should see.
   - With **DualShock 4 output**, NEXUS's virtual controller is listed as **Wireless Controller**, the same name as a physical DualShock 4. Do **not** tick it, or games see no controller. To tell them apart, unplug your controller: the entry that disappears is yours.
4. Tick **Enable device hiding**.
5. Check the result:
   - NEXUS still shows the DualSense as connected.
   - `joy.cpl` (Win + R) lists only **Controller (XBOX 360 For Windows)** (with DualShock 4 output: only NEXUS's **Wireless Controller**).
   - A gamepad tester or Steam shows one controller.

## GameSir G7 Pro 8K (XInput)

**Ticking the GameSir in HidHide's Devices tab is not enough.** The app lists its HID entry (`HID\VID_3537&PID_…&IG_00\…`). Hiding that stops HID and DirectInput programs, but games that read XInput open the controller's USB XInput interface instead and still see it. HidHide's own documentation calls this a known limitation and describes the workaround: hide the USB node too, with HidHide's command-line tool ([CLI usage](https://docs.nefarius.at/projects/HidHide/CLI-Usage/)).

**What has been checked (one PC, owner-reported, 14 December 2026, cable, HidHide 1.5.230).** The GameSir's XInput interface `USB\VID_3537&PID_1034&MI_00\…` was hidden with the command-line tool, its HID entry was hidden as well (check A found both refused), and NEXUS was on the allowed list:

| Check | Result |
|---|---|
| A. A program not on the allowed list | Sees no XInput slot; opening the controller's XUSB and HID devices is refused (Windows error 5), before and after a replug |
| B. NEXUS | Keeps reading every input (87 s run) |
| C. What games can see | Only NEXUS's virtual controller (045E:028E); 10 taps of A gave exactly 10 presses |
| D. Steam and Windows | Steam's controller log lists only 045E:028E; Windows Settings shows one Xbox 360 Controller |
| Browser Gamepad API | One pad; 10 of 10 A presses and 5 of 5 D-pad down presses |
| Unplug and replug with NEXUS running | NEXUS read the controller again; it stayed hidden |
| **E. A real game** | **Not checked yet** (every game on that PC uses anti-cheat). Until it is, this is not a confirmed fix for games |

**If you want to try the same** (your choice; NEXUS never changes HidHide). The steps only read until step 3.

1. Close **HidHide Configuration Client** (the command-line tool can't run while it is open). No administrator prompt is needed.
2. Find the GameSir's entries, with the GameSir plugged in:

   ```powershell
   Get-PnpDevice -PresentOnly | Where-Object InstanceId -like '*VID_3537*' | Format-Table -AutoSize InstanceId, FriendlyName, Class
   ```

   Note the full path that starts `USB\VID_3537&PID_…&MI_00\` (the XInput interface) and the one that starts `HID\VID_3537&PID_…&IG_00\`. HidHide's own `--dev-gaming` command lists them too.
3. Allow NEXUS, hide both entries and turn hiding on (replace the parts in `<…>` with the full paths and the NEXUS program path from the Virtual Controller page):

   ```powershell
   $cli = "$env:ProgramFiles\Nefarius Software Solutions\HidHide\HidHideCLI.exe"
   & $cli --app-reg "<NEXUS program path>" --dev-hide "<USB\VID_3537&PID_…&MI_00\… path>" --dev-hide "<HID\VID_3537&PID_…&IG_00\… path>" --cloak-on
   ```

   Older HidHide versions put the tool in an `x64` subfolder.
4. Unplug the GameSir and plug it back in (HidHide applies the change when the device starts).
5. Check: NEXUS still shows the GameSir with live input; `joy.cpl`, Steam and a gamepad tester show only NEXUS's Xbox 360 controller; one press counts once.

**Never hide NEXUS's own controller** (`045E:028E`, entries like `HID\VID_045E&PID_028E&IG_00\…` or `USB\VID_045E&PID_028E\…`): that is the one games should see.

**Undo:** `& $cli --dev-unhide "<path>"` for each hidden path, or `& $cli --cloak-off` (or untick **Enable device hiding** in the app) to show everything again; then replug the GameSir.

**Good to know with the GameSir hidden:**
- Games see **no controller** while NEXUS isn't running. Turn hiding off to play without NEXUS.
- The path may belong to **this USB port**: on another port Windows may list the GameSir under a new path that isn't hidden. Check again after moving it.
- The **2.4 GHz dongle** is a separate device with its own paths; it isn't covered by the cable's entries.
- HidHide allows NEXUS **by file path**: if NEXUS is installed somewhere else, allow it again.
- Some anti-cheat systems refuse virtual controllers or filter drivers. Whether a given game accepts NEXUS's controller is separate from this.

## Things to know

- **While hiding is on, games see no controller when NEXUS is closed.** Untick **Enable device hiding** when you want to play without NEXUS.
- **A different USB port** may make Windows show the DualSense as a new device. If games see it again, tick it again in the Devices tab.
- **NEXUS updates** install to the same folder, so the Applications entry keeps working. If the program path ever changes, add NEXUS again.
- HidHide is a kernel filter driver published and signed by Nefarius. Its developer says there is currently little capacity for further development. Like ViGEmBus, it is third-party software that you can remove at any time.

## Undo and recovery

| Problem | Fix |
|---|---|
| Games should see the DualSense again | HidHide Configuration Client → untick **Enable device hiding** |
| NEXUS no longer finds the DualSense after setting up HidHide | NEXUS is missing from the **Applications** list, or its path changed. Add it again, or untick Enable device hiding. NEXUS shows a hint on the Virtual Controller page when HidHide is installed and no controller is found. |
| Remove HidHide completely | Windows Settings › Apps › Installed apps › **HidHide** › Uninstall; restart if asked. All devices are visible again; NEXUS keeps working. |

## Licence

HidHide is MIT-licensed (© Nefarius Software Solutions e.U.). ViGEmBus is BSD-3-Clause. NEXUS does not redistribute either. Download them from the official release pages.
