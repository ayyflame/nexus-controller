import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { classifyIn, findIslands, frameIn, type V3 } from "./dualsenseModel.ts";
import { XBOX_LAYOUT_MODEL_CREDIT, XBOX_LAYOUT_PARTS, XBOX_LAYOUT_SPEC } from "./xboxLayoutModel.ts";
import { modelFor } from "./controller3d.ts";
import type { MacroButton } from "../types/engine";

/** Reads the shipped GLB without three.js (tightly packed vertex data, as the prep script writes it). */
function loadGlb() {
  const buf = readFileSync(new URL("../assets/models/xbox-layout.glb", import.meta.url));
  assert.equal(buf.toString("ascii", 0, 4), "glTF");
  const jsonLen = buf.readUInt32LE(12);
  const json = JSON.parse(buf.toString("utf8", 20, 20 + jsonLen));
  const bin = buf.subarray(20 + jsonLen + 8);
  const read = (i: number): Float32Array | Uint32Array => {
    const a = json.accessors[i], bv = json.bufferViews[a.bufferView];
    assert.equal(bv.byteStride, undefined, "no interleaved data");
    const n = ({ SCALAR: 1, VEC2: 2, VEC3: 3, VEC4: 4 } as Record<string, number>)[a.type]!;
    const at = bin.byteOffset + (bv.byteOffset ?? 0) + (a.byteOffset ?? 0);
    const raw = bin.buffer.slice(at, at + a.count * n * (a.componentType === 5123 ? 2 : 4));
    if (a.componentType === 5126) return new Float32Array(raw);
    return a.componentType === 5125 ? new Uint32Array(raw) : Uint32Array.from(new Uint16Array(raw));
  };
  return { json, read, size: buf.length };
}

function primitives() {
  const { json, read } = loadGlb();
  return json.nodes.map((n: { mesh: number; matrix?: unknown; translation?: unknown; rotation?: unknown; scale?: unknown }) => {
    assert.ok(!n.matrix && !n.translation && !n.rotation && !n.scale, "node transforms are baked in");
    const p = json.meshes[n.mesh].primitives[0];
    return { material: json.materials[p.material].name as string, pos: read(p.attributes.POSITION) as Float32Array, index: read(p.indices) as Uint32Array };
  }) as Array<{ material: string; pos: Float32Array; index: Uint32Array }>;
}

test("the model file is Rusfort's credited CC BY 4.0 Xbox Elite Controller, with NEXUS's changes noted", () => {
  const { json, size } = loadGlb();
  assert.equal(json.asset.extras.title, XBOX_LAYOUT_MODEL_CREDIT.title);
  assert.match(json.asset.extras.author, /^Rusfort/);
  assert.match(json.asset.extras.license, /^CC-BY-4\.0/);
  assert.equal(json.asset.extras.source, XBOX_LAYOUT_MODEL_CREDIT.source);
  assert.match(json.asset.extras.changes, /logo and wordmark removed/);
  assert.match(json.asset.generator, /prepare-xbox-layout-model\.py/);
  // The Home button's Xbox logo was the glow texture: none is left.
  for (const m of json.materials) assert.equal(m.emissiveTexture, undefined, `${m.name} has no glow texture`);
  assert.ok(size < 8e6, `${(size / 1e6).toFixed(2)} MB`);
});

test("it is in the shared frame like the DualSense", () => {
  const lo = [Infinity, Infinity, Infinity], hi = [-Infinity, -Infinity, -Infinity];
  for (const p of primitives()) for (let v = 0; v < p.pos.length / 3; v++) for (let d = 0; d < 3; d++) {
    lo[d] = Math.min(lo[d]!, p.pos[3 * v + d]!);
    hi[d] = Math.max(hi[d]!, p.pos[3 * v + d]!);
  }
  // 2 units wide and centred, as the camera and lighting expect.
  assert.ok(Math.abs(hi[0]! - lo[0]! - 2) < 0.001, `width ${hi[0]! - lo[0]!}`);
  for (let d = 0; d < 3; d++) assert.ok(Math.abs(lo[d]! + hi[d]!) < 0.001, `centred on axis ${d}`);
  // Height and depth close to the DualSense's (about 1.3 and 0.82 units).
  assert.ok(hi[1]! - lo[1]! > 1.2 && hi[1]! - lo[1]! < 1.45, `height ${hi[1]! - lo[1]!}`);
  assert.ok(hi[2]! - lo[2]! > 0.7 && hi[2]! - lo[2]! < 0.95, `depth ${hi[2]! - lo[2]!}`);
});

test("every Xbox-layout control is its own piece of the real model, exactly where expected", () => {
  const found = new Map<MacroButton, { islands: number; materials: Set<string>; min: V3; max: V3 }>();
  let fixedTriangles = 0;
  for (const p of primitives()) {
    for (const isl of findIslands(p.pos, p.index)) {
      const b = classifyIn(XBOX_LAYOUT_PARTS, p.material, isl);
      if (!b) { fixedTriangles += isl.triangles.length; continue; }
      const f = found.get(b) ?? { islands: 0, materials: new Set<string>(), min: [...isl.min] as V3, max: [...isl.max] as V3 };
      f.islands++;
      f.materials.add(p.material);
      for (let d = 0; d < 3; d++) { f.min[d] = Math.min(f.min[d]!, isl.min[d]!); f.max[d] = Math.max(f.max[d]!, isl.max[d]!); }
      found.set(b, f);
    }
  }
  assert.deepEqual([...found.keys()].sort(), Object.keys(XBOX_LAYOUT_PARTS).sort(), "all 17 controls");
  assert.ok(!found.has("touchpad") && !found.has("mute"), "no touchpad or Mute button");
  for (const [b, f] of found) {
    const face = b === "north" || b === "east" || b === "south" || b === "west";
    // A face button: glass cap, inner piece and letter. Everything else is one piece.
    assert.equal(f.islands, face ? 3 : 1, `${b} pieces`);
    if (face) assert.deepEqual([...f.materials].sort(), ["controls", "glass", "lettering"]);
  }
  // Shell (6 pieces), top frame and its small parts, back paddles, stick rings,
  // trigger stops, the two small pieces at the bottom, the piece between View and Menu.
  assert.equal(fixedTriangles, 57968 + (7904 + 1600 + 512 + 576) + 4704 + 728 + 1024 + 2048 + 1056 + 896, "the shell and other fixed parts stay fixed");

  const c = (b: MacroButton, d: 0 | 1 | 2) => (found.get(b)!.min[d] + found.get(b)!.max[d]) / 2;
  for (const [l, r] of [["leftShoulder", "rightShoulder"], ["leftTrigger", "rightTrigger"], ["select", "start"]] as const) {
    assert.ok(Math.abs(c(l, 0) + c(r, 0)) < 0.01, `${l}/${r} mirrored`);
    assert.ok(c(l, 0) < 0, `${l} on the left`);
  }
  // Xbox layout: left stick high and outside the D-pad, right stick low and inside the face buttons.
  assert.ok(c("leftStick", 1) > c("dpadUp", 1) && c("leftStick", 0) < c("dpadLeft", 0));
  assert.ok(c("rightStick", 1) < c("south", 1) && c("rightStick", 0) < c("west", 0) && c("rightStick", 0) > 0);
  // D-pad on the left, face buttons on the right, in a cross.
  assert.ok(c("dpadUp", 1) > c("dpadLeft", 1) && c("dpadLeft", 1) > c("dpadDown", 1));
  assert.ok(c("dpadLeft", 0) < c("dpadUp", 0) && c("dpadUp", 0) < c("dpadRight", 0) && c("dpadRight", 0) < 0);
  assert.ok(c("north", 1) > c("west", 1) && c("west", 1) > c("south", 1) && c("west", 0) < c("north", 0) && c("north", 0) < c("east", 0));
  // Home above View and Menu, bumpers above and in front of the triggers.
  assert.ok(Math.abs(c("home", 0)) < 0.01 && c("home", 1) > c("select", 1));
  assert.ok(c("leftShoulder", 2) > c("leftTrigger", 2) && c("leftShoulder", 1) > c("leftTrigger", 1));
  assert.ok(c("leftStick", 2) > c("home", 2), "sticks stand out of the face");
});

test("Xbox-layout pivots and drawing: sticks tilt from their base, glass stays see-through, own colours", () => {
  const stick = frameIn(XBOX_LAYOUT_SPEC, "leftStick", [-0.66, 0.15, 0.24], [-0.4, 0.41, 0.38]);
  assert.equal(stick.pivot[2], 0.24);
  assert.deepEqual(XBOX_LAYOUT_SPEC.seeThrough, ["glass"]);
  assert.equal(XBOX_LAYOUT_SPEC.finishes, false, "shown in its own colours");
});

test("a GameSir is shown on the Xbox-layout model", () => {
  assert.equal(modelFor("xInput", null, "dualSense"), "xboxLayout");
  assert.equal(modelFor(null, "gameSirG7Pro8K", "dualShock4"), "xboxLayout");
  assert.equal(modelFor("dualSenseUsb", null, "xboxLayout"), "dualSense", "the state's own controller wins");
  assert.equal(modelFor(null, null, "xboxLayout"), "xboxLayout", "stays after an unplug");
});
