// The sidebar's always-visible virtual controller line. Pure, tested.

import type { DeviceSnapshot, EngineStatus } from "../types/engine";
import { slotConflictText } from "./outputStatus.ts";

export interface OutputLine { label: string; tone: "ok" | "warn" | "error" | "idle"; tip: string }

/** `engine`: the connection to the controller engine (no status yet means starting, or no engine at all). */
export function outputLine(status: EngineStatus | null, device: DeviceSnapshot | null,
  engine: "loading" | "ready" | "unavailable" | "error" = "ready"): OutputLine {
  // Named after the chosen output type; Xbox until the engine says otherwise.
  const ds4 = status?.requestedOutput === "dualShock4";
  const name = ds4 ? "DS4 output" : "Xbox output";
  if (engine === "unavailable") return { label: `${name}: unavailable`, tone: "idle", tip: "The controller engine runs only in the NEXUS desktop app." };
  if (engine === "error") return { label: `${name}: unknown`, tone: "error", tip: "Could not reach the controller engine." };
  if (!status) return { label: `${name}: starting…`, tone: "idle", tip: "Connecting to the controller engine." };
  if (status.requestedOutput === "disabled") {
    return { label: `${name}: off`, tone: "idle", tip: "Games don't see NEXUS. Turn it on on the Virtual Controller page." };
  }
  if (status.outputBackendStatus.state !== "ready") {
    return { label: `${name}: no driver`, tone: "error", tip: "ViGEmBus isn't available. See the Dashboard checklist." };
  }
  const out = device?.output;
  if (!device) return { label: `${name}: waiting`, tone: "idle", tip: "Connect a DualSense or DualShock 4 by USB." };
  if (out?.active && device.outputSlotConflict != null) {
    return { label: `${name}: on`, tone: "ok", tip: `Games see NEXUS as an Xbox 360 controller. ${slotConflictText(device.outputSlotConflict)}` };
  }
  if (out?.active) {
    const p = out.playerIndex;
    if (p != null && p > 0) return { label: `${name}: player ${p + 1}`, tone: "warn", tip: "Another controller holds player 1; many games only listen to player 1." };
    return { label: `${name}: on`, tone: "ok", tip: out.active === "dualShock4" ? "Games with PlayStation controller support see NEXUS as a DualShock 4." : "Games see NEXUS as an Xbox 360 controller." };
  }
  if (out?.retrying) return { label: `${name}: reconnecting`, tone: "warn", tip: "The virtual controller stopped working; NEXUS is creating it again." };
  return { label: `${name}: not connected`, tone: "error", tip: out?.lastError ?? "See the Dashboard checklist." };
}
