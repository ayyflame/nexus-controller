use crate::model::{Macro, MacroStep, PlaybackMode, StepKind};
use crate::MacroButton;
use nexus_controller_core::ControllerState;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

/// Where a sequence is at a given time since it started.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SequencePoint {
    /// Index of the current step (pressing or waiting after it).
    pub step: Option<usize>,
    /// Whether that step's own buttons are down right now (a tap during its
    /// press time; a hold throughout its wait).
    pub pressed: bool,
    /// The whole sequence has finished.
    pub finished: bool,
}

/// Pure timeline evaluation, shared by playback and tests.
pub fn sequence_at(steps: &[MacroStep], elapsed_ms: u64) -> SequencePoint {
    sequence_state_at(steps, elapsed_ms).0
}

/// Where the sequence is `elapsed_ms` into one pass, and every button it
/// holds down at that moment (as a mask): the current tap's buttons during
/// its press time plus buttons held by earlier hold actions that no release
/// action has let go yet. Nothing is down once the pass has finished, so a
/// hold without a matching release ends with the pass.
pub fn sequence_state_at(steps: &[MacroStep], elapsed_ms: u64) -> (SequencePoint, u32) {
    let mut t = 0u64;
    let mut held = 0u32;
    let bits = |s: &MacroStep| s.buttons.iter().fold(0u32, |acc, b| acc | b.bit());
    let at = |step, pressed| SequencePoint {
        step: Some(step),
        pressed,
        finished: false,
    };
    for (i, s) in steps.iter().enumerate() {
        match s.kind {
            StepKind::Tap => {
                t += s.hold_ms as u64;
                if elapsed_ms < t {
                    return (at(i, true), held | bits(s));
                }
            }
            StepKind::Hold => held |= bits(s),
            StepKind::Release => held &= !bits(s),
        }
        t += s.delay_after_ms as u64;
        if elapsed_ms < t {
            return (at(i, s.kind == StepKind::Hold), held);
        }
    }
    (
        SequencePoint {
            step: None,
            pressed: false,
            finished: true,
        },
        0,
    )
}

/// The first time in one pass, after `elapsed_ms`, at which what the
/// sequence presses can change: the end of a tap's press time or of any
/// action's wait. `None` if no such time remains in the pass.
pub fn next_boundary_after(steps: &[MacroStep], elapsed_ms: u64) -> Option<u64> {
    let mut t = 0u64;
    for s in steps {
        if s.kind == StepKind::Tap {
            t += s.hold_ms as u64;
            if t > elapsed_ms {
                return Some(t);
            }
        }
        t += s.delay_after_ms as u64;
        if t > elapsed_ms {
            return Some(t);
        }
    }
    None
}

/// The set of macros the engine runs, shared between the UI-facing engine
/// API and every controller's [`MacroRunner`]. Updates are picked up by
/// runners on their next report without locking on the hot path.
#[derive(Default)]
pub struct MacroLibrary {
    macros: RwLock<Arc<Vec<Macro>>>,
    generation: AtomicU64,
    suspended: AtomicBool,
    stop_requests: AtomicU64,
}

impl MacroLibrary {
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the library. Running macros are stopped and restarted only by
    /// a fresh trigger press.
    pub fn set(&self, macros: Vec<Macro>) {
        *self.macros.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(macros);
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    pub fn get(&self) -> Arc<Vec<Macro>> {
        self.macros
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// While suspended (e.g. while recording) no macro reacts to its trigger
    /// and running macros stop.
    pub fn set_suspended(&self, suspended: bool) {
        self.suspended.store(suspended, Ordering::Release);
    }

    pub fn is_suspended(&self) -> bool {
        self.suspended.load(Ordering::Acquire)
    }

    /// Stops every running macro on every controller (including toggled
    /// ones). Each starts again only on a fresh trigger press.
    pub fn request_stop_all(&self) {
        self.stop_requests.fetch_add(1, Ordering::AcqRel);
    }

    fn stop_requests(&self) -> u64 {
        self.stop_requests.load(Ordering::Acquire)
    }
}

/// What a macro is doing on one controller, for the UI (Macro Studio's test
/// panel). Published only when it changes; the UI works out the current
/// action from `since_ms` with the same timing rules as playback.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MacroRun {
    pub id: String,
    pub state: RunState,
    /// When this state began, in ms since 1970: the trigger press for
    /// `arming`, the start of playback for `running`.
    pub since_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RunState {
    /// The trigger is held; hold-to-activate hasn't been reached yet.
    Arming,
    /// The sequence is playing (or, in a looping mode, repeating).
    Running,
}

#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    trigger_was_down: bool,
    /// When the trigger went down (for hold to activate).
    down_since: Option<Instant>,
    /// The hold-to-activate time was reached during this press.
    activated: bool,
    toggled_on: bool,
    started: Option<Instant>,
    /// Set by a stop: the trigger must be released before the macro can
    /// start again (otherwise a held trigger would restart it at once).
    latched: bool,
}

impl Slot {
    /// 0 idle, 1 arming, 2 running (compared to detect changes cheaply).
    fn phase(&self, m: &Macro) -> u8 {
        if self.started.is_some() {
            2
        } else if m.activation_ms > 0
            && self.down_since.is_some()
            && !self.activated
            && !self.latched
        {
            1
        } else {
            0
        }
    }

    /// State after a reload or resume. A trigger that is held right now is
    /// latched: it must be released and pressed again before its macro runs
    /// (all modes, including Repeat While Held). It stays hidden if the macro
    /// blocks its trigger.
    fn fresh(m: &Macro, physical: &ControllerState) -> Self {
        let down = m.trigger.is_some_and(|t| t.is_pressed(physical));
        Slot {
            trigger_was_down: down,
            latched: down,
            ..Slot::default()
        }
    }
}

/// Runs macros for one physical controller. Owned by that controller's
/// reader thread; dropping it releases every macro press because presses
/// only ever exist in the output state computed by [`MacroRunner::process`].
pub struct MacroRunner {
    library: Arc<MacroLibrary>,
    generation: Option<u64>,
    stops_seen: u64,
    macros: Arc<Vec<Macro>>,
    slots: Vec<Slot>,
    /// Each slot's phase (idle, arming, running) when
    /// [`MacroRunner::take_playing_changed`] last ran; reused so the
    /// per-report check never allocates.
    playing_seen: Vec<u8>,
    /// Set when a reload discarded slots that were playing.
    playing_dirty: bool,
    /// When set, library changes are picked up only by
    /// [`MacroRunner::refresh`], never by [`MacroRunner::process`]: the owner
    /// decides when, e.g. together with the profile's other settings.
    manual_reload: bool,
    /// Triggers of armed macros that hide their trigger (as a mask).
    hidden_triggers: u32,
    /// The `now` of the latest [`MacroRunner::process`]: what the output
    /// currently reflects. Next changes are counted from here.
    evaluated_at: Option<Instant>,
}

impl MacroRunner {
    pub fn new(library: Arc<MacroLibrary>) -> Self {
        Self {
            stops_seen: library.stop_requests(),
            library,
            generation: None,
            macros: Arc::new(Vec::new()),
            slots: Vec::new(),
            playing_seen: Vec::new(),
            playing_dirty: false,
            manual_reload: false,
            hidden_triggers: 0,
            evaluated_at: None,
        }
    }

    /// True if a macro started, stopped or began arming (hold to activate)
    /// since the previous call. Allocation-free, for the per-report path;
    /// call [`MacroRunner::playing`] / [`MacroRunner::runs`] only when this
    /// returns true.
    pub fn take_playing_changed(&mut self) -> bool {
        let mut changed = std::mem::take(&mut self.playing_dirty);
        if self.playing_seen.len() != self.slots.len() {
            self.playing_seen.resize(self.slots.len(), 0);
        }
        for ((seen, slot), m) in self
            .playing_seen
            .iter_mut()
            .zip(&self.slots)
            .zip(self.macros.iter())
        {
            let now = slot.phase(m);
            if *seen != now {
                *seen = now;
                changed = true;
            }
        }
        changed
    }

    /// What each active macro is doing, with when that began (`epoch_ms` is
    /// the wall-clock time matching `now`).
    pub fn runs(&self, now: Instant, epoch_ms: i64) -> Vec<MacroRun> {
        let at = |t: Instant| epoch_ms - now.saturating_duration_since(t).as_millis() as i64;
        self.macros
            .iter()
            .zip(&self.slots)
            .filter_map(|(m, s)| match s.phase(m) {
                2 => Some(MacroRun {
                    id: m.id.clone(),
                    state: RunState::Running,
                    since_ms: at(s.started?),
                }),
                1 => Some(MacroRun {
                    id: m.id.clone(),
                    state: RunState::Arming,
                    since_ms: at(s.down_since?),
                }),
                _ => None,
            })
            .collect()
    }

    /// Reads triggers from `physical` and writes macro presses into `output`.
    pub fn process(
        &mut self,
        physical: &ControllerState,
        output: &mut ControllerState,
        now: Instant,
    ) {
        self.evaluated_at = Some(now);
        if !self.manual_reload {
            self.reload_if_changed(physical);
        }

        let stops = self.library.stop_requests();
        if stops != self.stops_seen {
            self.stops_seen = stops;
            self.stop_all();
        }

        if self.library.is_suspended() {
            for (m, slot) in self.macros.iter().zip(&mut self.slots) {
                *slot = Slot::fresh(m, physical);
            }
            return;
        }

        let mut blocked = 0u32;
        let mut pressed = 0u32;
        for (m, slot) in self.macros.iter().zip(&mut self.slots) {
            let Some(trigger) = m.trigger.filter(|_| m.is_armed()) else {
                continue;
            };
            let down = trigger.is_pressed(physical);
            let press = down && !slot.trigger_was_down;
            slot.trigger_was_down = down;
            if press {
                slot.down_since = Some(now);
                slot.activated = false;
            }
            if !down {
                slot.latched = false;
                slot.down_since = None;
                slot.activated = false;
            }
            // Hold to activate: "edge" is the moment the hold time is reached,
            // "down" means held at least that long. With 0 they are the press.
            let (edge, down) = if m.activation_ms == 0 {
                (press, down)
            } else {
                let held = slot.down_since.is_some_and(|t| {
                    now.saturating_duration_since(t).as_millis() as u64 >= m.activation_ms as u64
                });
                let first = held && !slot.activated;
                if first {
                    slot.activated = true;
                }
                (first, held)
            };
            if slot.latched {
                // Keep hiding the trigger, but play nothing until released.
                if m.block_trigger {
                    blocked |= trigger.bit();
                }
                continue;
            }
            if m.block_trigger {
                blocked |= trigger.bit();
            }

            match m.mode {
                PlaybackMode::Once => {
                    if edge && slot.started.is_none() {
                        slot.started = Some(now);
                    }
                }
                PlaybackMode::RepeatWhileHeld => {
                    if !down {
                        slot.started = None;
                    } else if slot.started.is_none() {
                        slot.started = Some(now);
                    }
                }
                PlaybackMode::Toggle => {
                    if edge {
                        slot.toggled_on = !slot.toggled_on;
                        slot.started = slot.toggled_on.then_some(now);
                    }
                }
            }

            let Some(started) = slot.started else {
                continue;
            };
            let elapsed = now.saturating_duration_since(started).as_millis() as u64;
            // One cycle is the sequence plus the pause between repeats. Play
            // Once makes `repeat_count` passes; the looping modes repeat until
            // stopped.
            let cycle = (m.duration_ms() + m.repeat_delay_ms as u64).max(1);
            let pass = elapsed / cycle;
            let passes = m.repeat_count.max(1) as u64;
            if m.mode == PlaybackMode::Once && pass >= passes {
                slot.started = None;
                continue;
            }
            let (point, mask) = sequence_state_at(&m.steps, elapsed % cycle);
            if point.finished && m.mode == PlaybackMode::Once && pass + 1 == passes {
                slot.started = None;
                continue;
            }
            pressed |= mask;
        }

        // Blocked triggers are hidden first so a macro may still press them.
        for b in MacroButton::from_mask(blocked & !pressed) {
            b.set(output, false);
        }
        for b in MacroButton::from_mask(pressed) {
            b.set(output, true);
        }
    }

    /// Picks up library changes without producing output. Call it when no
    /// report arrived, so a new macro is ready before its trigger is pressed
    /// (and, with manual reload, whenever the owner adopts new settings).
    pub fn refresh(&mut self, physical: &ControllerState) {
        self.reload_if_changed(physical);
    }

    /// Manual reload: [`MacroRunner::process`] keeps the macros it has until
    /// [`MacroRunner::refresh`] is called.
    pub fn set_manual_reload(&mut self, manual: bool) {
        self.manual_reload = manual;
    }

    /// Whether the runner has the library's latest macros.
    pub fn is_current(&self) -> bool {
        self.generation == Some(self.library.generation())
    }

    fn reload_if_changed(&mut self, physical: &ControllerState) {
        let generation = self.library.generation();
        if self.generation == Some(generation) {
            return;
        }
        self.generation = Some(generation);
        if self.playing_seen.iter().any(|p| *p != 0) {
            self.playing_dirty = true;
        }
        self.playing_seen.iter_mut().for_each(|p| *p = 0);
        self.macros = self.library.get();
        self.hidden_triggers = self
            .macros
            .iter()
            .filter(|m| m.block_trigger && m.is_armed())
            .filter_map(|m| m.trigger)
            .fold(0, |mask, t| mask | t.bit());
        // Start from the current physical state so a trigger already held
        // during an edit or profile switch does not fire the macro by itself.
        self.slots = self
            .macros
            .iter()
            .map(|m| Slot::fresh(m, physical))
            .collect();
    }

    /// Triggers that macros hide from games, as a button mask: the input
    /// processing treats them as released, so a hidden trigger that is also
    /// remapped doesn't reach games as its remap either. Nothing is hidden
    /// while macros are suspended (recording). Allocation-free.
    pub fn hidden_triggers(&self) -> u32 {
        if self.library.is_suspended() {
            0
        } else {
            self.hidden_triggers
        }
    }

    /// When the macro output can next change with no new input: the next
    /// step boundary of a playing macro (a press or release, or the start of
    /// the next pass), or when a held trigger reaches its hold-to-activate
    /// time. `None` when nothing is playing or arming. The controller's reader
    /// wakes at this time instead of waiting for the next report, so steps
    /// land on time rather than up to one report late. Allocation-free.
    ///
    /// Counted from the latest [`MacroRunner::process`], not from the time
    /// of asking: a boundary that has passed since then is still due, and is
    /// returned (in the past) so the caller acts on it at once.
    pub fn next_change(&self) -> Option<Instant> {
        if self.library.is_suspended() {
            return None;
        }
        let now = self.evaluated_at?;
        let mut next: Option<Instant> = None;
        for (m, slot) in self.macros.iter().zip(&self.slots) {
            let at = if let Some(started) = slot.started {
                let elapsed = now.saturating_duration_since(started).as_millis() as u64;
                let cycle = (m.duration_ms() + m.repeat_delay_ms as u64).max(1);
                let into = elapsed % cycle;
                let boundary = next_boundary_after(&m.steps, into).unwrap_or(cycle);
                started + Duration::from_millis(elapsed - into + boundary)
            } else if slot.phase(m) == 1 {
                match slot.down_since {
                    Some(down) => down + Duration::from_millis(m.activation_ms as u64),
                    None => continue,
                }
            } else {
                continue;
            };
            next = Some(next.map_or(at, |n: Instant| n.min(at)));
        }
        next
    }

    /// A macro is playing or arming (hold to activate), so its output can
    /// change without new input.
    pub fn needs_ticks(&self) -> bool {
        self.macros
            .iter()
            .zip(&self.slots)
            .any(|(m, s)| s.phase(m) != 0)
    }

    /// Whether any macro is playing (as [`MacroRunner::playing`] is
    /// non-empty), without allocating: for checks on every idle tick.
    pub fn is_playing(&self) -> bool {
        self.slots.iter().any(|s| s.started.is_some())
    }

    /// IDs of macros currently playing (including toggled-on macros in their
    /// pause between repeats).
    pub fn playing(&self) -> Vec<String> {
        self.macros
            .iter()
            .zip(&self.slots)
            .filter(|(_, s)| s.started.is_some())
            .map(|(m, _)| m.id.clone())
            .collect()
    }

    /// Stops every macro immediately. A macro starts again only after its
    /// trigger has been released and pressed again.
    pub fn stop_all(&mut self) {
        for slot in &mut self.slots {
            slot.started = None;
            slot.toggled_on = false;
            slot.latched = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::{hold, release, sample, step};
    use std::time::Duration;

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    fn pressed(b: MacroButton) -> ControllerState {
        let mut s = ControllerState::default();
        b.set(&mut s, true);
        s
    }

    /// Runs one frame and returns the output.
    fn frame(r: &mut MacroRunner, physical: &ControllerState, now: Instant) -> ControllerState {
        let mut out = *physical;
        r.process(physical, &mut out, now);
        out
    }

    fn runner(macros: Vec<Macro>) -> (Arc<MacroLibrary>, MacroRunner) {
        let lib = Arc::new(MacroLibrary::new());
        lib.set(macros);
        let mut r = MacroRunner::new(lib.clone());
        // A real session starts with the controller at rest.
        let idle = ControllerState::default();
        r.process(&idle, &mut idle.clone(), Instant::now());
        (lib, r)
    }

    /// Cross 100 ms, wait 50, Circle 100 ms, wait 0  → total 250 ms.
    fn two_step(mode: PlaybackMode) -> Macro {
        let mut m = sample("m", Some(MacroButton::RightStick));
        m.steps = vec![
            step(&[MacroButton::South], 100, 50),
            step(&[MacroButton::East], 100, 0),
        ];
        m.mode = mode;
        m.repeat_delay_ms = 50;
        m
    }

    #[test]
    fn manual_reload_keeps_the_current_macros_until_refreshed() {
        let (lib, mut r) = runner(vec![two_step(PlaybackMode::Once)]);
        r.set_manual_reload(true);
        assert!(r.is_current());
        let t0 = Instant::now();
        let idle = ControllerState::default();
        // The library changes (as in the middle of a profile switch): until the
        // owner refreshes, the runner keeps running what it had.
        lib.set(vec![]);
        assert!(!r.is_current());
        frame(&mut r, &idle, t0);
        let out = frame(&mut r, &pressed(MacroButton::RightStick), at(t0, 10));
        assert!(
            out.buttons.south,
            "the old macro still runs: no half-applied change"
        );
        r.refresh(&idle);
        assert!(r.is_current());
        assert!(
            r.playing().is_empty(),
            "the refresh adopted the new (empty) library"
        );
        // Without manual reload, process() adopts changes by itself (unchanged default).
        let (lib, mut auto) = runner(vec![]);
        lib.set(vec![two_step(PlaybackMode::Once)]);
        frame(&mut auto, &idle, t0);
        let out = frame(&mut auto, &pressed(MacroButton::RightStick), at(t0, 10));
        assert!(out.buttons.south);
    }

    #[test]
    fn a_held_button_stays_down_across_later_actions_until_released() {
        use MacroButton::{LeftTrigger as L2, RightTrigger as R2};
        // Hold L2, tap R2 twice, release L2.
        let steps = vec![
            hold(&[L2], 50),
            step(&[R2], 40, 30),
            step(&[R2], 40, 30),
            release(&[L2], 20),
        ];
        let mask = |ms| sequence_state_at(&steps, ms).1;
        let (l2, r2) = (L2.bit(), R2.bit());
        assert_eq!(mask(0), l2, "the hold presses at once");
        assert_eq!(mask(49), l2);
        assert_eq!(mask(50), l2 | r2, "first tap while L2 stays down");
        assert_eq!(mask(95), l2, "between the taps only L2");
        assert_eq!(mask(120), l2 | r2, "second tap");
        assert_eq!(mask(190), 0, "released");
        assert!(sequence_state_at(&steps, 210).0.finished);
        assert_eq!(
            sequence_state_at(&steps, 0).0,
            SequencePoint {
                step: Some(0),
                pressed: true,
                finished: false
            }
        );
        // A hold never released ends with the pass.
        let open = vec![hold(&[L2], 100)];
        assert_eq!(sequence_state_at(&open, 99).1, l2);
        assert_eq!(sequence_state_at(&open, 100).1, 0);
    }

    #[test]
    fn hold_and_release_play_through_the_runner_and_never_stick() {
        use MacroButton::{LeftTrigger as L2, RightTrigger as R2};
        let mut m = sample("ads", Some(MacroButton::RightStick));
        m.steps = vec![hold(&[L2], 100), step(&[R2], 50, 50), release(&[L2], 0)];
        let (lib, mut r) = runner(vec![m]);
        let t0 = Instant::now();
        let trig = pressed(MacroButton::RightStick);
        let o = frame(&mut r, &trig, t0);
        assert!(
            o.left_trigger.digital || o.left_trigger.value > 0.5,
            "L2 held from the start"
        );
        let o = frame(&mut r, &trig, at(t0, 120));
        assert!(
            (o.left_trigger.value > 0.5) && o.right_trigger.value > 0.5,
            "R2 tapped while L2 stays down"
        );
        let o = frame(&mut r, &trig, at(t0, 160));
        assert!(o.left_trigger.value > 0.5 && o.right_trigger.value < 0.5);
        let o = frame(&mut r, &ControllerState::default(), at(t0, 300));
        assert!(
            o.left_trigger.value < 0.5 && o.right_trigger.value < 0.5,
            "released at the end"
        );
        // Removing the macro mid-hold releases L2 at once (nothing is stored but the output).
        let o = frame(&mut r, &trig, at(t0, 400));
        assert!(o.left_trigger.value > 0.5, "started again");
        lib.set(vec![]);
        let o = frame(&mut r, &trig, at(t0, 420));
        assert!(
            o.left_trigger.value < 0.5 && !o.buttons.south,
            "a removed macro leaves nothing pressed"
        );
    }

    #[test]
    fn play_once_with_a_repeat_count_plays_that_many_times() {
        let mut m = sample("x", Some(MacroButton::RightStick));
        m.steps = vec![step(&[MacroButton::South], 40, 10)];
        m.repeat_delay_ms = 50;
        m.repeat_count = 3; // cycle = 40 + 10 + 50 = 100 ms
        let (_lib, mut r) = runner(vec![m]);
        let t0 = Instant::now();
        let trig = pressed(MacroButton::RightStick);
        let idle = ControllerState::default();
        let down = |r: &mut MacroRunner, ms| frame(r, &idle, at(t0, ms)).buttons.south;
        frame(&mut r, &trig, t0);
        assert!(down(&mut r, 20), "pass 1");
        assert!(!down(&mut r, 60), "pause between repeats");
        assert!(down(&mut r, 120), "pass 2");
        assert!(down(&mut r, 220), "pass 3");
        assert!(!down(&mut r, 260));
        assert!(!down(&mut r, 330), "no 4th pass");
        assert!(r.playing().is_empty(), "finished");
    }

    #[test]
    fn run_states_report_arming_running_and_stopped() {
        let mut m = two_step(PlaybackMode::Once);
        m.activation_ms = 200;
        let (_lib, mut r) = runner(vec![m]);
        r.take_playing_changed();
        let t0 = Instant::now();
        let trig = pressed(MacroButton::RightStick);
        frame(&mut r, &trig, t0);
        assert!(r.take_playing_changed(), "arming is a change");
        let runs = r.runs(t0, 1_000_000);
        assert_eq!(
            runs,
            vec![MacroRun {
                id: "m".into(),
                state: RunState::Arming,
                since_ms: 1_000_000
            }]
        );
        frame(&mut r, &trig, at(t0, 100));
        assert!(
            !r.take_playing_changed(),
            "still arming: nothing to publish"
        );
        frame(&mut r, &trig, at(t0, 210));
        assert!(r.take_playing_changed());
        let runs = r.runs(at(t0, 250), 2_000_000);
        assert_eq!(runs[0].state, RunState::Running);
        assert_eq!(runs[0].since_ms, 2_000_000 - 40, "started 40 ms before");
        // A tap released before the hold time is reached: back to idle.
        let idle = ControllerState::default();
        frame(&mut r, &idle, at(t0, 1000));
        r.take_playing_changed();
        assert!(r.runs(at(t0, 1000), 0).is_empty());
    }

    #[test]
    fn sequence_timeline() {
        let steps = vec![
            step(&[MacroButton::South], 100, 50),
            step(&[MacroButton::East], 100, 0),
        ];
        assert_eq!(
            sequence_at(&steps, 0),
            SequencePoint {
                step: Some(0),
                pressed: true,
                finished: false
            }
        );
        assert!(sequence_at(&steps, 99).pressed);
        assert_eq!(
            sequence_at(&steps, 100),
            SequencePoint {
                step: Some(0),
                pressed: false,
                finished: false
            }
        );
        assert_eq!(
            sequence_at(&steps, 150),
            SequencePoint {
                step: Some(1),
                pressed: true,
                finished: false
            }
        );
        assert!(sequence_at(&steps, 250).finished);
        assert!(sequence_at(&[], 0).finished);
    }

    fn hold_to_activate(mode: PlaybackMode) -> Macro {
        let mut m = two_step(mode);
        m.activation_ms = 300;
        m
    }

    #[test]
    fn hold_to_activate_once_plays_only_after_the_hold() {
        let (_lib, mut r) = runner(vec![hold_to_activate(PlaybackMode::Once)]);
        let t0 = Instant::now();
        let held = pressed(MacroButton::RightStick);
        assert!(!frame(&mut r, &held, t0).buttons.south, "not on press");
        assert!(
            !frame(&mut r, &held, at(t0, 299)).buttons.south,
            "not before 300 ms"
        );
        assert!(
            frame(&mut r, &held, at(t0, 300)).buttons.south,
            "plays once held 300 ms"
        );
        // Keeps playing to the end like any Once macro, then stops.
        let idle = ControllerState::default();
        assert!(frame(&mut r, &idle, at(t0, 360)).buttons.south);
        assert!(
            !frame(&mut r, &idle, at(t0, 700)).buttons.south
                && !frame(&mut r, &idle, at(t0, 700)).buttons.east
        );
    }

    #[test]
    fn a_quick_tap_does_nothing_with_hold_to_activate() {
        for mode in [
            PlaybackMode::Once,
            PlaybackMode::RepeatWhileHeld,
            PlaybackMode::Toggle,
        ] {
            let (_lib, mut r) = runner(vec![hold_to_activate(mode)]);
            let t0 = Instant::now();
            frame(&mut r, &pressed(MacroButton::RightStick), t0);
            let idle = ControllerState::default();
            for ms in [150, 400, 800] {
                let out = frame(&mut r, &idle, at(t0, ms));
                assert!(
                    !out.buttons.south && !out.buttons.east,
                    "{mode:?} at {ms} ms"
                );
            }
            assert!(r.playing().is_empty(), "{mode:?}");
        }
    }

    #[test]
    fn hold_to_activate_repeat_starts_after_the_hold_and_stops_on_release() {
        let (_lib, mut r) = runner(vec![hold_to_activate(PlaybackMode::RepeatWhileHeld)]);
        let t0 = Instant::now();
        let held = pressed(MacroButton::RightStick);
        frame(&mut r, &held, t0);
        assert!(!frame(&mut r, &held, at(t0, 200)).buttons.south);
        assert!(frame(&mut r, &held, at(t0, 310)).buttons.south);
        let out = frame(&mut r, &ControllerState::default(), at(t0, 320));
        assert!(
            !out.buttons.south && !out.buttons.east,
            "release stops at once"
        );
        assert!(r.playing().is_empty());
    }

    #[test]
    fn hold_to_activate_toggle_needs_a_long_press_each_way() {
        let (_lib, mut r) = runner(vec![hold_to_activate(PlaybackMode::Toggle)]);
        let t0 = Instant::now();
        let held = pressed(MacroButton::RightStick);
        let idle = ControllerState::default();
        frame(&mut r, &held, t0);
        frame(&mut r, &held, at(t0, 300)); // long press: on
        frame(&mut r, &idle, at(t0, 320));
        assert_eq!(r.playing().len(), 1, "toggled on");
        frame(&mut r, &held, at(t0, 400)); // quick tap: still on
        frame(&mut r, &idle, at(t0, 450));
        assert_eq!(r.playing().len(), 1, "a tap doesn't toggle off");
        frame(&mut r, &held, at(t0, 500)); // long press: off
        frame(&mut r, &held, at(t0, 800));
        frame(&mut r, &idle, at(t0, 820));
        assert!(r.playing().is_empty(), "toggled off");
        let out = frame(&mut r, &idle, at(t0, 900));
        assert!(
            !out.buttons.south && !out.buttons.east,
            "nothing left pressed"
        );
    }

    #[test]
    fn stop_all_during_a_hold_needs_a_fresh_press() {
        let (lib, mut r) = runner(vec![hold_to_activate(PlaybackMode::RepeatWhileHeld)]);
        let t0 = Instant::now();
        let held = pressed(MacroButton::RightStick);
        frame(&mut r, &held, t0);
        frame(&mut r, &held, at(t0, 310));
        lib.request_stop_all();
        let out = frame(&mut r, &held, at(t0, 320));
        assert!(!out.buttons.south && r.playing().is_empty());
        assert!(
            !frame(&mut r, &held, at(t0, 900)).buttons.south,
            "still held: stays stopped"
        );
    }

    #[test]
    fn play_once_runs_full_sequence_even_after_release() {
        let t0 = Instant::now();
        let (_, mut r) = runner(vec![two_step(PlaybackMode::Once)]);
        let idle = ControllerState::default();
        let trig = pressed(MacroButton::RightStick);

        frame(&mut r, &idle, t0);
        let out = frame(&mut r, &trig, at(t0, 0));
        assert!(out.buttons.south, "first step pressed immediately");
        assert!(!out.buttons.right_stick, "trigger hidden from output");
        let out = frame(&mut r, &idle, at(t0, 120)); // released trigger
        assert!(!out.buttons.south && !out.buttons.east, "in the wait");
        let out = frame(&mut r, &idle, at(t0, 160));
        assert!(out.buttons.east);
        assert_eq!(r.playing(), vec!["m".to_string()]);
        let out = frame(&mut r, &idle, at(t0, 260));
        assert_eq!(out, idle, "finished: nothing pressed");
        assert!(r.playing().is_empty());
    }

    #[test]
    fn play_once_ignores_presses_while_playing_and_replays_after() {
        let t0 = Instant::now();
        let (_, mut r) = runner(vec![two_step(PlaybackMode::Once)]);
        let idle = ControllerState::default();
        let trig = pressed(MacroButton::RightStick);
        frame(&mut r, &trig, t0);
        frame(&mut r, &idle, at(t0, 50));
        frame(&mut r, &trig, at(t0, 60)); // second press mid-sequence: ignored
        assert!(
            frame(&mut r, &trig, at(t0, 160)).buttons.east,
            "original timing kept"
        );
        frame(&mut r, &idle, at(t0, 300));
        assert!(
            frame(&mut r, &trig, at(t0, 310)).buttons.south,
            "replays on next press"
        );
    }

    #[test]
    fn repeat_while_held_loops_and_stops_on_release() {
        let t0 = Instant::now();
        let (_, mut r) = runner(vec![two_step(PlaybackMode::RepeatWhileHeld)]);
        let trig = pressed(MacroButton::RightStick);
        assert!(frame(&mut r, &trig, t0).buttons.south);
        // Cycle = 250 + 50 repeat pause = 300 ms.
        assert!(
            !frame(&mut r, &trig, at(t0, 270)).buttons.south,
            "repeat pause"
        );
        assert!(
            frame(&mut r, &trig, at(t0, 310)).buttons.south,
            "second pass"
        );
        let out = frame(&mut r, &ControllerState::default(), at(t0, 320));
        assert_eq!(out, ControllerState::default(), "release stops at once");
        assert!(r.playing().is_empty());
    }

    #[test]
    fn toggle_starts_and_stops_on_presses() {
        let t0 = Instant::now();
        let (_, mut r) = runner(vec![two_step(PlaybackMode::Toggle)]);
        let idle = ControllerState::default();
        let trig = pressed(MacroButton::RightStick);
        frame(&mut r, &trig, t0);
        frame(&mut r, &idle, at(t0, 30));
        assert!(
            frame(&mut r, &idle, at(t0, 610)).buttons.south,
            "still looping (3rd pass)"
        );
        frame(&mut r, &trig, at(t0, 700)); // toggle off
        assert_eq!(frame(&mut r, &idle, at(t0, 710)), idle);
        assert!(r.playing().is_empty());
    }

    #[test]
    fn disabled_unassigned_or_empty_macros_do_nothing() {
        let t0 = Instant::now();
        let mut disabled = two_step(PlaybackMode::Once);
        disabled.enabled = false;
        let unassigned = sample("u", None);
        let mut empty = sample("e", Some(MacroButton::LeftStick));
        empty.steps.clear();
        let (_, mut r) = runner(vec![disabled, unassigned, empty]);
        for b in [MacroButton::RightStick, MacroButton::LeftStick] {
            let s = pressed(b);
            assert_eq!(
                frame(&mut r, &s, t0),
                s,
                "disabled macro must pass input through"
            );
        }
    }

    #[test]
    fn block_trigger_can_be_turned_off() {
        let t0 = Instant::now();
        let mut m = two_step(PlaybackMode::Once);
        m.block_trigger = false;
        let (_, mut r) = runner(vec![m]);
        let out = frame(&mut r, &pressed(MacroButton::RightStick), t0);
        assert!(out.buttons.right_stick && out.buttons.south);
    }

    #[test]
    fn trigger_held_when_runner_starts_does_not_fire() {
        let lib = Arc::new(MacroLibrary::new());
        lib.set(vec![two_step(PlaybackMode::Once)]);
        let mut r = MacroRunner::new(lib);
        let t0 = Instant::now();
        let trig = pressed(MacroButton::RightStick);
        assert!(!frame(&mut r, &trig, t0).buttons.south);
        frame(&mut r, &ControllerState::default(), at(t0, 10));
        assert!(frame(&mut r, &trig, at(t0, 20)).buttons.south);
    }

    #[test]
    fn library_update_stops_playback_and_needs_fresh_press() {
        let t0 = Instant::now();
        let (lib, mut r) = runner(vec![two_step(PlaybackMode::RepeatWhileHeld)]);
        let trig = pressed(MacroButton::RightStick);
        assert!(frame(&mut r, &trig, t0).buttons.south);
        let mut once = two_step(PlaybackMode::Once);
        once.steps[0].buttons = vec![MacroButton::North];
        lib.set(vec![once]);
        // Trigger still held across the update: must not auto-fire.
        let out = frame(&mut r, &trig, at(t0, 10));
        assert!(!out.buttons.north && !out.buttons.south);
        frame(&mut r, &ControllerState::default(), at(t0, 20));
        assert!(frame(&mut r, &trig, at(t0, 30)).buttons.north);
    }

    #[test]
    fn reload_while_held_requires_release_and_fresh_press_in_every_mode() {
        // A profile switch reloads the macros. A trigger still held must not
        // restart a Repeat While Held (or any) macro by itself.
        for mode in [
            PlaybackMode::RepeatWhileHeld,
            PlaybackMode::Toggle,
            PlaybackMode::Once,
        ] {
            let t0 = Instant::now();
            let (lib, mut r) = runner(vec![two_step(mode)]);
            let trig = pressed(MacroButton::RightStick);
            assert!(frame(&mut r, &trig, t0).buttons.south, "{mode:?} starts");
            lib.set(vec![two_step(mode)]); // same macro, new generation
            for ms in [10, 120, 310, 620] {
                let out = frame(&mut r, &trig, at(t0, ms));
                assert!(
                    !out.buttons.south,
                    "{mode:?}: no restart while held at {ms} ms"
                );
                assert!(!out.buttons.right_stick, "{mode:?}: trigger stays hidden");
            }
            assert!(r.playing().is_empty(), "{mode:?}");
            frame(&mut r, &ControllerState::default(), at(t0, 700));
            assert!(
                frame(&mut r, &trig, at(t0, 710)).buttons.south,
                "{mode:?}: fresh press starts it"
            );
        }
    }

    /// Uneven "recorded" timing, then edited: playback follows the edited
    /// values exactly (to the millisecond of each frame) in every mode.
    #[test]
    fn edited_timing_is_played_exactly_in_every_mode() {
        let recorded = || {
            let mut m = sample("rec", Some(MacroButton::RightStick));
            m.steps = vec![
                step(&[MacroButton::South], 87, 143),
                step(&[MacroButton::East], 112, 0),
            ];
            m.repeat_delay_ms = 0;
            m
        };
        // Edit after recording: Cross 40 ms, wait 60; Circle 30 ms; repeat pause 20.
        let mut edited = recorded();
        edited.steps[0].hold_ms = 40;
        edited.steps[0].delay_after_ms = 60;
        edited.steps[1].hold_ms = 30;
        edited.repeat_delay_ms = 20;
        assert_eq!(edited.duration_ms(), 130);

        let trig = pressed(MacroButton::RightStick);
        let idle = ControllerState::default();
        // (time ms, Cross, Circle). Cycle = 130 + 20 = 150 ms.
        let expect: [(u64, bool, bool); 9] = [
            (0, true, false),
            (39, true, false),
            (40, false, false), // released after exactly 40 ms
            (99, false, false),
            (100, false, true), // Circle starts after the 60 ms wait
            (129, false, true),
            (130, false, false), // released after 30 ms
            (149, false, false), // repeat pause
            (150, true, false),  // next repeat (looping modes)
        ];
        for mode in [
            PlaybackMode::RepeatWhileHeld,
            PlaybackMode::Toggle,
            PlaybackMode::Once,
        ] {
            let mut m = edited.clone();
            m.mode = mode;
            let t0 = Instant::now();
            let (_, mut r) = runner(vec![m]);
            for (ms, cross, circle) in expect {
                let input = if mode == PlaybackMode::RepeatWhileHeld || ms == 0 {
                    &trig
                } else {
                    &idle
                };
                let out = frame(&mut r, input, at(t0, ms));
                let looping = mode != PlaybackMode::Once;
                let (cross, circle) = if ms >= 150 && !looping {
                    (false, false)
                } else {
                    (cross, circle)
                };
                assert_eq!(
                    (out.buttons.south, out.buttons.east),
                    (cross, circle),
                    "{mode:?} at {ms} ms"
                );
            }
        }
        // The unedited recording keeps its own timing.
        let t0 = Instant::now();
        let mut m = recorded();
        m.mode = PlaybackMode::RepeatWhileHeld;
        let (_, mut r) = runner(vec![m]);
        assert!(
            frame(&mut r, &trig, t0).buttons.south,
            "starts on the trigger"
        );
        assert!(frame(&mut r, &trig, at(t0, 86)).buttons.south);
        assert!(!frame(&mut r, &trig, at(t0, 87)).buttons.south);
        assert!(frame(&mut r, &trig, at(t0, 230)).buttons.east);
    }

    #[test]
    fn playing_changes_are_reported_once_and_match_playing() {
        let t0 = Instant::now();
        let (lib, mut r) = runner(vec![two_step(PlaybackMode::RepeatWhileHeld)]);
        assert!(!r.take_playing_changed(), "idle: nothing to report");
        let trig = pressed(MacroButton::RightStick);
        frame(&mut r, &trig, t0);
        assert!(r.take_playing_changed(), "started");
        assert_eq!(r.playing(), vec!["m".to_string()]);
        for ms in [10, 120, 270, 310] {
            frame(&mut r, &trig, at(t0, ms));
            assert!(
                !r.take_playing_changed(),
                "still playing at {ms} ms (incl. repeat pause)"
            );
        }
        frame(&mut r, &ControllerState::default(), at(t0, 320));
        assert!(r.take_playing_changed(), "stopped on release");
        assert!(r.playing().is_empty());
        // A reload that discards a playing macro is reported too.
        frame(&mut r, &ControllerState::default(), at(t0, 330));
        frame(&mut r, &trig, at(t0, 340));
        assert!(r.take_playing_changed());
        lib.set(vec![two_step(PlaybackMode::RepeatWhileHeld)]);
        frame(&mut r, &trig, at(t0, 350));
        assert!(r.take_playing_changed(), "reload stopped it");
        assert!(r.playing().is_empty());
        assert!(!r.take_playing_changed());
    }

    #[test]
    fn suspension_stops_everything() {
        let t0 = Instant::now();
        let (lib, mut r) = runner(vec![two_step(PlaybackMode::Toggle)]);
        let trig = pressed(MacroButton::RightStick);
        frame(&mut r, &trig, t0);
        lib.set_suspended(true);
        let out = frame(&mut r, &trig, at(t0, 5));
        assert_eq!(
            out, trig,
            "pass-through while suspended, trigger not hidden"
        );
        assert!(r.playing().is_empty());
        lib.set_suspended(false);
        assert!(
            !frame(&mut r, &trig, at(t0, 10)).buttons.south,
            "held trigger is not a new press"
        );
    }

    #[test]
    fn several_macros_combine_and_chords_press_together() {
        let t0 = Instant::now();
        let mut a = two_step(PlaybackMode::Once);
        a.steps = vec![step(
            &[MacroButton::LeftShoulder, MacroButton::RightShoulder],
            100,
            0,
        )];
        let mut b = sample("b", Some(MacroButton::LeftStick));
        b.steps = vec![step(&[MacroButton::DpadUp], 100, 0)];
        let (_, mut r) = runner(vec![a, b]);
        let mut both = pressed(MacroButton::RightStick);
        MacroButton::LeftStick.set(&mut both, true);
        let out = frame(&mut r, &both, t0);
        assert!(out.buttons.left_shoulder && out.buttons.right_shoulder && out.dpad.up());
        assert!(!out.buttons.left_stick && !out.buttons.right_stick);
        assert_eq!(r.playing().len(), 2);
    }

    #[test]
    fn stop_request_cancels_toggled_and_held_macros() {
        let t0 = Instant::now();
        let mut held = two_step(PlaybackMode::RepeatWhileHeld);
        held.id = "held".into();
        held.trigger = Some(MacroButton::LeftStick);
        let (lib, mut r) = runner(vec![two_step(PlaybackMode::Toggle), held]);
        let mut both = pressed(MacroButton::RightStick);
        MacroButton::LeftStick.set(&mut both, true);
        frame(&mut r, &both, t0);
        assert_eq!(r.playing().len(), 2);
        lib.request_stop_all();
        // Trigger still held: nothing restarts until it is pressed again.
        let out = frame(&mut r, &both, at(t0, 5));
        assert!(!out.buttons.south, "no macro output after stop");
        assert!(r.playing().is_empty());
        frame(&mut r, &ControllerState::default(), at(t0, 10));
        assert!(
            frame(&mut r, &pressed(MacroButton::RightStick), at(t0, 20))
                .buttons
                .south,
            "can start again"
        );
    }

    // ---- Reliability (Phase 3 audit) ----------------------------------------

    /// Physical state with these triggers held.
    fn held(buttons: &[MacroButton]) -> ControllerState {
        let mut s = ControllerState::default();
        for b in buttons {
            b.set(&mut s, true);
        }
        s
    }

    #[test]
    fn a_macro_never_releases_a_button_another_macro_holds() {
        let t0 = Instant::now();
        // A holds Cross for 1 s, then releases it. B taps Cross 100 ms at a
        // time, starting later and ending earlier.
        let mut a = sample("a", Some(MacroButton::LeftStick));
        a.steps = vec![
            hold(&[MacroButton::South], 1000),
            release(&[MacroButton::South], 0),
        ];
        let mut b = sample("b", Some(MacroButton::RightStick));
        b.steps = vec![step(&[MacroButton::South], 100, 0)];
        let (_, mut r) = runner(vec![a, b]);
        let both = held(&[MacroButton::LeftStick, MacroButton::RightStick]);
        let only_a = held(&[MacroButton::LeftStick]);
        assert!(frame(&mut r, &only_a, t0).buttons.south, "A holds Cross");
        assert!(
            frame(&mut r, &both, at(t0, 200)).buttons.south,
            "B starts tapping too"
        );
        // B's tap ends at 300 ms: Cross stays down because A still holds it.
        assert!(
            frame(&mut r, &only_a, at(t0, 350)).buttons.south,
            "B ending doesn't release A's hold"
        );
        assert_eq!(r.playing(), vec!["a".to_owned()]);
        // A releases at 1000 ms while B taps again: B's press survives A's release.
        frame(&mut r, &held(&[]), at(t0, 400));
        assert!(frame(&mut r, &both, at(t0, 990)).buttons.south);
        assert!(
            frame(&mut r, &both, at(t0, 1010)).buttons.south,
            "A's release step doesn't release B's press"
        );
        // Both finished: nothing left held.
        assert!(!frame(&mut r, &held(&[]), at(t0, 1200)).buttons.south);
        assert!(!r.is_playing());
    }

    #[test]
    fn stopping_one_macro_leaves_the_others_playing() {
        let t0 = Instant::now();
        let mut a = two_step(PlaybackMode::RepeatWhileHeld);
        a.id = "a".into();
        a.trigger = Some(MacroButton::LeftStick);
        let mut b = sample("b", Some(MacroButton::RightStick));
        b.mode = PlaybackMode::Toggle;
        b.steps = vec![step(&[MacroButton::DpadUp], 100, 50)];
        let (_, mut r) = runner(vec![a, b]);
        // B toggled on, A held.
        frame(&mut r, &held(&[MacroButton::RightStick]), t0);
        let out = frame(&mut r, &held(&[MacroButton::LeftStick]), at(t0, 10));
        assert!(out.buttons.south && out.dpad.up());
        // A's trigger released: A stops at once, B keeps going.
        let out = frame(&mut r, &held(&[]), at(t0, 20));
        assert!(!out.buttons.south, "A stopped");
        assert!(out.dpad.up(), "B unaffected");
        assert_eq!(r.playing(), vec!["b".to_owned()]);
    }

    #[test]
    fn repeat_while_held_survives_rapid_press_release_cycles() {
        // Pressed and released on alternate frames 500 times (a frame every
        // 4 ms, the USB report pace): output follows the trigger exactly and
        // nothing is left held after the last release.
        let t0 = Instant::now();
        let (_, mut r) = runner(vec![two_step(PlaybackMode::RepeatWhileHeld)]);
        let down = pressed(MacroButton::RightStick);
        let up = ControllerState::default();
        for i in 0..1000u64 {
            let press = i % 2 == 0;
            let out = frame(&mut r, if press { &down } else { &up }, at(t0, i * 4));
            assert_eq!(out.buttons.south, press, "frame {i}");
            assert!(!out.buttons.right_stick, "trigger stays hidden");
            assert_eq!(r.is_playing(), press, "frame {i}");
        }
        assert_eq!(frame(&mut r, &up, at(t0, 4004)), up);
    }

    #[test]
    fn toggle_held_down_for_a_long_time_toggles_once() {
        let t0 = Instant::now();
        let (_, mut r) = runner(vec![two_step(PlaybackMode::Toggle)]);
        let down = pressed(MacroButton::RightStick);
        frame(&mut r, &down, t0);
        // 10 s held: still on, never toggled back off.
        for ms in (4..10_000).step_by(4) {
            frame(&mut r, &down, at(t0, ms));
            assert!(r.is_playing(), "still on at {ms} ms");
        }
        frame(&mut r, &ControllerState::default(), at(t0, 10_004));
        assert!(r.is_playing(), "release doesn't toggle");
        frame(&mut r, &down, at(t0, 10_008));
        assert!(!r.is_playing(), "the second press turns it off");
        assert!(!frame(&mut r, &down, at(t0, 10_012)).buttons.south);
    }

    #[test]
    fn long_running_repeat_has_no_timing_drift() {
        // Cycle = 250 ms sequence + 50 ms pause = 300 ms. After an hour of
        // repeating, each pass still starts exactly on a 300 ms boundary:
        // Cross is down 0–100 ms into a pass, Circle 150–250, nothing 250–300.
        let t0 = Instant::now();
        let (_, mut r) = runner(vec![two_step(PlaybackMode::RepeatWhileHeld)]);
        let down = pressed(MacroButton::RightStick);
        frame(&mut r, &down, t0);
        let hour = 3_600_000u64;
        for pass in [1u64, 1_000, hour / 300 - 1, hour / 300] {
            let base = pass * 300;
            let o = frame(&mut r, &down, at(t0, base + 1));
            assert!(
                o.buttons.south && !o.buttons.east,
                "pass {pass}: Cross at +1 ms"
            );
            let o = frame(&mut r, &down, at(t0, base + 99));
            assert!(o.buttons.south, "pass {pass}: Cross still at +99 ms");
            let o = frame(&mut r, &down, at(t0, base + 100));
            assert!(!o.buttons.south, "pass {pass}: released at +100 ms");
            let o = frame(&mut r, &down, at(t0, base + 150));
            assert!(o.buttons.east, "pass {pass}: Circle at +150 ms");
            let o = frame(&mut r, &down, at(t0, base + 260));
            assert!(!o.buttons.south && !o.buttons.east, "pass {pass}: pause");
        }
    }

    #[test]
    fn stop_all_also_ends_a_play_once_macro_mid_sequence() {
        let t0 = Instant::now();
        let mut m = two_step(PlaybackMode::Once);
        m.repeat_count = 5;
        let (lib, mut r) = runner(vec![m]);
        frame(&mut r, &pressed(MacroButton::RightStick), t0);
        frame(&mut r, &ControllerState::default(), at(t0, 10));
        assert!(
            frame(&mut r, &ControllerState::default(), at(t0, 50))
                .buttons
                .south
        );
        lib.request_stop_all();
        let idle = ControllerState::default();
        assert_eq!(
            frame(&mut r, &idle, at(t0, 60)),
            idle,
            "nothing pressed after Stop All"
        );
        assert!(!r.is_playing());
        assert_eq!(
            frame(&mut r, &idle, at(t0, 400)),
            idle,
            "and it doesn't resume"
        );
    }

    #[test]
    fn hidden_triggers_list_armed_macros_that_hide_their_trigger() {
        let mut a = two_step(PlaybackMode::Once); // R3, hides its trigger
        a.id = "a".into();
        let mut b = sample("b", Some(MacroButton::LeftStick));
        b.block_trigger = false; // L3 stays visible
        let mut c = sample("c", Some(MacroButton::North));
        c.enabled = false; // off: hides nothing
        let (lib, r) = runner(vec![a, b, c]);
        assert_eq!(r.hidden_triggers(), MacroButton::RightStick.bit());
        lib.set_suspended(true);
        assert_eq!(r.hidden_triggers(), 0, "nothing hidden while recording");
        lib.set_suspended(false);
        assert_eq!(r.hidden_triggers(), MacroButton::RightStick.bit());
    }

    #[test]
    fn boundaries_within_a_pass() {
        // Cross 100 ms, wait 50, Circle 100 ms, wait 0 → 100, 150, 250.
        let steps = two_step(PlaybackMode::Once).steps;
        assert_eq!(next_boundary_after(&steps, 0), Some(100));
        assert_eq!(next_boundary_after(&steps, 99), Some(100));
        assert_eq!(next_boundary_after(&steps, 100), Some(150));
        assert_eq!(next_boundary_after(&steps, 150), Some(250));
        assert_eq!(next_boundary_after(&steps, 250), None);
        // Hold and release actions change output only at their waits' ends.
        let hr = vec![
            hold(&[MacroButton::West], 40),
            release(&[MacroButton::West], 10),
        ];
        assert_eq!(next_boundary_after(&hr, 0), Some(40));
        assert_eq!(next_boundary_after(&hr, 40), Some(50));
    }

    #[test]
    fn next_change_is_each_press_and_release_of_every_playing_macro() {
        let t0 = Instant::now();
        // Repeat While Held: 250 ms sequence + 50 ms pause = 300 ms cycle.
        let (_, mut r) = runner(vec![two_step(PlaybackMode::RepeatWhileHeld)]);
        assert_eq!(r.next_change(), None, "nothing playing");
        assert!(!r.needs_ticks());
        let down = pressed(MacroButton::RightStick);
        frame(&mut r, &down, t0);
        assert!(r.needs_ticks());
        for (now, next) in [
            (0, 100),
            (1, 100),
            (100, 150),
            (149, 150),
            (150, 250),
            (250, 300),
            (299, 300),
            (300, 400),
            (3_600_150, 3_600_250),
        ] {
            frame(&mut r, &down, at(t0, now));
            assert_eq!(r.next_change(), Some(at(t0, next)), "at {now} ms");
        }
        // Every boundary it names is a real change of output.
        let (_, mut r) = runner(vec![two_step(PlaybackMode::RepeatWhileHeld)]);
        let mut t = 0u64;
        let mut prev = frame(&mut r, &down, at(t0, 0));
        for _ in 0..12 {
            let next = r.next_change().unwrap();
            let ms = next.duration_since(t0).as_millis() as u64;
            let before = frame(&mut r, &down, at(t0, ms - 1));
            assert_eq!(before, prev, "no change before {ms} ms");
            let after = frame(&mut r, &down, next);
            assert_ne!(after, before, "a change at {ms} ms");
            prev = after;
            t = ms;
        }
        frame(&mut r, &ControllerState::default(), at(t0, t + 1));
        assert_eq!(r.next_change(), None, "released: nothing to wake for");
    }

    #[test]
    fn a_boundary_passed_since_the_last_evaluation_is_still_due() {
        // A frame just before a boundary changes nothing; asking afterwards,
        // once the boundary has passed, must still name it, not the next one.
        let t0 = Instant::now();
        let (_, mut r) = runner(vec![two_step(PlaybackMode::RepeatWhileHeld)]);
        let down = pressed(MacroButton::RightStick);
        frame(&mut r, &down, t0);
        frame(&mut r, &down, at(t0, 99)); // Cross still down
        assert_eq!(
            r.next_change(),
            Some(at(t0, 100)),
            "the release at 100 ms is still due"
        );
    }

    #[test]
    fn next_change_covers_hold_to_activate_and_the_soonest_macro() {
        let t0 = Instant::now();
        let mut slow = hold_to_activate(PlaybackMode::Once); // 300 ms on R3
        slow.id = "slow".into();
        let mut fast = sample("fast", Some(MacroButton::LeftStick));
        fast.steps = vec![step(&[MacroButton::DpadUp], 30, 0)];
        let (lib, mut r) = runner(vec![slow, fast]);
        let mut both = pressed(MacroButton::RightStick);
        frame(&mut r, &both, t0);
        frame(&mut r, &both, at(t0, 10));
        assert_eq!(
            r.next_change(),
            Some(at(t0, 300)),
            "arming: wake when the hold is long enough"
        );
        assert!(r.needs_ticks());
        MacroButton::LeftStick.set(&mut both, true);
        frame(&mut r, &both, at(t0, 100));
        assert_eq!(r.next_change(), Some(at(t0, 130)), "the soonest of the two");
        lib.set_suspended(true);
        assert_eq!(r.next_change(), None, "nothing while recording");
    }

    #[test]
    fn stop_all_on_the_exact_frame_of_a_press_presses_nothing() {
        // Cross is due again at 300 ms (next pass). Stop All arrives in that
        // very frame: the press must not appear, not even for one frame.
        let t0 = Instant::now();
        let (lib, mut r) = runner(vec![two_step(PlaybackMode::RepeatWhileHeld)]);
        let down = pressed(MacroButton::RightStick);
        frame(&mut r, &down, t0);
        assert!(!frame(&mut r, &down, at(t0, 299)).buttons.south);
        lib.request_stop_all();
        let out = frame(&mut r, &down, at(t0, 300));
        assert!(!out.buttons.south, "no press on the cancelled frame");
        assert!(!out.buttons.right_stick, "trigger still hidden while held");
        assert!(!r.is_playing());
        assert_eq!(r.next_change(), None, "nothing scheduled after Stop All");
        // And at the exact frame a release is due, Stop All releases too.
        let (lib, mut r) = runner(vec![two_step(PlaybackMode::RepeatWhileHeld)]);
        frame(&mut r, &down, t0);
        assert!(frame(&mut r, &down, at(t0, 99)).buttons.south);
        lib.request_stop_all();
        assert!(!frame(&mut r, &down, at(t0, 100)).buttons.south);
    }

    #[test]
    fn is_playing_matches_playing() {
        let t0 = Instant::now();
        let (_, mut r) = runner(vec![two_step(PlaybackMode::Toggle)]);
        assert!(!r.is_playing() && r.playing().is_empty());
        frame(&mut r, &pressed(MacroButton::RightStick), t0);
        assert!(r.is_playing() && r.playing().len() == 1);
        r.stop_all();
        assert!(!r.is_playing() && r.playing().is_empty());
    }

    #[test]
    fn stop_all_and_drop_release_presses() {
        let t0 = Instant::now();
        let (_, mut r) = runner(vec![two_step(PlaybackMode::Toggle)]);
        frame(&mut r, &pressed(MacroButton::RightStick), t0);
        r.stop_all();
        let idle = ControllerState::default();
        assert_eq!(frame(&mut r, &idle, at(t0, 5)), idle);
    }
}
