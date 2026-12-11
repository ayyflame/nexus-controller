import { test } from "node:test";
import assert from "node:assert/strict";
import { INDEX_CONFLICT_NOTE, POLLING_MODES, inSlotMask, pollingModeLabel, pollingRows, slotText } from "./xinput.ts";
import type { XInputPollDiagnostics } from "../types/engine";

const spread = (p50Us: number) => ({ meanUs: p50Us, p50Us, p99Us: p50Us * 2, maxUs: p50Us * 4 });

const diag = (over: Partial<XInputPollDiagnostics> = {}): XInputPollDiagnostics => ({
  slot: 0, mode: "automatic", targetIntervalUs: 125, automaticActive: true, windowMs: 500,
  pollsPerSecond: 1873.4, pollInterval: spread(530), xinputCall: spread(20), timerLate: spread(30),
  changesPerSecond: 990, packetAdvancePerSecond: 1000, reportsPerSecond: 1001,
  totalPolls: 10_000, totalChanges: 5_000, pollsSkippingPackets: 3, unmappedButtonBits: 0, callErrors: 0,
  threadCpuPercent: 1.25, guideSupported: true,
  identity: { vendorId: 0x3537, productId: 0x1022, revision: 0x0100 }, battery: { kind: "wired", level: "full" },
  ...over,
});

test("the four polling modes, Automatic first", () => {
  assert.deepEqual(POLLING_MODES.map((m) => m.value), ["automatic", "standard", "highPerformance", "maximum"]);
  assert.equal(pollingModeLabel("highPerformance"), "High Performance");
  assert.match(POLLING_MODES[3]!.tip, /rarely/, "Maximum promises nothing it can't keep");
});

test("slots are described without inventing anything", () => {
  assert.equal(slotText({ kind: "empty" }).text, "Empty");
  assert.match(slotText({ kind: "nexusVirtual" }).text, /never read/);
  assert.match(slotText({ kind: "nexusVirtual" }).text, /reported as NEXUS's own/, "not claimed as certain");
  assert.equal(slotText({ kind: "notSupported", vendorId: 0x045e, productId: 0x028e }).text, "Another controller, 045E:028E (not read)");
  const used = slotText({ kind: "used", vendorId: 0x3537, productId: 0x1022, description: null, physical: false });
  assert.equal(used.tone, "good");
  assert.match(used.text, /^GameSir controller, 3537:1022 \(not seen/);
  assert.equal(slotText({ kind: "error", code: 5 }).tone, "warn");
});

test("measurements read as rates and times", () => {
  const rows = Object.fromEntries(pollingRows(diag()).map((r) => [r.label, r.value]));
  assert.equal(rows["Polling mode"], "Automatic · in use (fastest)");
  assert.equal(rows["Measured polling rate"], "1.87 kHz");
  assert.equal(rows["Requested interval"], "125 µs");
  assert.equal(rows["Time between polls"], "median 530 µs · 99% ≤ 1.06 ms · max 2.12 ms");
  assert.equal(rows["Reader CPU"], "1.3% of one core");
  assert.equal(rows["USB identity"], "3537:1022 rev 0100");
  assert.equal(rows["Battery (XInput)"], "Wired");
  assert.equal(rows["Unknown button bits"], undefined);
});

test("missing measurements are said, not guessed", () => {
  const rows = Object.fromEntries(pollingRows(diag({ threadCpuPercent: null, guideSupported: false, identity: null, battery: null, unmappedButtonBits: 0x0800, mode: "standard" })).map((r) => [r.label, r.value]));
  assert.equal(rows["Reader CPU"], "Not reported");
  assert.match(rows["Home (Xbox) button"]!, /Not readable/);
  assert.equal(rows["USB identity"], undefined);
  assert.equal(rows["Unknown button bits"], "0x0800");
  assert.equal(rows["Polling mode"], "Standard");
});

test("slot masks: one bit per player slot, four slots", () => {
  assert.equal(inSlotMask(0b0001, 0), true);
  assert.equal(inSlotMask(0b0001, 1), false);
  assert.equal(inSlotMask(0b1010, 1), true);
  assert.equal(inSlotMask(0b1010, 3), true);
  assert.equal(inSlotMask(0xff, 4), false);
  assert.equal(inSlotMask(0xff, -1), false);
  assert.match(INDEX_CONFLICT_NOTE, /A GameSir here is still read/);
});
