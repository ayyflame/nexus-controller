# 3D controller view

NEXUS shows your controller (a DualSense or a DualShock 4) as an interactive 3D model on the Dashboard, Live Viewer › Live, Mapping and the Live Viewer. It moves with your real controller. Everything it shows comes from the same live input the rest of NEXUS uses (`device.input` from the engine's status stream). It never reads the controller on its own and never changes mappings, macros, profiles or the virtual controller.

## What it shows

| Control | In the 3D view |
|---|---|
| Cross, Circle, Square, Triangle, Create, Options, L1, R1 | Light up gold and sink slightly while pressed |
| D-pad | Each direction lights on its own; diagonals light two |
| L2 / R2 | Swing in with the analog pressure and glow brighter the further they're pulled |
| Left / right stick | Tilt toward where they're pushed (up to ~22°); L3/R3 press the cap down |
| Touchpad | Lights while clicked; each finger shows as a gold dot where it touches |
| PS button | Lights up gold |
| Mute | Lights up orange |
| Light bar | On while a controller is connected, off when not |
| No controller | The model rests and a "No controller connected" badge appears. It picks up again as soon as input returns |

### DualShock 4

When a DualShock 4 is connected, the view shows the DualShock 4 model instead, with the same camera views, lighting and highlights:

| Control | In the 3D view |
|---|---|
| Cross, Circle, Square, Triangle, Share, Options, PS, L1, R1, each D-pad arm | Light up gold and sink slightly while pressed |
| L2 / R2 | Swing in with the analog pressure and glow |
| Left / right stick | Tilt toward where they're pushed; L3/R3 press the stick down |
| Touchpad | Sinks and lights while clicked; fingers show as gold dots |
| Light bar | Shown as the model's own (pink) light bar glow, which doesn't change |

It has no Mute button, so nothing lights for it, and the White / Midnight Black switch is hidden: the model is shown in its own black colours.

**Which model is shown:**
- **The controller's own input decides:** the report format says DualSense or DualShock 4.
- **Before the first input:** the connected controller's model.
- **Unplugged:** the last model stays, at rest, with the usual *No controller connected* badge.
- **Switching controllers** changes the model at once without restarting NEXUS. The other model's file loads the first time it is needed; the loading placeholder shows meanwhile.

## Using it

- **Rotate:** drag. It turns all the way round, and the movement eases out smoothly.
- **Zoom:** scroll, or use − / +.
- **Views:** Reset (the default slight tilt), Front, Rear, and Top (bumpers and triggers).
- **Colour:** the round swatch switches between Midnight Black and White. The model's textures are painted for a white controller; Midnight Black repaints them (white plastic → black, grey printing → light grey), so the button symbols stay readable.
- **Mapping:** click a control on the model (or its card) to edit it. Each connector ends on a visible point of its own control (`partAnchor` in `lib/dualsenseModel.ts`; `lib/mappingAnchors.test.ts` ray-casts the real models to check it). The connectors follow the controls as you turn the model; a control turned to the far side keeps its connector, drawn dashed. On this page the view buttons sit in the page's toolbar instead of over the picture.
- **ⓘ:** shows the 3D model's credit.

## Performance

- **Rendering:** it draws a frame only when something visible changes (input, camera, size). With the controller still and the view untouched, it draws nothing.
- **Loading:** the 3D code (~270 kB gzipped) and the model (~5.9 MB DualSense, ~7.1 MB DualShock 4, ~5.6 MB Xbox layout, loaded from the app itself, no network) load only when a 3D view first needs them. The DualShock 4 and Xbox-layout files aren't loaded unless that kind of controller is used.
- **In the background:** while another program (a game) has the focus, the model doesn't redraw for input; it catches up when NEXUS is focused again. Measured with the DualShock 4 model in headless Chromium: no 3D frames while unfocused with input streaming, a redraw within 1.5 s of focus.
- **No 2D picture:** the 3D model is the only controller picture, including the small previews (Sent to the game, Macro Studio). If the PC can't draw WebGL, a note says so and lists what is pressed in words; the rest of each page works (Mapping's cards still select and edit controls).

## The model

`apps/desktop/src/assets/models/dualsense.glb`: **"Playstation 5 Dualsense" by [AHarmlessPotato](https://sketchfab.com/AHarmlessPotato)** ([source](https://sketchfab.com/3d-models/playstation-5-dualsense-878c1f882808477ab81c2fe86d5a3936)), licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).

The file itself is unchanged. When it loads, NEXUS:
- splits its meshes into one object per control (`apps/desktop/src/lib/dualsenseModel.ts`)
- gives each control a pivot
- tints it for the Midnight Black finish and the gold/teal highlights.

A test checks that all 19 controls are found in the file at their expected places.

`apps/desktop/src/assets/models/dualshock4.glb`: **"DualShock 4 PlayStation Controller" by [shaielwolf](https://sketchfab.com/shaielwolf)** ([source](https://sketchfab.com/3d-models/dualshock-4-playstation-controller-e3c2f0dc16524fc19cdde45bad1de1a9)), licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). The file is unchanged.

**How its parts are found:** the file groups parts by kind: one mesh holds all the buttons, one both sticks, one the bumpers and triggers, one the touchpad. Inside each mesh every control is its own piece of geometry, so NEXUS:
- moves the file into the same frame as the DualSense (2 units wide, centred);
- splits each mesh into its pieces and names each by position (`apps/desktop/src/lib/dualshock4Model.ts`).

Each control then moves as itself, as on the DualSense. A test (`dualshock4Model.test.ts`) checks against the real file that:
- all 18 controls are found, each exactly one piece, at the expected place;
- the shell, headphone jack, screws, USB port and the thin strips behind the bumpers stay fixed.

`apps/desktop/src/assets/models/xbox-layout.glb`: based on **"Xbox Elite Controller" by [Rusfort](https://sketchfab.com/Rusfort)** ([source](https://sketchfab.com/3d-models/xbox-elite-controller-32aad0ff25f7446b8afe649ea3cc9e43)), licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). NEXUS has no picture of the GameSir G7 Pro 8K itself, so a GameSir (or any controller read through XInput) is shown on this generic Xbox-layout model, with Xbox button names on the Mapping cards.

**This file is changed** from the download, by `scripts/prepare-xbox-layout-model.py` (run it on the unzipped Sketchfab glTF download to rebuild it):
- the Xbox logo on the Home button (it was in the glow texture, which is dropped) and the XBOX wordmark on the top edge (painted over in the colour texture) are removed;
- the model is levelled (its face was tilted back 22°), centred and scaled to 2 units wide, with node transforms baked in, so NEXUS reads it as is (`normalise: null`);
- the D-pad, one disc in the file, is cut along its diagonals into four arms, with a plain dark-metal material (the file shows a UV test grid there);
- the face-button glass is plain see-through (the file's transmission is removed);
- textures are reduced from 4096 to 2048 pixels, as JPEG.

**How its parts are found** (`apps/desktop/src/lib/xboxLayoutModel.ts`): as for the DualShock 4, by where each piece is. A face button is three pieces (glass cap, inner piece, raised letter), each in its own material; the glass stays see-through. It has no touchpad and no Mute button. The back paddles stay fixed: XInput doesn't carry them. A test (`xboxLayoutModel.test.ts`) checks against the real file that:
- the credit, the change note and the absence of a glow texture are in the file;
- all 17 controls are found at the expected places, each face button exactly three pieces and every other control one;
- the shell, top frame, back paddles, stick rings and other fixed parts stay fixed.

The DualSense and DualShock 4 models include the controllers' own markings (the PS button and the SONY lettering on the top edge). The Xbox-layout model's Xbox logo and wordmark are removed; its rear still shows the paddle labels P1–P4. NEXUS is not affiliated with Sony, Microsoft or GameSir.

## Hardware checks (not yet done)

These need a real DualSense on Windows. Simulated input and CI don't count.

| # | Check | Expected |
|---|---|---|
| 3D1 | Press each face button, Create, Options, L1, R1, PS, Mute, touchpad click | Only that part lights; it goes dark on release |
| 3D2 | Each D-pad direction, then each diagonal | One arm lights, then two |
| 3D3 | Slowly pull L2, then R2 | The trigger swings in and glows gradually, matching Live Viewer › Analog |
| 3D4 | Circle each stick; click L3/R3 | The stick leans the way it's pushed, never the opposite way; it presses down on click |
| 3D5 | Touch with one, then two fingers; move them | Dots follow the fingers on the touchpad |
| 3D6 | Unplug, then plug back in | "No controller connected" appears, the light bar goes off; everything resumes on reconnect |
| 3D7 | Drag, scroll, Reset / Front / Rear / Top, resize the window | Smooth, no jumps; the controller stays in view |
| 3D8 | Mapping: click a control on the model, remap it | The editor opens for that control; the remap works in `joy.cpl` |
| 3D9 | Leave NEXUS on the Dashboard with the controller untouched | Task Manager shows little GPU/CPU use from NEXUS |
| 3D10 | Macros, profile switching and game output while the 3D view is open | Unchanged behaviour |
| 3D11 | With a DualShock 4: 3D1–3D7 (no Mute) | The DualShock 4 model shows and responds the same way |
| 3D12 | Unplug the DualSense, plug in a DualShock 4 (and back) | The model changes to the controller that's connected, without restarting NEXUS |

## With a DualShock 4

Every view follows the controller shown, chosen the same way as the 3D model (`hooks/useShownModel.ts`):
- the controller the input came from;
- otherwise the connected controller;
- otherwise the last one shown.

| Where | DualSense | DualShock 4 |
|---|---|---|
| Every 3D view (Dashboard, Mapping, Live Viewer, Macro Studio) | DualSense model | DualShock 4 model |
| Mapping: cards and connectors | Cards for every control, *Create* | No *Mute* card; *Share* |
| Macro Studio button pads | With *Mute*, *Create* | No *Mute* key; *Share* |
| Touchpad zone editor | 16:9 (1920 × 1080) | DualShock 4 shape (1920 × 942) |
