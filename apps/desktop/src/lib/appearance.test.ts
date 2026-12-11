import { test } from "node:test";
import assert from "node:assert/strict";
import { DEFAULT_APPEARANCE, parseAppearance, parseHex, skinOf } from "./appearance.ts";
import { MIDNIGHT_BLACK } from "./dualsenseModel.ts";

test("colours are validated", () => {
  assert.deepEqual(parseHex("#1B1c21"), [27, 28, 33]);
  for (const bad of ["1b1c21", "#1b1c2", "#1b1c2g", "red", "", null, 5, "#1b1c21ff"]) assert.equal(parseHex(bad), null, String(bad));
});

test("presets map to finishes; custom uses its colours", () => {
  assert.equal(skinOf({ ...DEFAULT_APPEARANCE, preset: "white" }), null, "white: textures as painted");
  assert.deepEqual(skinOf(DEFAULT_APPEARANCE), MIDNIGHT_BLACK);
  assert.deepEqual(skinOf({ preset: "custom", body: "#c01020", print: "#f0f0f0" }), { plate: [192, 16, 32], print: [240, 240, 240] });
  // A broken custom colour never draws garbage: it falls back per colour.
  assert.deepEqual(skinOf({ preset: "custom", body: "nope", print: "#000000" }), { plate: MIDNIGHT_BLACK.plate, print: [0, 0, 0] });
});

test("saved appearance: restored, validated, and the old white/black choice carried over", () => {
  assert.deepEqual(parseAppearance(null), DEFAULT_APPEARANCE, "nothing saved: Midnight Black, as before");
  assert.deepEqual(parseAppearance(null, "white").preset, "white", "an old White choice is kept");
  assert.deepEqual(parseAppearance(null, "black"), DEFAULT_APPEARANCE);
  const saved = JSON.stringify({ preset: "custom", body: "#C01020", print: "#F0F0F0" });
  assert.deepEqual(parseAppearance(saved), { preset: "custom", body: "#c01020", print: "#f0f0f0" });
  assert.deepEqual(parseAppearance("{not json", "white").preset, "white", "unreadable: legacy or default");
  assert.deepEqual(parseAppearance(JSON.stringify({ preset: "rainbow", body: "x", print: 3 })), DEFAULT_APPEARANCE, "invalid fields: defaults");
  assert.deepEqual(parseAppearance(JSON.stringify({ preset: "white", body: "#ffffff" })).body, "#ffffff", "custom colours kept while another preset is chosen");
});
