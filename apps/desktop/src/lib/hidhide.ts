// Optional HidHide guidance (Virtual Controller page). NEXUS never
// installs HidHide or changes its settings; it only explains the setup.

export const HIDHIDE_RELEASES = "https://github.com/nefarius/HidHide/releases";

export type DriverPresence = "installed" | "notInstalled" | "unknown";

export type DoubleInputAdvice =
  /** Virtual output is off: double input can't happen. */
  | "notNeeded"
  /** Output on, HidHide not installed: games may see two controllers. */
  | "suggestHidHide"
  /** HidHide installed and output working: remind how to keep NEXUS allowed. */
  | "hidHideInstalled"
  /** HidHide installed but NEXUS sees no controller: NEXUS may be hidden too. */
  | "checkApplicationsList";

export function doubleInputAdvice(opts: {
  hidhide: DriverPresence | undefined;
  outputActive: boolean;
  controllerConnected: boolean;
}): DoubleInputAdvice {
  if (opts.hidhide === "installed" && !opts.controllerConnected) return "checkApplicationsList";
  if (!opts.outputActive) return opts.hidhide === "installed" ? "hidHideInstalled" : "notNeeded";
  return opts.hidhide === "installed" ? "hidHideInstalled" : "suggestHidHide";
}

// ---- GameSir (XInput) ------------------------------------------------------
// Ticking a GameSir in HidHide's app hides only its HID entry; games that read
// XInput open its USB XInput interface instead. HidHide's documentation gives
// the workaround: hide that USB node too, with its command-line tool
// (https://docs.nefarius.at/projects/HidHide/CLI-Usage/). On one PC (owner
// report, 14 Dec 2026, cable) this hid the GameSir from Steam, Windows and a
// browser while NEXUS kept reading it; it hasn't been checked in a game.
// NEXUS only shows these commands; it never runs them.

/** Where current HidHide installers put the command-line tool (older ones used an `x64` subfolder). */
export const HIDHIDE_CLI = String.raw`$env:ProgramFiles\Nefarius Software Solutions\HidHide\HidHideCLI.exe`;

/** Read-only: lists the GameSir's device entries (its USB XInput interface and its HID entry). */
export const GAMESIR_FIND_COMMAND =
  "Get-PnpDevice -PresentOnly | Where-Object InstanceId -like '*VID_3537*' | Format-Table -AutoSize InstanceId, FriendlyName, Class";

/** Placeholders the user replaces with the paths the find command printed. */
export const GAMESIR_XINPUT_PLACEHOLDER = String.raw`<USB\VID_3537&PID_…&MI_00\… path>`;
export const GAMESIR_HID_PLACEHOLDER = String.raw`<HID\VID_3537&PID_…&IG_00\… path>`;

const quote = (s: string) => `"${s.replace(/"/g, "")}"`;

/**
 * The PowerShell command that allows NEXUS, hides the GameSir's two entries
 * and turns hiding on. `exePath` is NEXUS's own program path when known.
 */
export function gameSirHideCommand(exePath: string | null | undefined): string {
  const app = exePath && exePath.trim() ? exePath.trim() : "<NEXUS program path>";
  return `& ${quote(HIDHIDE_CLI)} --app-reg ${quote(app)} --dev-hide ${quote(GAMESIR_XINPUT_PLACEHOLDER)} --dev-hide ${quote(GAMESIR_HID_PLACEHOLDER)} --cloak-on`;
}

/** Turns hiding off for every device (the app's "Enable device hiding" box does the same). */
export const HIDHIDE_CLOAK_OFF_COMMAND = `& ${quote(HIDHIDE_CLI)} --cloak-off`;
