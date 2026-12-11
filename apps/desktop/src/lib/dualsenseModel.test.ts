import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { BLACK_PLATE, BLACK_PRINT, FINISH_BANDS, MIDNIGHT_BLACK, SKIN_FINISH_GLSL, blackFinishPixel, classify, finishPixel, findIslands, frameOf, isDarkPlate, PARTS, skinUniformValues, type V3 } from "./dualsenseModel.ts";
import type { MacroButton } from "../types/engine";

/** Reads the shipped GLB without three.js: JSON chunk + binary chunk. */
function loadGlb() {
  const buf = readFileSync(new URL("../assets/models/dualsense.glb", import.meta.url));
  assert.equal(buf.toString("ascii", 0, 4), "glTF");
  const jsonLen = buf.readUInt32LE(12);
  const json = JSON.parse(buf.toString("utf8", 20, 20 + jsonLen));
  const bin = buf.subarray(20 + jsonLen + 8);
  const read = (i: number) => {
    const a = json.accessors[i], bv = json.bufferViews[a.bufferView];
    const n = a.count * ({ SCALAR: 1, VEC3: 3 } as Record<string, number>)[a.type]!;
    const off = bin.byteOffset + (bv.byteOffset ?? 0) + (a.byteOffset ?? 0);
    const copy = bin.buffer.slice(off, off + n * (a.componentType === 5123 ? 2 : 4));
    return a.componentType === 5126 ? new Float32Array(copy) : a.componentType === 5123 ? new Uint16Array(copy) : new Uint32Array(copy);
  };
  return { json, read };
}

test("the model file is the credited CC BY 4.0 model", () => {
  const { json } = loadGlb();
  assert.match(json.asset.extras.license, /^CC-BY-4\.0/);
  assert.match(json.asset.extras.author, /^AHarmlessPotato/);
});

test("every control is found in the real model, each exactly where expected", () => {
  const { json, read } = loadGlb();
  const found = new Map<MacroButton, { islands: number; min: V3; max: V3 }>();
  for (const mesh of json.meshes) {
    const p = mesh.primitives[0];
    const material = json.materials[p.material].name as string;
    for (const isl of findIslands(read(p.attributes.POSITION), p.indices !== undefined ? read(p.indices) : null)) {
      const b = classify(material, isl);
      if (!b) continue;
      const f = found.get(b) ?? { islands: 0, min: [...isl.min] as V3, max: [...isl.max] as V3 };
      f.islands++;
      for (let d = 0; d < 3; d++) { f.min[d] = Math.min(f.min[d]!, isl.min[d]!); f.max[d] = Math.max(f.max[d]!, isl.max[d]!); }
      found.set(b, f);
    }
  }
  assert.deepEqual([...found.keys()].sort(), Object.keys(PARTS).sort(), "all 19 controls");
  const islands = Object.fromEntries([...found].map(([b, f]) => [b, f.islands]));
  // Body + printed symbol / arrow for face buttons and D-pad, cap + base for sticks, the PS button's pieces.
  assert.deepEqual(islands, {
    dpadUp: 2, dpadRight: 2, dpadDown: 2, dpadLeft: 2, north: 2, west: 2, south: 2, east: 2,
    leftStick: 2, rightStick: 2, home: 4, mute: 1, select: 1, start: 1,
    leftShoulder: 1, rightShoulder: 1, leftTrigger: 1, rightTrigger: 1, touchpad: 1,
  });
  // Left/right pairs mirror each other; the D-pad is on the left, face buttons on the right.
  const cx = (b: MacroButton) => (found.get(b)!.min[0] + found.get(b)!.max[0]) / 2;
  for (const [l, r] of [["leftStick", "rightStick"], ["leftShoulder", "rightShoulder"], ["leftTrigger", "rightTrigger"], ["select", "start"]] as const) {
    assert.ok(Math.abs(cx(l) + cx(r)) < 0.01, `${l}/${r} mirrored`);
    assert.ok(cx(l) < 0, `${l} on the left`);
  }
  assert.ok(cx("dpadUp") < 0 && cx("north") > 0);
  // Triggers sit behind the face, bumpers in front of them.
  const cz = (b: MacroButton) => (found.get(b)!.min[2] + found.get(b)!.max[2]) / 2;
  assert.ok(cz("leftTrigger") < cz("leftShoulder"));
});

test("an island far from every control is part of the shell", () => {
  assert.equal(classify("1001", { min: [0, -0.2, 0], max: [0.01, -0.19, 0.01] }), null);
  assert.equal(classify("1002", { min: [-0.63, 0.37, 0.28], max: [-0.61, 0.38, 0.29] }), null, "wrong material");
  assert.equal(classify("1001", { min: [-0.63, 0.37, 0.28], max: [-0.61, 0.38, 0.29] }), "dpadUp");
});

test("islands: connected triangles group together, welded across seams", () => {
  // Two triangles sharing an edge through duplicated (seam) vertices, plus one apart.
  const pos = [0, 0, 0, 1, 0, 0, 0, 1, 0, /* seam copies */ 1, 0, 0, 0, 1, 0, 1, 1, 0, /* apart */ 5, 5, 5, 6, 5, 5, 5, 6, 5];
  const isl = findIslands(pos, [0, 1, 2, 3, 4, 5, 6, 7, 8]);
  assert.equal(isl.length, 2);
  const sizes = isl.map((i) => i.triangles.length).sort();
  assert.deepEqual(sizes, [1, 2]);
});

test("pivots: sticks tilt from inside the body, triggers swing from their top front edge", () => {
  const s = frameOf("leftStick", [-0.45, -0.13, 0.28], [-0.19, 0.13, 0.41]);
  assert.deepEqual(s.pivot.map((v) => +v.toFixed(3)), [-0.32, 0, 0.12]);
  assert.equal(s.anchor[2], 0.41);
  const t = frameOf("leftTrigger", [-0.75, 0.41, -0.24], [-0.47, 0.65, 0.0]);
  assert.deepEqual(t.pivot.map((v) => +v.toFixed(3)), [-0.61, 0.63, -0.02]);
});

test("Midnight Black: white plastic turns near-black, grey printing turns light, dark parts stay dark", () => {
  assert.deepEqual(blackFinishPixel(232, 228, 238), BLACK_PLATE, "white plate");
  assert.deepEqual(blackFinishPixel(200, 200, 200), BLACK_PLATE, "light grey plastic");
  const symbol = blackFinishPixel(120, 120, 124);
  assert.ok(symbol[0] > 150, "a grey printed symbol becomes light, so it shows on black");
  const core = blackFinishPixel(46, 49, 64);
  assert.ok(core[0] < 46 && core[0] > 30, "the dark core stays dark");
  // Blending at a white→grey edge stays between the two results, without jumps.
  let prev = blackFinishPixel(0, 0, 0)[0];
  for (let v = 0; v <= 255; v += 5) {
    const x = blackFinishPixel(v, v, v)[0];
    assert.ok(x >= 0 && x <= 255);
    assert.ok(Math.abs(x - prev) < 45, `smooth near ${v}`);
    prev = x;
  }
});

test("the shader uses exactly the tested rule's bands, with the colours as uniforms", () => {
  assert.ok(SKIN_FINISH_GLSL.includes(`smoothstep( ${FINISH_BANDS.white[0].toFixed(4)}, ${FINISH_BANDS.white[1].toFixed(4)}, l )`), "white band");
  assert.ok(SKIN_FINISH_GLSL.includes(`smoothstep( ${FINISH_BANDS.print[0].toFixed(4)}, ${FINISH_BANDS.print[1].toFixed(4)}, l )`), "print band");
  assert.ok(SKIN_FINISH_GLSL.includes(`keep * s * ${FINISH_BANDS.keep.toFixed(4)}`), "dark parts kept");
  for (const u of ["uniform float nexusSkin;", "uniform vec3 nexusPlate;", "uniform vec3 nexusPrint;"]) assert.ok(SKIN_FINISH_GLSL.includes(u), u);
  assert.match(SKIN_FINISH_GLSL, /white \* nexusPlate \+ print \* nexusPrint/);
  // The values handed to the shader are the tested colours, in 0–1.
  const v = skinUniformValues(MIDNIGHT_BLACK);
  assert.deepEqual(v.plate.map((x) => Math.round(x * 255)), BLACK_PLATE);
  assert.deepEqual(v.print.map((x) => Math.round(x * 255)), BLACK_PRINT);
});

test("any finish follows the same rule: plastic takes the plate colour, printing the print colour, dark parts stay", () => {
  const red = { plate: [150, 20, 30] as V3, print: [240, 240, 240] as V3 };
  assert.deepEqual(finishPixel(232, 228, 238, red), red.plate, "white plastic → plate");
  assert.deepEqual(finishPixel(120, 120, 124, red), finishPixel(120, 120, 124, { ...red, plate: [0, 0, 0] }), "printing doesn't depend on the plate");
  assert.ok(finishPixel(120, 120, 124, red)[0] > 200, "printing takes the print colour");
  const core = finishPixel(46, 49, 64, red);
  assert.deepEqual(core, blackFinishPixel(46, 49, 64), "the dark core is the same in every finish");
  assert.deepEqual(blackFinishPixel(232, 228, 238), finishPixel(232, 228, 238, MIDNIGHT_BLACK));
  assert.equal(isDarkPlate(MIDNIGHT_BLACK), true);
  assert.equal(isDarkPlate({ plate: [240, 240, 240], print: [0, 0, 0] }), false);
});

test("the app's security policy lets the 3D model's embedded textures load", () => {
  // three.js unpacks a GLB's textures into blob: URLs and fetches them; without
  // blob: in connect-src and img-src the controller renders untextured (all white).
  const conf = JSON.parse(readFileSync(new URL("../../src-tauri/tauri.conf.json", import.meta.url), "utf8"));
  const csp: string = conf.app.security.csp;
  const directive = (name: string) => csp.split(";").map((d) => d.trim()).find((d) => d.startsWith(`${name} `)) ?? "";
  assert.match(directive("connect-src"), /(^|\s)blob:(\s|$)/);
  assert.match(directive("img-src"), /(^|\s)blob:(\s|$)/);
  assert.doesNotMatch(csp, /\*|https?:\/\/(?!ipc\.localhost)/, "still no outside hosts");
});
