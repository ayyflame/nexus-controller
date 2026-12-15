// Finds the individual controls inside the Xbox-layout model
// (src/assets/models/xbox-layout.glb, made from "Xbox Elite Controller" by
// Rusfort, CC BY 4.0, by scripts/prepare-xbox-layout-model.py: Xbox logo and
// wordmark removed, levelled and scaled into the shared frame, D-pad cut
// into four arms). NEXUS shows Xbox-layout controllers read through XInput
// (the GameSir G7 Pro 8K) on it. As for the other models, each control is its
// own piece of geometry (an "island") and is found by where it is.
// Pure (no three.js): unit-tested against the real model file.

import type { ModelSpec, PartSpec, V3 } from "./dualsenseModel.ts";

/** A face button: a glass cap over a solid inner piece, with a raised letter. */
const FACE_BUTTON = ["glass", "controls", "lettering"] as const;

const press = (material: PartSpec["material"], centre: V3): PartSpec => ({ material, centre, tolerance: 0.04, motion: "press" });

/**
 * Where each control is, in the shared frame (measured from the file; the
 * file is already in it). Materials: "controls" buttons, sticks, bumpers and
 * triggers; "glass" the face-button caps; "lettering" the A/B/X/Y letters;
 * "dpad" the four D-pad arms. An Xbox-layout controller has no touchpad and
 * no Mute button; the back paddles aren't read through XInput, so they stay
 * fixed parts of the shell.
 */
export const XBOX_LAYOUT_PARTS: ModelSpec["parts"] = {
  dpadUp: press("dpad", [-0.271, 0.008, 0.26]),
  dpadRight: press("dpad", [-0.186, -0.076, 0.25]),
  dpadDown: press("dpad", [-0.269, -0.161, 0.231]),
  dpadLeft: press("dpad", [-0.355, -0.077, 0.242]),
  north: press(FACE_BUTTON, [0.56, 0.411, 0.221]),
  west: press(FACE_BUTTON, [0.413, 0.267, 0.24]),
  south: press(FACE_BUTTON, [0.562, 0.12, 0.235]),
  east: press(FACE_BUTTON, [0.712, 0.265, 0.19]),
  home: press("controls", [0, 0.471, 0.191]),
  select: press("controls", [-0.154, 0.268, 0.249]),
  start: press("controls", [0.149, 0.268, 0.249]),
  leftStick: { material: "controls", centre: [-0.53, 0.278, 0.312], tolerance: 0.04, motion: "stick" },
  rightStick: { material: "controls", centre: [0.266, -0.052, 0.312], tolerance: 0.04, motion: "stick" },
  leftShoulder: { material: "controls", centre: [-0.501, 0.579, 0.071], tolerance: 0.04, motion: "bumper" },
  rightShoulder: { material: "controls", centre: [0.501, 0.578, 0.072], tolerance: 0.04, motion: "bumper" },
  leftTrigger: { material: "controls", centre: [-0.58, 0.537, -0.153], tolerance: 0.04, motion: "trigger" },
  rightTrigger: { material: "controls", centre: [0.58, 0.536, -0.153], tolerance: 0.04, motion: "trigger" },
};

export const XBOX_LAYOUT_SPEC: ModelSpec = {
  model: "xboxLayout",
  parts: XBOX_LAYOUT_PARTS,
  // scripts/prepare-xbox-layout-model.py already put it in the shared frame.
  normalise: null,
  // The stick island includes its shaft, so it tilts from the shaft's base.
  stickPivotZ: (min) => min[2],
  // The model has its own (black) colours; the white/black recolouring is for the DualSense textures.
  finishes: false,
  // The face-button caps are glass, a material of their own.
  seeThrough: ["glass"],
};

/** Credit required by the model's licence (CC BY 4.0). */
export const XBOX_LAYOUT_MODEL_CREDIT = {
  title: "Xbox Elite Controller",
  author: "Rusfort",
  source: "https://sketchfab.com/3d-models/xbox-elite-controller-32aad0ff25f7446b8afe649ea3cc9e43",
  license: "CC BY 4.0",
  licenseUrl: "https://creativecommons.org/licenses/by/4.0/",
  changes: "Xbox logo and wordmark removed, levelled and scaled, D-pad split into four arms and recoloured, "
    + "split into separate controls, glow and motion added by NEXUS",
} as const;
