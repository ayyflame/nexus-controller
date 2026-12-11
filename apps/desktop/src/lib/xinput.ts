// XInput input (GameSir G7 Pro 8K): polling-mode choices and how the
// engine's XInput measurements read in words. Pure, so it is unit-tested;
// every number shown comes from the engine (crates/xinput stats.rs).

import type { XInputPollDiagnostics, XInputPollingMode, XInputSlotUse } from "../types/engine";

export const POLLING_MODES: Array<{ value: XInputPollingMode; label: string; tip: string }> = [
  { value: "automatic", label: "Automatic",
    tip: "As fast as Maximum while the controller is in use; every 1 ms after 2 s without input, to save CPU. Recommended" },
  { value: "standard", label: "Standard", tip: "Every 1 ms requested, always. Lowest CPU use" },
  { value: "highPerformance", label: "High Performance", tip: "Every 0.5 ms requested, always" },
  { value: "maximum", label: "Maximum",
    tip: "Every 0.125 ms requested. Windows timers rarely wake this often: check the measured rate, and the CPU use" },
];

export const pollingModeLabel = (m: XInputPollingMode): string =>
  POLLING_MODES.find((o) => o.value === m)?.label ?? m;

/** NEXUS has no GameSir picture; this says how to read the one shown. */
export const GAMESIR_PICTURE_NOTE =
  "NEXUS has no GameSir picture, so the GameSir is shown on the DualSense picture: Cross is A, Circle B, Square X, Triangle Y, " +
  "Create View, Options Menu and PS Home. The GameSir has no touchpad or Mute button.";

/** What XInput doesn't carry, so NEXUS can't read it on a GameSir. */
export const GAMESIR_UNREADABLE =
  "Back buttons, M and other GameSir extras aren't visible through XInput, so NEXUS can't read or map them. Buttons you assign to " +
  "them on the controller itself work as the button they send.";

/** Note for a slot where the virtual-controller report and XInput disagree. */
export const INDEX_CONFLICT_NOTE =
  "Windows' Xbox driver reported NEXUS's virtual controller in this slot, but XInput identifies a different controller here, so NEXUS " +
  "ignores the report. A GameSir here is still read; any other controller is left alone as usual.";

/** Whether slot `slot` is in `mask` (one bit per slot). */
export const inSlotMask = (mask: number, slot: number) => slot >= 0 && slot < 4 && (mask & (1 << slot)) !== 0;

const hex4 = (n: number) => n.toString(16).toUpperCase().padStart(4, "0");

/** One XInput slot (player 1–4) in words. */
export function slotText(use: XInputSlotUse): { text: string; tone: "good" | "neutral" | "warn" } {
  switch (use.kind) {
    case "empty": return { text: "Empty", tone: "neutral" };
    // XInput can't tell NEXUS's virtual controller from a physical Xbox 360 pad (both 045E:028E): say what is known.
    case "nexusVirtual": return { text: "Xbox 360 controller, reported as NEXUS's own virtual controller (never read)", tone: "neutral" };
    case "unidentified": return { text: "A controller Windows didn't identify (not read)", tone: "warn" };
    case "notSupported": return { text: `Another controller, ${hex4(use.vendorId)}:${hex4(use.productId)} (not read)`, tone: "neutral" };
    case "used": return {
      text: `${use.description ?? "GameSir controller"}, ${hex4(use.vendorId)}:${hex4(use.productId)}${use.physical ? "" : " (not seen in Windows' USB devices)"}`,
      tone: "good",
    };
    case "error": return { text: `Windows reported error ${use.code}`, tone: "warn" };
  }
}

const hz = (v: number) => (v >= 1000 ? `${(v / 1000).toFixed(2)} kHz` : `${Math.round(v)} Hz`);
const us = (v: number) => (v >= 1000 ? `${(v / 1000).toFixed(2)} ms` : `${Math.round(v)} µs`);

/** The measurements as label/value rows, in the order shown. */
export function pollingRows(d: XInputPollDiagnostics): Array<{ label: string; value: string; tip?: string }> {
  const rows: Array<{ label: string; value: string; tip?: string }> = [
    { label: "Polling mode", value: `${pollingModeLabel(d.mode)}${d.mode === "automatic" ? (d.automaticActive ? " · in use (fastest)" : " · idle (1 ms)") : ""}` },
    { label: "Requested interval", value: us(d.targetIntervalUs) },
    { label: "Measured polling rate", value: hz(d.pollsPerSecond),
      tip: "How often NEXUS actually read the controller in the last half second. Limited by Windows timers, not by the controller" },
    { label: "Time between polls", value: `median ${us(d.pollInterval.p50Us)} · 99% ≤ ${us(d.pollInterval.p99Us)} · max ${us(d.pollInterval.maxUs)}` },
    { label: "Timer lateness", value: `median ${us(d.timerLate.p50Us)} · 99% ≤ ${us(d.timerLate.p99Us)}` },
    { label: "XInputGetState call", value: `median ${us(d.xinputCall.p50Us)} · 99% ≤ ${us(d.xinputCall.p99Us)} · max ${us(d.xinputCall.maxUs)}` },
    { label: "Input changes seen", value: `${hz(d.changesPerSecond)}`,
      tip: "Polls whose input differed from the previous poll. Moving a stick shows the highest rate the controller and its driver deliver to XInput" },
    { label: "XInput packet number", value: `${hz(d.packetAdvancePerSecond)}`,
      tip: "How fast Windows' packet counter moved. Whether it counts every USB report or only changes depends on the driver" },
    { label: "Reports to the engine", value: hz(d.reportsPerSecond), tip: "Changes, plus a repeat every 4 ms so a silent controller is noticed" },
    { label: "Polls that missed packets", value: String(d.pollsSkippingPackets),
      tip: "Polls where the packet number moved by more than one since the previous poll (since connecting)" },
    { label: "Reader CPU", value: d.threadCpuPercent === null ? "Not reported" : `${d.threadCpuPercent.toFixed(1)}% of one core` },
    { label: "Failed XInput calls", value: String(d.callErrors) },
    { label: "Home (Xbox) button", value: d.guideSupported ? "Readable" : "Not readable on this PC (XInputGetStateEx missing)" },
  ];
  if (d.identity) rows.push({ label: "USB identity", value: `${hex4(d.identity.vendorId)}:${hex4(d.identity.productId)} rev ${hex4(d.identity.revision)}` });
  if (d.battery) rows.push({ label: "Battery (XInput)", value: d.battery.kind === "wired" ? "Wired" : `${d.battery.kind} · ${d.battery.level}` });
  if (d.unmappedButtonBits) rows.push({ label: "Unknown button bits", value: `0x${hex4(d.unmappedButtonBits)}`,
    tip: "XInput reported a button bit NEXUS has no meaning for. Please report it" });
  return rows;
}
