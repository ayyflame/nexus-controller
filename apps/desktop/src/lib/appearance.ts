// How the 3D DualSense looks: a named preset or custom body and print
// colours. A display preference of this PC (webview storage), kept apart
// from profiles and controller settings; it never reaches the engine.
// The DualShock 4 model has its own (black) textures and is always shown
// as made: see docs/phase-4-engineering.md › Customization.

import { useSyncExternalStore } from "react";
import { MIDNIGHT_BLACK, type Skin, type V3 } from "./dualsenseModel.ts";

export type AppearancePreset = "white" | "midnightBlack" | "custom";

export interface Appearance {
  preset: AppearancePreset;
  /** Custom body (plastic) colour, `#rrggbb`. Used by the custom preset. */
  body: string;
  /** Custom printing colour (symbols, lettering), `#rrggbb`. */
  print: string;
}

export const PRESETS: Array<{ id: AppearancePreset; label: string }> = [
  { id: "midnightBlack", label: "Midnight Black" },
  { id: "white", label: "White" },
  { id: "custom", label: "Custom" },
];

const toHex = (c: V3) => `#${c.map((v) => v.toString(16).padStart(2, "0")).join("")}`;

/** The look NEXUS starts with (Midnight Black), and the custom colours a new custom finish starts from. */
export const DEFAULT_APPEARANCE: Appearance = {
  preset: "midnightBlack", body: toHex(MIDNIGHT_BLACK.plate), print: toHex(MIDNIGHT_BLACK.print),
};

/** `#rrggbb` (any case) as sRGB 0–255, or null if it isn't one. */
export function parseHex(s: unknown): V3 | null {
  if (typeof s !== "string" || !/^#[0-9a-f]{6}$/i.test(s)) return null;
  const n = (i: number) => parseInt(s.slice(i, i + 2), 16);
  return [n(1), n(3), n(5)];
}

/** The finish to draw (`null`: white, as the textures are painted). */
export function skinOf(a: Appearance): Skin | null {
  switch (a.preset) {
    case "white": return null;
    case "midnightBlack": return MIDNIGHT_BLACK;
    case "custom": return {
      plate: parseHex(a.body) ?? MIDNIGHT_BLACK.plate,
      print: parseHex(a.print) ?? MIDNIGHT_BLACK.print,
    };
  }
}

const KEY = "nexus.controllerAppearance.v1";
/** Before appearances: "white" or "black" only. */
const LEGACY_FINISH_KEY = "nexus.controllerFinish.v1";

/** Reads a saved appearance; anything unreadable falls back safely. An old
 *  white/black choice is carried over. */
export function parseAppearance(raw: string | null, legacyFinish: string | null = null): Appearance {
  if (raw) {
    try {
      const v: unknown = JSON.parse(raw);
      if (v && typeof v === "object") {
        const o = v as Record<string, unknown>;
        const preset = PRESETS.some((p) => p.id === o.preset) ? (o.preset as AppearancePreset) : DEFAULT_APPEARANCE.preset;
        return {
          preset,
          body: parseHex(o.body) ? (o.body as string).toLowerCase() : DEFAULT_APPEARANCE.body,
          print: parseHex(o.print) ? (o.print as string).toLowerCase() : DEFAULT_APPEARANCE.print,
        };
      }
    } catch { /* unreadable: fall through */ }
  }
  if (legacyFinish === "white") return { ...DEFAULT_APPEARANCE, preset: "white" };
  return DEFAULT_APPEARANCE;
}

// One shared value for every 3D view and the Settings card.
let current: Appearance | null = null;
const listeners = new Set<() => void>();

function load(): Appearance {
  if (current) return current;
  try {
    current = parseAppearance(localStorage.getItem(KEY), localStorage.getItem(LEGACY_FINISH_KEY));
  } catch {
    current = DEFAULT_APPEARANCE;
  }
  return current;
}

export function setAppearance(a: Appearance): void {
  current = parseAppearance(JSON.stringify(a));
  try { localStorage.setItem(KEY, JSON.stringify(current)); } catch { /* display preference only */ }
  for (const l of listeners) l();
}

function subscribe(l: () => void): () => void {
  listeners.add(l);
  return () => { listeners.delete(l); };
}

/** The controller appearance, shared by every view; changes redraw them all. */
export function useAppearance(): [Appearance, (a: Appearance) => void] {
  const a = useSyncExternalStore(subscribe, load, () => DEFAULT_APPEARANCE);
  return [a, setAppearance];
}
