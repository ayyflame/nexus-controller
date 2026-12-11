import { test } from "node:test";
import assert from "node:assert/strict";
import { outputLine } from "./sidebarStatus.ts";
import type { DeviceSnapshot, EngineStatus } from "../types/engine";

const status = (p: Partial<EngineStatus> = {}) =>
  ({ requestedOutput: "xbox360", outputBackendStatus: { state: "ready", version: null }, ...p }) as unknown as EngineStatus;
const device = (output: Record<string, unknown>) => ({ output }) as unknown as DeviceSnapshot;

test("the sidebar says whether games get NEXUS's output, and why not", () => {
  assert.equal(outputLine(null, null).tone, "idle");
  assert.equal(outputLine(null, null, "loading").label, "Xbox output: starting…", "no status yet: starting");
  assert.equal(outputLine(null, null, "unavailable").label, "Xbox output: unavailable", "no engine (browser preview), not a bare ellipsis");
  assert.equal(outputLine(null, null, "error").tone, "error");
  assert.equal(outputLine(status({ requestedOutput: "disabled" }), null).label, "Xbox output: off");
  assert.equal(outputLine(status({ outputBackendStatus: { state: "unavailable", reason: "x" } }), null).tone, "error");
  assert.equal(outputLine(status(), null).label, "Xbox output: waiting");
  assert.deepEqual(
    [outputLine(status(), device({ active: "xbox360", playerIndex: 0 })).label, outputLine(status(), device({ active: "xbox360", playerIndex: 0 })).tone],
    ["Xbox output: on", "ok"],
  );
  assert.equal(outputLine(status(), device({ active: "xbox360", playerIndex: 1 })).label, "Xbox output: player 2");
  assert.equal(outputLine(status(), device({ active: null, retrying: true })).label, "Xbox output: reconnecting");
  const failed = outputLine(status(), device({ active: null, retrying: false, lastError: "No free slot" }));
  assert.equal(failed.tone, "error");
  assert.equal(failed.tip, "No free slot");
});

test("with DualShock 4 output the sidebar names it, and the tip says who sees it", () => {
  const ds4 = status({ requestedOutput: "dualShock4" });
  const on = outputLine(ds4, device({ active: "dualShock4", playerIndex: null }));
  assert.deepEqual([on.label, on.tone], ["DS4 output: on", "ok"]);
  assert.match(on.tip, /PlayStation controller support/);
  assert.equal(outputLine(ds4, null).label, "DS4 output: waiting");
  const refused = outputLine(ds4, device({ active: null, retrying: false, lastError: "Use Xbox 360 output for this controller." }));
  assert.deepEqual([refused.label, refused.tone, refused.tip], ["DS4 output: not connected", "error", "Use Xbox 360 output for this controller."]);
});

test("a contradicted player slot: the sidebar says on, never a player number", () => {
  const d = { output: { active: "xbox360", playerIndex: null }, outputSlotConflict: 0 } as unknown as DeviceSnapshot;
  const l = outputLine(status(), d);
  assert.deepEqual([l.label, l.tone], ["Xbox output: on", "ok"]);
  assert.match(l.tip, /Player slot unknown/);
});
