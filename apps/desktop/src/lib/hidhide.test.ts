import { test } from "node:test";
import assert from "node:assert/strict";
import { doubleInputAdvice } from "./hidhide.ts";

test("double-input advice", () => {
  assert.equal(doubleInputAdvice({ hidhide: "notInstalled", outputActive: false, controllerConnected: true }), "notNeeded");
  assert.equal(doubleInputAdvice({ hidhide: "notInstalled", outputActive: true, controllerConnected: true }), "suggestHidHide");
  assert.equal(doubleInputAdvice({ hidhide: "installed", outputActive: true, controllerConnected: true }), "hidHideInstalled");
  // HidHide may be hiding the DualSense from NEXUS itself.
  assert.equal(doubleInputAdvice({ hidhide: "installed", outputActive: false, controllerConnected: false }), "checkApplicationsList");
  assert.equal(doubleInputAdvice({ hidhide: "unknown", outputActive: false, controllerConnected: false }), "notNeeded");
});

test("GameSir HidHide commands: read-only find, then allow NEXUS, hide both entries, cloak on", async () => {
  const { gameSirHideCommand, GAMESIR_FIND_COMMAND, HIDHIDE_CLOAK_OFF_COMMAND } = await import("./hidhide.ts");
  assert.match(GAMESIR_FIND_COMMAND, /^Get-PnpDevice -PresentOnly \| Where-Object InstanceId -like '\*VID_3537\*'/);
  assert.doesNotMatch(GAMESIR_FIND_COMMAND, /HidHideCLI|--dev-hide/, "finding the entries changes nothing");
  const exe = String.raw`C:\Program Files\NEXUS\nexus-desktop.exe`;
  const cmd = gameSirHideCommand(exe);
  assert.equal(cmd,
    String.raw`& "$env:ProgramFiles\Nefarius Software Solutions\HidHide\HidHideCLI.exe" --app-reg "C:\Program Files\NEXUS\nexus-desktop.exe" `
    + String.raw`--dev-hide "<USB\VID_3537&PID_…&MI_00\… path>" --dev-hide "<HID\VID_3537&PID_…&IG_00\… path>" --cloak-on`);
  // NEXUS's own virtual controller (045E:028E) is never in it.
  assert.doesNotMatch(cmd, /045E|028E/i);
  assert.match(gameSirHideCommand(null), /--app-reg "<NEXUS program path>"/);
  assert.match(gameSirHideCommand("  "), /--app-reg "<NEXUS program path>"/);
  assert.equal(HIDHIDE_CLOAK_OFF_COMMAND, String.raw`& "$env:ProgramFiles\Nefarius Software Solutions\HidHide\HidHideCLI.exe" --cloak-off`);
});
