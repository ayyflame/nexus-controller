import { test } from "node:test";
import assert from "node:assert/strict";
import { controllerName, formatLabel, modelLabel, modelWithRevision } from "./format.ts";
import { describeDeviceEvent } from "./format.ts";
import type { ConnectedDevice } from "../types/engine";

const ds4: ConnectedDevice = {
  id: "p", model: "dualShock4", connection: "usb", origin: "physical", vendorId: 0x054c, productId: 0x09cc,
  productName: "Wireless Controller", serialNumber: null, outputReportLen: 32,
} as ConnectedDevice;

test("DualSense and DualShock 4 are told apart", () => {
  assert.equal(modelLabel.dualSense, "DualSense");
  assert.equal(modelLabel.dualShock4, "DualShock 4");
  assert.notEqual(modelLabel.dualShock4, modelLabel.dualSense);
  assert.equal(formatLabel.dualShock4Usb, "DualShock 4 USB report 0x01");
});

test("the DualShock 4 revision is named from its product ID", () => {
  assert.equal(modelWithRevision("dualShock4", 0x05c4), "DualShock 4 (CUH-ZCT1)");
  assert.equal(modelWithRevision("dualShock4", 0x09cc), "DualShock 4 (CUH-ZCT2)");
  assert.equal(modelWithRevision("dualShock4", 0x1234), "DualShock 4");
  assert.equal(modelWithRevision("dualSense", 0x0ce6), "DualSense", "no revision table for the DualSense");
});

test("messages name the connected controller", () => {
  assert.equal(controllerName({ device: ds4 }), "DualShock 4");
  assert.equal(controllerName(null), "controller");
  assert.equal(describeDeviceEvent({ type: "connected", device: ds4 }), "DualShock 4 connected (USB)");
  assert.equal(describeDeviceEvent({ type: "virtualDeviceIgnored", deviceId: "v", model: "dualShock4" }), "Ignored virtual DualShock 4");
});

test("controller errors are shown in words; the engine's text stays available", async () => {
  const { deviceEventDetail } = await import("./format.ts");
  const lost = { type: "disconnected" as const, deviceId: "d", reason: { kind: "error" as const, detail: "I/O error: wait failed (Win32 error 6)" } };
  assert.equal(describeDeviceEvent(lost), "Controller lost: a USB connection problem. Try another USB port or cable; details are in Settings › Diagnostics");
  assert.equal(deviceEventDetail(lost), "I/O error: wait failed (Win32 error 6)");
  const busy = { type: "openFailed" as const, deviceId: "d", error: "access denied (another application may hold the device exclusively)", retryInMs: 1000 };
  assert.match(describeDeviceEvent(busy), /^Could not open the controller: another program is using it exclusively/);
  assert.match(describeDeviceEvent({ ...lost, reason: { kind: "error" as const, detail: "device disconnected" } }), /unplugged or lost power/);
  for (const e of [lost, busy]) assert.doesNotMatch(describeDeviceEvent(e), /Win32|I\/O error/);
  assert.equal(deviceEventDetail({ type: "connected", device: { model: "dualSense", connection: "usb" } } as never), null);
});
