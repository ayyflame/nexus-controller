// Whether this PC can draw the 3D controller. (Its colour: lib/appearance.ts.)

let webgl: boolean | null = null;
/** Whether this PC's webview can draw WebGL (checked once). */
export function webglAvailable(): boolean {
  if (webgl !== null) return webgl;
  try {
    const c = document.createElement("canvas");
    webgl = Boolean(c.getContext("webgl2") ?? c.getContext("webgl"));
  } catch {
    webgl = false;
  }
  return webgl;
}
