// GameSir G7 Pro 8K (read through XInput): what the UI offers for it.
import { test } from "node:test";
import assert from "node:assert/strict";
import { controlsFor } from "./diagDetected.ts";
import { stepsFor } from "./diagTest.ts";
import { calloutsFor, CALLOUTS, shortName } from "./mappingView.ts";
import { modelFor } from "./controller3d.ts";
import { modelLabel, formatLabel } from "./format.ts";
import { CONTROLLER_FAMILIES, controllerTypesFor, EMPTY_META, familyLabel } from "./profileManager.ts";

test("the GameSir has a name, a report format and a profile choice", () => {
  assert.equal(modelLabel.gameSirG7Pro8K, "GameSir G7 Pro 8K");
  assert.match(formatLabel.xInput, /XInput/);
  assert.deepEqual(CONTROLLER_FAMILIES, ["dualSense", "dualShock4", "gameSir"]);
  assert.equal(familyLabel.gameSir, "GameSir");
  assert.deepEqual(controllerTypesFor({ ...EMPTY_META, controllers: { dualSense: null, dualShock4: null, gameSir: 4 } }, 4), ["gameSir"]);
  assert.deepEqual(controllerTypesFor({ ...EMPTY_META, controllers: { dualSense: 4, dualShock4: null } }, 4), ["dualSense"], "older builds: no gameSir key");
});

test("detected controls: Xbox names, nothing the GameSir doesn't have", () => {
  const c = controlsFor("gameSirG7Pro8K");
  const ids = c.map((x) => x.id);
  for (const missing of ["touchpad", "touchMove", "mute"]) assert.ok(!ids.includes(missing as never), missing);
  const label = Object.fromEntries(c.map((x) => [x.id, x.label]));
  assert.equal(label.south, "A");
  assert.equal(label.north, "Y");
  assert.equal(label.select, "View");
  assert.equal(label.start, "Menu");
  assert.equal(label.leftTrigger, "LT");
  assert.equal(label.lstickMove, "Left stick");
  assert.equal(controlsFor("dualSense").length, c.length + 3, "the DualSense list is unchanged");
});

test("guided test: every step can pass on a GameSir (no touchpad or mute step)", () => {
  const steps = stepsFor("gameSirG7Pro8K");
  assert.deepEqual(steps.map((s) => s.id), ["face", "dpad", "bumpers", "triggers", "clicks", "lstick", "rstick", "system"]);
  assert.deepEqual(steps[0]!.checks.map((c) => c.label), ["A", "B", "X", "Y"]);
  assert.match(steps[7]!.hint, /Game Bar/);
  assert.equal(stepsFor("dualSense").length, 10, "DualSense unchanged");
});

test("mapping cards: Xbox names, no touchpad or mute card; the picture is the Xbox-layout one", () => {
  const c = calloutsFor("xboxLayout", true);
  assert.ok(!c.top.includes("touchpad") && !c.bottom.includes("mute"));
  assert.deepEqual(c.bottom, ["home"]);
  assert.equal(shortName("south", "xboxLayout", true), "A");
  assert.equal(shortName("select", "xboxLayout", true), "View");
  assert.equal(shortName("south", "dualSense"), "Cross", "PlayStation names unchanged");
  assert.equal(calloutsFor("dualSense"), CALLOUTS);
  assert.equal(modelFor("xInput", null, "dualShock4"), "xboxLayout");
  assert.equal(modelFor(null, "gameSirG7Pro8K", "dualShock4"), "xboxLayout");
});
