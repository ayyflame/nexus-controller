// Editing macro timing after recording or building. Pure functions over
// MacroStep[]; every result is clamped to the limits the Rust engine
// validates (crates/macro-engine/src/model.rs), so edited timing can never
// produce a macro that fails to save or plays wrongly.

import { LIMITS, kindOf, lengthMs, totalDuration } from "./macros.ts";
import type { MacroStep, PlaybackMode } from "../types/engine";

export const clampHold = (ms: number) =>
  Math.max(LIMITS.minHoldMs, Math.min(LIMITS.maxHoldMs, Math.round(Number.isFinite(ms) ? ms : LIMITS.minHoldMs)));

export const clampDelay = (ms: number) =>
  Math.max(0, Math.min(LIMITS.maxDelayMs, Math.round(Number.isFinite(ms) ? ms : 0)));

/** Start time of each action, in ms after the macro starts. */
export function startTimes(steps: MacroStep[]): number[] {
  const out: number[] = [];
  let t = 0;
  for (const s of steps) {
    out.push(t);
    t += lengthMs(s);
  }
  return out;
}

/** Pause before action `i` starts: the previous action's wait (0 for the first). */
export function waitBefore(steps: MacroStep[], i: number): number {
  return i > 0 ? steps[i - 1]?.delayAfterMs ?? 0 : 0;
}

/** Sets the pause before action `i` (edits the previous action's wait). The
 *  first action always starts as soon as the macro is triggered. */
export function setWaitBefore(steps: MacroStep[], i: number, ms: number): MacroStep[] {
  if (i <= 0 || i >= steps.length || steps[i - 1]!.delayAfterMs === clampDelay(ms)) return steps;
  return steps.map((s, k) => (k === i - 1 ? { ...s, delayAfterMs: clampDelay(ms) } : s));
}

/** Sets press time and/or wait for every selected action. */
export function setTiming(
  steps: MacroStep[],
  ids: readonly string[],
  t: { holdMs?: number; delayAfterMs?: number },
): MacroStep[] {
  const sel = new Set(ids);
  return steps.map((s) =>
    sel.has(s.id)
      ? {
          ...s,
          // Hold and release actions have no press time of their own.
          holdMs: t.holdMs === undefined || kindOf(s) !== "tap" ? s.holdMs : clampHold(t.holdMs),
          delayAfterMs: t.delayAfterMs === undefined ? s.delayAfterMs : clampDelay(t.delayAfterMs),
        }
      : s,
  );
}

/** Scales press times and waits of the selected actions by `percent`
 *  (e.g. 50 = twice as fast, 200 = half as fast), keeping their rhythm. */
export function scaleTiming(steps: MacroStep[], ids: readonly string[], percent: number): MacroStep[] {
  const f = Math.max(1, Math.min(1000, Number.isFinite(percent) ? percent : 100)) / 100;
  const sel = new Set(ids);
  return steps.map((s) =>
    sel.has(s.id) ? { ...s, holdMs: kindOf(s) === "tap" ? clampHold(s.holdMs * f) : s.holdMs, delayAfterMs: clampDelay(s.delayAfterMs * f) } : s,
  );
}

/** Shared value of a field across the selection, or null when they differ. */
export function commonValue(steps: MacroStep[], ids: readonly string[], key: "holdMs" | "delayAfterMs"): number | null {
  const values = new Set(steps.filter((s) => ids.includes(s.id)).map((s) => s[key]));
  return values.size === 1 ? [...values][0]! : null;
}

/** A place where two presses of the same button are too close together, so a
 *  game may see one long press instead of two. `after` is the index of the
 *  action whose wait is too short; `repeat` marks the loop boundary (last
 *  action → first action, gap = last wait + pause between repeats), which
 *  exists in the looping modes and in Play Once with a repeat count above 1. */
export interface MergeRisk {
  after: number;
  repeat: boolean;
  gapMs: number;
  buttons: MacroStep["buttons"];
}

// A gap matters only when the first action lets go (tap or release) and the
// second presses again (tap or hold).
const shared = (a: MacroStep, b: MacroStep) =>
  kindOf(a) === "hold" || kindOf(b) === "release" ? [] : a.buttons.filter((x) => b.buttons.includes(x));

export function mergeRisks(steps: MacroStep[], mode: PlaybackMode, repeatDelayMs: number, repeatCount = 1): MergeRisk[] {
  const out: MergeRisk[] = [];
  for (let i = 0; i + 1 < steps.length; i++) {
    const same = shared(steps[i]!, steps[i + 1]!);
    if (same.length && steps[i]!.delayAfterMs < LIMITS.minReleaseGapMs) {
      out.push({ after: i, repeat: false, gapMs: steps[i]!.delayAfterMs, buttons: same });
    }
  }
  // Looping modes repeat; Play Once does too when it makes several passes.
  if ((mode !== "once" || repeatCount > 1) && steps.length > 0) {
    const last = steps[steps.length - 1]!;
    const same = shared(last, steps[0]!);
    const gap = last.delayAfterMs + repeatDelayMs;
    if (same.length && gap < LIMITS.minReleaseGapMs) {
      out.push({ after: steps.length - 1, repeat: true, gapMs: gap, buttons: same });
    }
  }
  return out;
}

/** Where a preview is after `elapsedMs`. Looping modes repeat the sequence
 *  with the pause between repeats, exactly like the engine. */
export function previewAt(steps: MacroStep[], elapsedMs: number, loopPauseMs: number | null, passes = 1, pauseMs = 0) {
  const total = totalDuration(steps);
  if (loopPauseMs === null) {
    if (passes <= 1) return { cycleMs: elapsedMs, done: elapsedMs >= total, pass: 0 };
    // Play Once with a repeat count: `passes` passes with the pause between them.
    const cycle = Math.max(1, total + pauseMs);
    const pass = Math.floor(elapsedMs / cycle);
    const inPass = elapsedMs - pass * cycle;
    const done = pass >= passes || (pass === passes - 1 && inPass >= total);
    return { cycleMs: inPass, done, pass };
  }
  const cycle = Math.max(1, total + loopPauseMs);
  return { cycleMs: elapsedMs % cycle, done: false, pass: Math.floor(elapsedMs / cycle) };
}

/** Parses a millisecond field. Returns the value to store, or null to revert
 *  the field (empty or not a number). */
export function parseMs(text: string, min: number, max: number): number | null {
  if (text.trim() === "") return null;
  const n = Math.round(Number(text));
  return Number.isFinite(n) ? Math.max(min, Math.min(max, n)) : null;
}

/** Result of checking what was typed in a millisecond field. */
export type MsCheck = { ok: true; value: number } | { ok: false; error: string };

/**
 * Checks a typed millisecond value against the engine limits. Only whole
 * numbers are accepted (an optional "ms" suffix is allowed). Nothing is
 * rounded or limited: a value outside the limits is reported, not changed.
 */
export function checkMs(text: string, min: number, max: number, unit = "ms"): MsCheck {
  const t = text.trim().replace(new RegExp(`\\s*${unit === "%" ? "%" : "ms"}$`, "i"), "");
  if (t === "") return { ok: false, error: `Enter a number of ${unit === "%" ? "percent" : "milliseconds"}.` };
  if (!/^\d+$/.test(t)) return { ok: false, error: `Use whole numbers only (${min}–${max} ${unit}).` };
  const value = Number(t);
  if (value < min || value > max) return { ok: false, error: `Must be ${min}–${max} ${unit}.` };
  return { ok: true, value };
}

/**
 * What a millisecond field does when you press Enter or leave it.
 * - Not edited since focus: nothing (tabbing through never changes a value).
 * - Valid and different: store it (one undo step).
 * - Valid and the same: nothing (no empty undo step).
 * - Invalid on Enter: keep the typed text and show why.
 * - Invalid on leaving: put the stored value back and say it was not changed.
 */
export function msFieldCommit(
  text: string, stored: number | null, edited: boolean, min: number, max: number,
  how: "enter" | "leave", unit = "ms",
): { store: number | null; text: string; error: string | null } {
  const shown = stored === null ? "" : String(stored);
  if (!edited) return { store: null, text: shown, error: null };
  const c = checkMs(text, min, max, unit);
  if (c.ok) return { store: c.value === stored ? null : c.value, text: String(c.value), error: null };
  if (how === "enter") return { store: null, text, error: c.error };
  return { store: null, text: shown, error: `${c.error} Not changed${stored === null ? "" : `: kept ${stored} ${unit}`}.` };
}
