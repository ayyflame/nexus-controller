import { test } from "node:test";
import assert from "node:assert/strict";
import { readinessSteps, readyToPlay, VIGEMBUS_RELEASES, type ReadinessInput } from "./readiness.ts";
import type { DeviceSnapshot, EngineStatus } from "../types/engine";

function status(p: Partial<EngineStatus> = {}): EngineStatus {
  return {
    requestedOutput: "xbox360", outputBackendStatus: { state: "ready", version: null }, enumerationError: null,
    drivers: { vigembus: "installed", hidhide: "notInstalled" }, devices: [], ...p,
  } as unknown as EngineStatus;
}
function device(p: Record<string, unknown> = {}): DeviceSnapshot {
  return {
    device: { connection: "usb" },
    output: { requested: "xbox360", active: "xbox360", playerIndex: 0, retrying: false, lastError: null },
    ...p,
  } as unknown as DeviceSnapshot;
}
const all = (p: Partial<ReadinessInput> = {}): ReadinessInput => ({ status: status(), device: device(), phase: "live", consent: true, ...p });
const step = (i: ReadinessInput, id: string) => readinessSteps(i).find((s) => s.id === id)!;

test("everything in place is ready to play; the optional step never blocks", () => {
  const steps = readinessSteps(all());
  assert.deepEqual(steps.map((s) => s.state), ["done", "done", "done", "done", "optional"]);
  assert.equal(readyToPlay(steps), true);
});

test("no controller: plug in by USB, with what to try if it doesn't appear", () => {
  const s = step(all({ device: null }), "controller");
  assert.equal(s.state, "todo");
  assert.match(s.detail, /data cable/);
  assert.match(s.detail, /Steam, DS4Windows/);
  assert.equal(readyToPlay(readinessSteps(all({ device: null }))), false);
  assert.equal(step(all({ device: null }), "games").state, "waiting", "later steps wait for earlier ones");
});

test("a controller that stopped sending input says how to recover", () => {
  const s = step(all({ phase: "stale" }), "controller");
  assert.equal(s.state, "problem");
  assert.match(s.detail, /another USB port/);
  assert.match(s.detail, /nothing stays pressed/);
  assert.equal(step(all({ phase: "awaiting" }), "controller").state, "waiting");
  assert.equal(step(all({ device: device({ device: { connection: "bluetooth" } }) }), "controller").state, "problem");
});

test("ViGEmBus missing points to the official page; installed but unusable says restart", () => {
  const missing = step(all({ status: status({ outputBackendStatus: { state: "unavailable", reason: "not installed" }, drivers: { vigembus: "notInstalled", hidhide: "unknown" } }) }), "driver");
  assert.equal(missing.state, "todo");
  assert.deepEqual(missing.action, { label: "Get ViGEmBus", url: VIGEMBUS_RELEASES });
  assert.match(missing.detail, /never installs drivers/);
  const broken = step(all({ status: status({ outputBackendStatus: { state: "unavailable", reason: "Windows error 5." } }) }), "driver");
  assert.equal(broken.state, "problem");
  assert.match(broken.detail, /Windows error 5\. Restart Windows/);
});

test("virtual output off is a to-do with a shortcut to turn it on", () => {
  const s = step(all({ consent: false }), "output");
  assert.equal(s.state, "todo");
  assert.deepEqual(s.action, { label: "Open Virtual Controller", page: "virtual-controller" });
  assert.equal(step(all({ status: status({ requestedOutput: "disabled" }) }), "output").state, "todo");
  assert.equal(step(all({ consent: null }), "output").state, "waiting");
});

test("games: wrong player slot, recreating after a driver error, or a last error, each with advice", () => {
  const slot = step(all({ device: device({ output: { active: "xbox360", playerIndex: 1, retrying: false, lastError: null } }) }), "games");
  assert.equal(slot.state, "problem");
  assert.match(slot.detail, /player 2/);
  assert.match(slot.detail, /Unplug the other controller/);
  const retry = step(all({ device: device({ output: { active: null, playerIndex: null, retrying: true, lastError: "x" } }) }), "games");
  assert.match(retry.detail, /creating it again by itself/);
  const err = step(all({ device: device({ output: { active: null, playerIndex: null, retrying: false, lastError: "Out of slots" } }) }), "games");
  assert.match(err.detail, /Out of slots/);
  assert.equal(step(all(), "games").action && "page" in step(all(), "games").action! ? "ok" : "no", "ok", "done links to Output Check");
});

test("double input: HidHide installed reminds about the allow list, otherwise optional advice", () => {
  assert.equal(step(all({ status: status({ drivers: { vigembus: "installed", hidhide: "installed" } }) }), "doubleInput").state, "done");
  assert.equal(step(all(), "doubleInput").state, "optional");
});

test("the controller step names the connected model", () => {
  const ds4 = device({ device: { connection: "usb", model: "dualShock4" } });
  assert.equal(step(all({ device: ds4 }), "controller").title, "DualShock 4 connected by USB");
  assert.equal(step(all({ device: ds4 }), "controller").state, "done");
  const ds = device({ device: { connection: "usb", model: "dualSense" } });
  assert.equal(step(all({ device: ds }), "controller").title, "DualSense connected by USB");
  const none = step(all({ device: null }), "controller");
  assert.equal(none.title, "Controller connected by USB");
  assert.match(none.detail ?? "", /DualShock 4/);
});

test("DualShock 4 output counts as turned on, and games-step advice fits a DualShock 4", () => {
  const ds4 = all({
    status: status({ requestedOutput: "dualShock4" }),
    device: device({ output: { requested: "dualShock4", active: "dualShock4", playerIndex: null, retrying: false, lastError: null } }),
  });
  const out = step(ds4, "output");
  assert.equal(out.state, "done");
  assert.equal(out.detail, "On (DualShock 4).");
  const games = step(ds4, "games");
  assert.equal(games.state, "done");
  assert.match(games.detail, /Wireless Controller/);
  assert.doesNotMatch(games.detail, /player 1|Output Check/, "no XInput slot or read-back for a DualShock 4");
  assert.equal(readyToPlay(readinessSteps(ds4)), true);
  // Chosen, but refused for this controller: a problem with the reason.
  const refused = all({
    status: status({ requestedOutput: "dualShock4" }),
    device: device({ output: { requested: "dualShock4", active: null, playerIndex: null, retrying: false, lastError: "Use Xbox 360 output for this controller." } }),
  });
  assert.equal(step(refused, "games").state, "problem");
  assert.match(step(refused, "games").detail, /Use Xbox 360 output/);
});

test("games: a contradicted player slot is not called player 1 and does not block", () => {
  const s = step(all({ device: device({ output: { active: "xbox360", playerIndex: null, retrying: false, lastError: null }, outputSlotConflict: 0 }) }), "games");
  assert.equal(s.state, "done");
  assert.match(s.detail, /Player slot unknown/);
  assert.doesNotMatch(s.detail, /as player 1/);
});

test("double input with a GameSir: Steam or HidHide's command-line tool, never PlayStation advice, not claimed for games", () => {
  const gs = device({ device: { connection: "usb", model: "gameSirG7Pro8K" } });
  const off = step(all({ device: gs }), "doubleInput");
  assert.equal(off.state, "optional");
  assert.match(off.detail, /Steam to ignore the GameSir/);
  assert.doesNotMatch(off.detail, /PlayStation/);
  const on = step(all({ device: gs, status: status({ drivers: { vigembus: "installed", hidhide: "installed" } }) }), "doubleInput");
  assert.equal(on.state, "done");
  assert.match(on.detail, /Applications list/);
  assert.match(on.detail, /isn't enough: its XInput entry has to be hidden with HidHide's command-line tool/);
  assert.match(on.detail, /not yet checked in a game/);
  // A DualSense keeps the original wording.
  assert.equal(step(all({ status: status({ drivers: { vigembus: "installed", hidhide: "installed" } }) }), "doubleInput").detail,
    "HidHide is installed. Make sure NEXUS is on its Applications list.");
  assert.match(step(all(), "doubleInput").detail, /PlayStation controller support/);
});
