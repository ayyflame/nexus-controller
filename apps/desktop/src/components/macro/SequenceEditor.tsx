import { useCallback, useEffect, useRef, useState } from "react";
import { Icon } from "../Icons";
import type { History } from "../../hooks/useHistory";
import { BUTTONS, LIMITS, buttonNames, formatMs, heldBefore, newStep, sequenceStateAt, totalDuration, uid } from "../../lib/macros";
import type { Macro, MacroButton, MacroStep, PlaybackMode, StepKind } from "../../types/engine";
import { deletesActions } from "../../lib/buttonPicker";
import { usePick } from "./ButtonPicker";
import { RecordPanel } from "./RecordPanel";
import { StepInspector } from "./StepInspector";
import { BulkTiming } from "./BulkTiming";
import { mergeRisks, previewAt, setWaitBefore, startTimes, waitBefore } from "../../lib/macroTiming";
import { Timeline } from "./Timeline";

/** Plays the sequence on screen. Never touches the controller or games.
 *  Looping modes repeat with the pause between repeats until stopped. */
function usePreview(steps: MacroStep[], loopPauseMs: number | null, passes = 1, pauseMs = 0) {
  const [elapsed, setElapsed] = useState<number | null>(null);
  const [pass, setPass] = useState(0);
  const raf = useRef<number | null>(null);
  const stop = useCallback(() => {
    if (raf.current !== null) cancelAnimationFrame(raf.current);
    raf.current = null;
    setElapsed(null);
  }, []);
  const play = useCallback(() => {
    if (raf.current !== null) cancelAnimationFrame(raf.current);
    const t0 = performance.now();
    const tick = () => {
      const p = previewAt(steps, performance.now() - t0, loopPauseMs, passes, pauseMs);
      if (p.done) { stop(); return; }
      setElapsed(p.cycleMs);
      setPass(p.pass);
      raf.current = requestAnimationFrame(tick);
    };
    raf.current = requestAnimationFrame(tick);
  }, [steps, stop, loopPauseMs, passes, pauseMs]);
  useEffect(() => stop, [stop]);
  // Editing the sequence or the repeat settings ends a running preview.
  useEffect(() => { stop(); }, [steps, stop, loopPauseMs, passes, pauseMs]);
  const state = elapsed === null ? null : sequenceStateAt(steps, elapsed);
  return { playing: elapsed !== null, elapsed: elapsed ?? 0, pass, point: state?.point ?? null, down: state?.down ?? [], play, stop };
}

type Source = "record" | "manual";

/** In-app clipboard shared by every editor, so actions can be copied between macros. */
let clipboard: MacroStep[] = [];

export function SequenceEditor({ history, initialSource = "record", library = [], mode = "once", repeatDelayMs = 0, repeatCount = 1 }: {
  history: History<MacroStep[]>;
  initialSource?: Source;
  /** Other macros whose sequences can be inserted as reusable blocks. */
  library?: Macro[];
  /** Playback mode and pause between repeats, for the loop preview and the
   *  same-button gap check at the repeat boundary. */
  mode?: PlaybackMode;
  repeatDelayMs?: number;
  /** Play Once: passes per press (the preview plays them all). */
  repeatCount?: number;
}) {
  const steps = history.value;
  const [source, setSource] = useState<Source>(initialSource);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [selection, setSelection] = useState<string[]>([]);
  const [clipCount, setClipCount] = useState(clipboard.length);
  const [addKind, setAddKind] = useState<StepKind>("tap");
  const selected_ = selection.length ? selection : selectedId ? [selectedId] : [];

  const select = (id: string, mode: "single" | "toggle" | "range") => {
    if (mode === "single") { setSelectedId(id); setSelection([id]); return; }
    if (mode === "toggle") {
      setSelection((sel) => (sel.includes(id) ? sel.filter((x) => x !== id) : [...sel, id]));
      setSelectedId(id);
      return;
    }
    const a = steps.findIndex((s) => s.id === (selectedId ?? id));
    const b = steps.findIndex((s) => s.id === id);
    const [lo, hi] = a < b ? [a, b] : [b, a];
    setSelection(steps.slice(lo, hi + 1).map((s) => s.id));
    setSelectedId(id);
  };
  const copy = () => { clipboard = steps.filter((s) => selected_.includes(s.id)).map((s) => ({ ...s })); setClipCount(clipboard.length); };
  const paste = () => {
    if (!clipboard.length) return;
    const fresh = clipboard.map((s) => ({ ...s, id: uid() }));
    const at = selected_.length ? Math.max(...selected_.map((id) => steps.findIndex((s) => s.id === id))) + 1 : steps.length;
    history.set([...steps.slice(0, at), ...fresh, ...steps.slice(at)].slice(0, LIMITS.maxSteps));
    setSelection(fresh.map((s) => s.id)); setSelectedId(fresh[0]!.id);
  };
  const removeSelected = () => {
    history.set(steps.filter((s) => !selected_.includes(s.id)));
    setSelection([]); setSelectedId(null);
  };
  const duplicateSelected = () => { copy(); paste(); };
  const insertFrom = (m: Macro) => {
    const fresh = m.steps.map((s) => ({ ...s, id: uid() }));
    history.set([...steps, ...fresh].slice(0, LIMITS.maxSteps));
    setSelection(fresh.map((s) => s.id));
  };
  const looping = mode !== "once";
  const preview = usePreview(steps, looping ? repeatDelayMs : null, looping ? 1 : repeatCount, repeatDelayMs);
  const held = heldBefore(steps);
  const heldAtEnd = steps.length ? (() => {
    const last = steps[steps.length - 1]!;
    const before = held[steps.length - 1]!;
    return last.kind === "hold" ? [...before, ...last.buttons.filter((b) => !before.includes(b))]
      : last.kind === "release" ? before.filter((b) => !last.buttons.includes(b)) : before;
  })() : [];
  const risks = mergeRisks(steps, mode, repeatDelayMs, repeatCount);
  const riskyWaits = new Set(risks.filter((r) => !r.repeat).map((r) => r.after));
  const selectedIndex = steps.findIndex((s) => s.id === selectedId);
  const selected = selectedIndex >= 0 ? steps[selectedIndex]! : null;

  const update = (fn: (s: MacroStep[]) => MacroStep[]) => history.set(fn(steps));

  const add = (b: MacroButton) => {
    if (steps.length >= LIMITS.maxSteps) return;
    const step = newStep([b], addKind);
    update((s) => [...s, step]);
    setSelectedId(step.id);
  };
  const move = (from: number, to: number) => update((s) => {
    const next = [...s];
    const [item] = next.splice(from, 1);
    next.splice(to, 0, item!);
    return next;
  });
  const remove = (index: number) => {
    const next = steps.filter((_, i) => i !== index);
    history.set(next);
    setSelectedId(next[Math.min(index, next.length - 1)]?.id ?? null);
  };
  const duplicate = (index: number) => {
    const copy = { ...steps[index]!, id: uid() };
    update((s) => [...s.slice(0, index + 1), copy, ...s.slice(index + 1)]);
    setSelectedId(copy.id);
  };

  // Keyboard: Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z / Delete (not from the controller: see deletesActions).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement;
      if (target.closest("input, textarea")) return;
      const mod = e.ctrlKey || e.metaKey;
      if (mod && e.key.toLowerCase() === "c" && selected_.length) { e.preventDefault(); copy(); }
      else if (mod && e.key.toLowerCase() === "v") { e.preventDefault(); paste(); }
      else if (mod && e.key.toLowerCase() === "a") { e.preventDefault(); setSelection(steps.map((s) => s.id)); }
      else if (mod && e.key.toLowerCase() === "z") { e.preventDefault(); e.shiftKey ? history.redo() : history.undo(); }
      else if (mod && e.key.toLowerCase() === "y") { e.preventDefault(); history.redo(); }
      else if (deletesActions(e.key, target) && selected_.length > 1) { e.preventDefault(); removeSelected(); }
      else if (deletesActions(e.key, target) && selectedIndex >= 0) { e.preventDefault(); remove(selectedIndex); }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  });

  const pressedNow = preview.down;
  const total = totalDuration(steps);
  // The editor's controller: Build Manually adds an action per click; the preview plays on it.
  const addBlocked: Partial<Record<MacroButton, string>> = Object.fromEntries((Object.keys(BUTTONS) as MacroButton[])
    .filter((b) => addKind === "release" ? !heldAtEnd.includes(b) : heldAtEnd.includes(b))
    .map((b) => [b, addKind === "release" ? "not held, so there's nothing to release" : "still held: add a Release first"]));
  usePick("add", source === "manual" ? {
    priority: 1,
    title: addKind === "tap" ? "Click a button to add a press" : addKind === "hold" ? "Click a button to press and keep it held" : "Click a held button to release it",
    selected: [], blocked: addBlocked,
    onPick: (b) => { add(b); if (addKind === "release") setAddKind("tap"); },
  } : null);
  usePick("preview", preview.playing ? { priority: 3, title: "Preview (nothing is sent to games)", selected: pressedNow } : null);

  return (
    <div className="seq-editor">
      <div className="source-tabs" role="tablist" aria-label="How to create the sequence">
        <button role="tab" aria-selected={source === "record"} className={source === "record" ? "selected" : ""}
          onClick={() => setSource("record")}>
          <span className="tab-icon rec-dot" aria-hidden="true" />
          <span><strong>Record</strong></span>
        </button>
        <button role="tab" aria-selected={source === "manual"} className={source === "manual" ? "selected" : ""}
          onClick={() => setSource("manual")}>
          <span className="tab-icon" aria-hidden="true"><Icon name="plus" size={13} /></span>
          <span><strong>Build Manually</strong></span>
        </button>
      </div>

      {source === "record" ? (
        <RecordPanel hasSteps={steps.length > 0} onRecorded={(rec, how) => {
          history.set(how === "replace" ? rec : [...steps, ...rec].slice(0, LIMITS.maxSteps));
          setSelectedId(null);
        }} />
      ) : (
        <div className="manual-panel">
          <div className="row gap-sm wrap add-kind">
            <span className="field-label">Add as</span>
            <div className="segmented small" role="radiogroup" aria-label="Kind of action to add">
              {([["tap", "Press", "Pressed, held for the press time, then released"], ["hold", "Press & keep held", "Stays down while the next actions run, until a Release"], ["release", "Release", "Lets go of a held button"]] as Array<[StepKind, string, string]>).map(([k, label, tip]) => (
                <button key={k} type="button" role="radio" aria-checked={addKind === k} className={addKind === k ? "selected" : ""}
                  data-tip={tip} disabled={k === "release" && heldAtEnd.length === 0} onClick={() => setAddKind(k)}>{label}</button>
              ))}
            </div>
            {heldAtEnd.length > 0 && <span className="muted small">Held: {buttonNames(heldAtEnd)}</span>}
          </div>
        </div>
      )}

      <div className="seq-toolbar">
        <div className="row gap-sm">
          {preview.playing ? (
            <button className="btn-primary" onClick={preview.stop} data-tip="Stop the preview"><Icon name="stop" size={14} filled /> Stop</button>
          ) : (
            <button className="btn-primary" onClick={preview.play} disabled={steps.length === 0}
              data-tip={looping ? "Play on screen, repeating like the real macro until you press Stop (does not press anything in games)" : "Play the sequence on screen once (does not press anything in games)"}>
              <Icon name="play" size={14} filled /> Play preview{looping ? " (loops)" : ""}</button>
          )}
          <button className="btn-icon" onClick={history.undo} disabled={!history.canUndo} data-tip="Undo (Ctrl+Z)" aria-label="Undo"><Icon name="undo" size={16} /></button>
          <button className="btn-icon" onClick={history.redo} disabled={!history.canRedo} data-tip="Redo (Ctrl+Y)" aria-label="Redo"><Icon name="redo" size={16} /></button>
          <span className="divider" />
          <button className="btn-ghost" onClick={copy} disabled={!selected_.length} data-tip="Copy selected actions (Ctrl+C)">Copy</button>
          <button className="btn-ghost" onClick={paste} disabled={!clipCount} data-tip="Paste after the selection (Ctrl+V)">Paste{clipCount ? ` (${clipCount})` : ""}</button>
          {selected_.length > 1 && <>
            <button className="btn-ghost" onClick={duplicateSelected} data-tip="Duplicate the selected group">Duplicate {selected_.length}</button>
            <button className="btn-ghost danger" onClick={removeSelected} data-tip="Delete the selected group">Delete {selected_.length}</button>
          </>}
          {library.length > 0 && (
            <select className="select insert-select" value="" aria-label="Insert another macro's sequence"
              onChange={(e) => { const m = library.find((x) => x.id === e.target.value); if (m) insertFrom(m); }}>
              <option value="">Insert from macro…</option>
              {library.map((m) => <option key={m.id} value={m.id}>{m.name} ({m.steps.length})</option>)}
            </select>
          )}
        </div>
        <span className="muted small">
          {steps.length} action{steps.length === 1 ? "" : "s"} · {formatMs(total)}{!looping && repeatCount > 1 ? ` × ${repeatCount}` : ""}
          {preview.playing && <> · <span className="gold mono">{formatMs(preview.elapsed)}</span>{!looping && repeatCount > 1 ? ` · pass ${preview.pass + 1} of ${repeatCount}` : ""}</>}
        </span>
      </div>
      {preview.playing && (
        <div className="preview-progress"><div style={{ width: `${Math.min(100, (preview.elapsed / Math.max(total, 1)) * 100)}%` }} /></div>
      )}

      <Timeline steps={steps} selectedId={selectedId} selection={selection} onSelect={select} onMove={move}
        playing={preview.point ? { step: preview.point.step, pressed: preview.point.pressed } : null}
        riskyWaits={riskyWaits} />

      {risks.length > 0 && (
        <div className="notice warn small" role="status">
          {risks.map((r) => (
            <div key={`${r.after}-${r.repeat}`}>
              {r.repeat
                ? <>Repeat boundary: action {steps.length} and action 1 both press {buttonNames(r.buttons)} with only {r.gapMs} ms between them (wait after action {steps.length} + pause between repeats).</>
                : <>Actions {r.after + 1} and {r.after + 2} both press {buttonNames(r.buttons)} with only {r.gapMs} ms between them.</>}
              {" "}A game may see one long press instead of two. Use at least {LIMITS.minReleaseGapMs} ms.
            </div>
          ))}
        </div>
      )}

      {selected_.length > 1 && !preview.playing && (
        <BulkTiming steps={steps} ids={selected_} onChange={(next) => history.set(next)} />
      )}

      {selected && selected_.length <= 1 && !preview.playing && (
        <StepInspector
          step={selected} index={selectedIndex} count={steps.length} steps={steps} held={held[selectedIndex] ?? []}
          waitBefore={waitBefore(steps, selectedIndex)}
          gapWarning={riskyWaits.has(selectedIndex) || risks.some((r) => r.repeat && selectedIndex === steps.length - 1)}
          startsAt={startTimes(steps)[selectedIndex] ?? 0}
          onWaitBefore={(ms) => history.set(setWaitBefore(steps, selectedIndex, ms))}
          onChange={(s) => {
            const cur = steps.find((x) => x.id === s.id);
            const same = cur && cur.holdMs === s.holdMs && cur.delayAfterMs === s.delayAfterMs
              && cur.buttons.join() === s.buttons.join() && (cur.kind ?? "tap") === (s.kind ?? "tap");
            if (!same) update((all) => all.map((x) => (x.id === s.id ? s : x))); // no undo step for no-op edits
          }}
          onMove={(d) => { const to = selectedIndex + d; if (to >= 0 && to < steps.length) move(selectedIndex, to); }}
          onDuplicate={() => duplicate(selectedIndex)}
          onDelete={() => remove(selectedIndex)}
        />
      )}
    </div>
  );
}
