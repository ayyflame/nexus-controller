// One place that turns the engine's virtual-controller status into the words
// shown on the Dashboard and the Virtual Controller page.

import type { OutputStatus, VirtualOutputKind } from "../types/engine";

export interface OutputSummary {
  tone: "ok" | "warn" | "neutral";
  /** Short state, e.g. "Xbox 360 connected". */
  text: string;
  /** One more line of explanation, when useful. */
  detail: string | null;
}

const KIND: Record<VirtualOutputKind, string> = { disabled: "Off", xbox360: "Xbox 360", dualShock4: "DualShock 4" };

/** Why the player slot is unknown when ViGEmBus reported a slot that XInput shows another controller in. */
export function slotConflictText(reported: number): string {
  return `Player slot unknown: Windows' Xbox driver reported player ${reported + 1} for NEXUS's controller, but XInput shows a different controller ` +
    "there, so that report is wrong. NEXUS keeps working. To see which player games get, check in a game or in Windows' Game Controllers settings.";
}

export function outputSummary(o: {
  /** The connected controller's output status; null when no controller is connected. */
  output: OutputStatus | null;
  requested: VirtualOutputKind;
  /** The experimental-output switch; null while unknown. */
  consent: boolean | null;
  driverReady: boolean;
  /** DeviceSnapshot.outputSlotConflict: a reported player slot that XInput contradicts. */
  slotConflict?: number | null;
}): OutputSummary {
  const out = o.output;
  if (out?.active && o.slotConflict != null) {
    return { tone: "ok", text: `${KIND[out.active]} connected`, detail: slotConflictText(o.slotConflict) };
  }
  if (out?.active) {
    const slot = out.playerIndex ?? null;
    if (slot === null) return { tone: "ok", text: `${KIND[out.active]} connected`, detail: null };
    if (slot === 0) return { tone: "ok", text: `${KIND[out.active]} connected`, detail: "Games see it as player 1." };
    return {
      tone: "warn",
      text: `${KIND[out.active]} connected as player ${slot + 1}`,
      detail: `Another Xbox-type controller holds player ${slot === 1 ? "1" : `1–${slot}`}. Games that only listen to player 1 won't react to NEXUS: unplug the other controller, then turn this output off and on again.`,
    };
  }
  if (o.consent === false) return { tone: "neutral", text: "Off", detail: null };
  if (o.requested === "disabled") return { tone: "neutral", text: "Turned off", detail: null };
  if (out?.retrying) {
    return { tone: "warn", text: "Reconnecting…", detail: "The virtual controller stopped working. NEXUS is creating it again by itself." };
  }
  if (!out) return { tone: "neutral", text: "Waiting for your controller (USB)", detail: null };
  if (!o.driverReady) return { tone: "neutral", text: "Waiting for ViGEmBus", detail: null };
  return { tone: "neutral", text: "Not connected", detail: null };
}
