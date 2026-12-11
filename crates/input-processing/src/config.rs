//! User-configurable processing settings, stored per profile as JSON.
//!
//! Every field has a default, so profiles saved by older versions load
//! unchanged, and [`ProcessingConfig::sanitized`] clamps anything out of
//! range (for example values edited by hand or written by a newer build).

use nexus_controller_core::Button;
use serde::{Deserialize, Serialize};

pub const MAX_CURVE_POINTS: usize = 8;
pub const MAX_LAYERS: usize = 4;
/// Combinations per profile, buttons per combination, and buttons a combination presses.
pub const MAX_COMBOS: usize = 8;
pub const MAX_COMBO_BUTTONS: usize = 3;
pub const MAX_COMBO_SENDS: usize = 3;
pub const MAX_EXTRA_ACTIONS: usize = 3;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProcessingConfig {
    pub left_stick: StickConfig,
    pub right_stick: StickConfig,
    /// Which physical stick the game receives as its left and right stick.
    pub stick_routing: StickRouting,
    pub left_trigger: TriggerConfig,
    pub right_trigger: TriggerConfig,
    /// Physical button → output button (`None` = disabled). Buttons not
    /// listed keep their normal function.
    pub remap: Vec<RemapRule>,
    /// Alternate layouts active while a button is held (or toggled).
    pub layers: Vec<MappingLayer>,
    /// Button combinations: holding several buttons together presses others.
    pub combos: Vec<ComboRule>,
    pub gyro: GyroConfig,
    pub touchpad: TouchpadConfig,
    /// Lightbar, player LEDs and vibration of the physical DualSense.
    pub feedback: FeedbackConfig,
}

/// Physical DualSense feedback. Nothing is sent to the controller unless a
/// feature is switched on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FeedbackConfig {
    /// NEXUS sets the lightbar (off = leave the controller's own light).
    pub lightbar_enabled: bool,
    pub color: [u8; 3],
    /// 0–1, scales the colour.
    pub brightness: f32,
    /// Use a different colour for USB and Bluetooth instead of `color`.
    pub connection_colors: bool,
    pub usb_color: [u8; 3],
    pub bluetooth_color: [u8; 3],
    pub player_leds_enabled: bool,
    /// Five LEDs as bits 0–4.
    pub player_leds: u8,
    /// 0 = high, 1 = medium, 2 = low.
    pub player_led_brightness: u8,
    /// Scales vibration NEXUS sends (0–1).
    pub rumble_intensity: f32,
}

impl Default for FeedbackConfig {
    fn default() -> Self {
        Self {
            lightbar_enabled: false,
            color: [212, 169, 79],
            brightness: 1.0,
            connection_colors: false,
            usb_color: [64, 160, 255],
            bluetooth_color: [140, 90, 255],
            player_leds_enabled: false,
            player_leds: 0b00100,
            player_led_brightness: 0,
            rumble_intensity: 1.0,
        }
    }
}

impl FeedbackConfig {
    /// Lightbar colour for a connection (USB = `true`), after brightness.
    pub fn lightbar_color(&self, usb: bool) -> [u8; 3] {
        let base = if self.connection_colors {
            if usb {
                self.usb_color
            } else {
                self.bluetooth_color
            }
        } else {
            self.color
        };
        base.map(|c| (c as f32 * self.brightness).round().clamp(0.0, 255.0) as u8)
    }
}

// ---- Sticks -----------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DeadzoneShape {
    /// Deadzone measured on the stick's distance from centre (recommended).
    #[default]
    Radial,
    /// Separate deadzone on each axis (some older games expect this).
    Axial,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CurvePoint {
    pub x: f32,
    pub y: f32,
}

/// Maps stick deflection (0 → 1, after deadzones) to output (0 → 1).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ResponseCurve {
    #[default]
    Linear,
    /// `out = in ^ exponent`. Above 1 is more precise near the centre;
    /// below 1 reacts faster.
    Power { exponent: f32 },
    /// Straight lines through these points; (0,0) and (1,1) are implied.
    Custom { points: Vec<CurvePoint> },
}

/// Measured centre and travel of a physical stick. Identity by default.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StickCalibration {
    pub center_x: f32,
    pub center_y: f32,
    pub min_x: f32,
    pub max_x: f32,
    pub min_y: f32,
    pub max_y: f32,
}

impl Default for StickCalibration {
    fn default() -> Self {
        Self {
            center_x: 0.0,
            center_y: 0.0,
            min_x: -1.0,
            max_x: 1.0,
            min_y: -1.0,
            max_y: 1.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StickConfig {
    /// Movement below this distance from centre is ignored (0 – 0.9).
    pub deadzone: f32,
    /// Deflection beyond `1 - outer_deadzone` counts as full (0 – 0.5).
    pub outer_deadzone: f32,
    /// Smallest output once outside the deadzone, to overcome a game's own
    /// deadzone (0 – 0.9).
    pub anti_deadzone: f32,
    /// Output multiplier (0.1 – 3.0); output never exceeds full deflection.
    pub sensitivity: f32,
    pub curve: ResponseCurve,
    pub shape: DeadzoneShape,
    /// Limit output to a circle so diagonals are not faster than straight lines.
    pub circular: bool,
    pub invert_x: bool,
    pub invert_y: bool,
    /// Extra multipliers per axis, applied after the curve.
    pub sensitivity_x: f32,
    pub sensitivity_y: f32,
    /// Stretch circular output to the full square (for games that expect
    /// full range on diagonals). Overrides `circular`.
    pub square_output: bool,
    pub calibration: StickCalibration,
    /// Pressing buttons by pushing this stick in a direction.
    pub buttons: StickButtons,
}

/// Which physical stick drives one of the game's sticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StickSource {
    Left,
    Right,
    /// The game's stick stays centred.
    Off,
}

/// Stick swapping. Each physical stick keeps its own deadzone, curve and
/// calibration (those describe the physical stick); only where its movement
/// goes changes. Gyro is added to the game's right stick after routing.
/// Stick clicks (L3/R3) are buttons and are not moved (remap them instead).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StickRouting {
    /// The physical stick sent as the game's left stick.
    pub left_output: StickSource,
    /// The physical stick sent as the game's right stick.
    pub right_output: StickSource,
}

impl Default for StickRouting {
    fn default() -> Self {
        Self {
            left_output: StickSource::Left,
            right_output: StickSource::Right,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StickDirections {
    /// Up/down and left/right independently, so diagonals press two buttons.
    #[default]
    Eight,
    /// One direction at a time: the stronger one, and the one already held
    /// wins until it is released (no flicker on diagonals).
    Four,
}

/// Stick-to-button mapping for one physical stick. Thresholds apply to the
/// stick's processed position (after calibration, deadzone, curve, invert
/// and sensitivity), the same values the Live Viewer shows as "processed".
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StickButtons {
    pub enabled: bool,
    pub up: Option<Button>,
    pub down: Option<Button>,
    pub left: Option<Button>,
    pub right: Option<Button>,
    /// How far left/right (0.1–0.95 of full travel) presses a button.
    pub threshold_x: f32,
    /// How far up/down presses a button.
    pub threshold_y: f32,
    /// How far back below the threshold the stick must return before the
    /// button releases (0–0.5), so a stick resting near the threshold
    /// doesn't chatter.
    pub hysteresis: f32,
    pub directions: StickDirections,
    /// Keep sending the stick's movement to the game as well. Off: the
    /// stick only presses buttons and its output stays centred.
    pub passthrough: bool,
}

impl Default for StickButtons {
    fn default() -> Self {
        Self {
            enabled: false,
            up: None,
            down: None,
            left: None,
            right: None,
            threshold_x: 0.5,
            threshold_y: 0.5,
            hysteresis: 0.1,
            directions: StickDirections::Eight,
            passthrough: false,
        }
    }
}

impl StickButtons {
    fn sanitized(&self) -> Self {
        let d = Self::default();
        let threshold_x = clamp(self.threshold_x, 0.1, 0.95, d.threshold_x);
        let threshold_y = clamp(self.threshold_y, 0.1, 0.95, d.threshold_y);
        // The release point must stay above the centre.
        let hysteresis = clamp(self.hysteresis, 0.0, 0.5, d.hysteresis)
            .min(threshold_x.min(threshold_y) - 0.05)
            .max(0.0);
        Self {
            threshold_x,
            threshold_y,
            hysteresis,
            ..*self
        }
    }

    pub fn any_direction(&self) -> bool {
        self.up.is_some() || self.down.is_some() || self.left.is_some() || self.right.is_some()
    }
}

impl Default for StickConfig {
    fn default() -> Self {
        Self {
            deadzone: 0.05,
            outer_deadzone: 0.0,
            anti_deadzone: 0.0,
            sensitivity: 1.0,
            curve: ResponseCurve::Linear,
            shape: DeadzoneShape::Radial,
            circular: true,
            invert_x: false,
            invert_y: false,
            sensitivity_x: 1.0,
            sensitivity_y: 1.0,
            square_output: false,
            calibration: StickCalibration::default(),
            buttons: StickButtons::default(),
        }
    }
}

// ---- Triggers ---------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TriggerConfig {
    /// Travel below this is ignored (0 – 0.9).
    pub deadzone: f32,
    /// Travel at or beyond this counts as fully pressed.
    pub max_input: f32,
    /// Output range once the trigger is past its deadzone (0 – 1).
    pub output_min: f32,
    pub output_max: f32,
    /// Output level at which the trigger counts as a pressed button (for
    /// remapping and the digital trigger bit).
    pub activation: f32,
    /// Sensitivity curve exponent: above 1 needs more travel, below 1 less.
    pub curve: f32,
    /// Measured raw travel of this trigger (calibration). 0 and 1 = none.
    pub raw_min: f32,
    pub raw_max: f32,
}

impl Default for TriggerConfig {
    fn default() -> Self {
        Self {
            deadzone: 0.0,
            max_input: 1.0,
            output_min: 0.0,
            output_max: 1.0,
            activation: 0.5,
            curve: 1.0,
            raw_min: 0.0,
            raw_max: 1.0,
        }
    }
}

// ---- Buttons and layers -----------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemapRule {
    pub from: Button,
    /// `None` disables the button.
    pub to: Option<Button>,
    /// Further buttons pressed together with `to` (one input, several actions).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<Button>,
}

impl RemapRule {
    pub fn new(from: Button, to: Option<Button>) -> Self {
        Self {
            from,
            to,
            also: Vec::new(),
        }
    }
}

/// Holding all of `buttons` together presses `sends` (e.g. L1 + R1 → Triangle).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComboRule {
    /// 2 or 3 physical buttons held at the same time.
    pub buttons: Vec<Button>,
    /// 1 to 3 buttons pressed while the combination is held.
    pub sends: Vec<Button>,
    /// Hide the combination's own buttons from games while it is used (they
    /// stay hidden until each is released, so letting go of one doesn't leak
    /// a press of the other).
    #[serde(default = "yes")]
    pub hide_inputs: bool,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LayerMode {
    /// Active while the activator is held.
    #[default]
    Hold,
    /// Press the activator to switch the layer on, press again for off.
    Toggle,
}

/// A shift layer: while active, its rules replace the base rules for the
/// buttons they list. The activator button itself is not sent to games.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MappingLayer {
    pub name: String,
    pub activator: Button,
    #[serde(default)]
    pub mode: LayerMode,
    #[serde(default)]
    pub remap: Vec<RemapRule>,
}

// ---- Gyro -------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GyroActivation {
    #[default]
    Always,
    /// Only while `button` is held (e.g. aim with L2).
    WhileHeld,
    /// `button` switches gyro on and off.
    Toggle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GyroHorizontalAxis {
    /// Turning the controller left/right while holding it normally.
    #[default]
    Yaw,
    /// Tilting the controller left/right like a steering wheel.
    Roll,
}

/// Motion controls: controller rotation moves the right stick.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GyroConfig {
    pub enabled: bool,
    pub activation: GyroActivation,
    pub button: Option<Button>,
    /// Hide the activation button from games.
    pub suppress_button: bool,
    /// Rotation speed (degrees per second) for full stick deflection at
    /// sensitivity 1.
    pub full_scale_dps: f32,
    pub sensitivity_x: f32,
    pub sensitivity_y: f32,
    pub invert_x: bool,
    pub invert_y: bool,
    /// 0 = raw, up to 0.95 = very smooth (exponential smoothing).
    pub smoothing: f32,
    /// Rotation slower than this (deg/s) is ignored, so a resting hand does
    /// not move the view.
    pub threshold_dps: f32,
    pub horizontal_axis: GyroHorizontalAxis,
    /// Resting offset of each gyro axis in raw units (from calibration).
    pub bias: [f32; 3],
}

impl Default for GyroConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            activation: GyroActivation::Always,
            button: None,
            suppress_button: false,
            full_scale_dps: 250.0,
            sensitivity_x: 1.0,
            sensitivity_y: 1.0,
            invert_x: false,
            invert_y: false,
            smoothing: 0.3,
            threshold_dps: 2.0,
            horizontal_axis: GyroHorizontalAxis::Yaw,
            bias: [0.0; 3],
        }
    }
}

// ---- Touchpad ---------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TouchLayout {
    /// The touchpad click stays a single button.
    #[default]
    Whole,
    /// Two zones: left, right.
    LeftRight,
    /// Four zones: top-left, top-right, bottom-left, bottom-right.
    Quadrants,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TouchpadConfig {
    pub layout: TouchLayout,
    /// Button pressed when the touchpad is clicked in each zone (left/right
    /// use the first two). `None` keeps the normal touchpad click.
    pub zones: [Option<Button>; 4],
    pub swipes_enabled: bool,
    /// Minimum swipe length as a fraction of the touchpad width.
    pub swipe_distance: f32,
    /// Longest touch that still counts as a swipe.
    pub swipe_max_ms: u32,
    pub swipe_up: Option<Button>,
    pub swipe_down: Option<Button>,
    pub swipe_left: Option<Button>,
    pub swipe_right: Option<Button>,
    /// How long a swipe presses its button.
    pub swipe_press_ms: u32,
}

impl Default for TouchpadConfig {
    fn default() -> Self {
        Self {
            layout: TouchLayout::Whole,
            zones: [None; 4],
            swipes_enabled: false,
            swipe_distance: 0.25,
            swipe_max_ms: 600,
            swipe_up: None,
            swipe_down: None,
            swipe_left: None,
            swipe_right: None,
            swipe_press_ms: 80,
        }
    }
}

// ---- Sanitising -------------------------------------------------------------

fn clamp(v: f32, lo: f32, hi: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        fallback
    }
}

impl StickConfig {
    fn sanitized(&self) -> Self {
        let d = Self::default();
        let deadzone = clamp(self.deadzone, 0.0, 0.9, d.deadzone);
        let outer = clamp(self.outer_deadzone, 0.0, 0.5, d.outer_deadzone)
            .min(0.95 - deadzone)
            .max(0.0);
        let curve = match &self.curve {
            ResponseCurve::Linear => ResponseCurve::Linear,
            ResponseCurve::Power { exponent } => ResponseCurve::Power {
                exponent: clamp(*exponent, 0.2, 5.0, 1.0),
            },
            ResponseCurve::Custom { points } => {
                let mut pts: Vec<CurvePoint> = points
                    .iter()
                    .filter(|p| p.x.is_finite() && p.y.is_finite())
                    .map(|p| CurvePoint {
                        x: p.x.clamp(0.0, 1.0),
                        y: p.y.clamp(0.0, 1.0),
                    })
                    .filter(|p| p.x > 0.0 && p.x < 1.0)
                    .collect();
                pts.sort_by(|a, b| a.x.total_cmp(&b.x));
                pts.dedup_by(|a, b| (a.x - b.x).abs() < 1e-4);
                pts.truncate(MAX_CURVE_POINTS);
                ResponseCurve::Custom { points: pts }
            }
        };
        let c = self.calibration;
        let dc = StickCalibration::default();
        Self {
            deadzone,
            outer_deadzone: outer,
            anti_deadzone: clamp(self.anti_deadzone, 0.0, 0.9, d.anti_deadzone),
            sensitivity: clamp(self.sensitivity, 0.1, 3.0, d.sensitivity),
            curve,
            shape: self.shape,
            circular: self.circular,
            invert_x: self.invert_x,
            invert_y: self.invert_y,
            sensitivity_x: clamp(self.sensitivity_x, 0.1, 3.0, 1.0),
            sensitivity_y: clamp(self.sensitivity_y, 0.1, 3.0, 1.0),
            square_output: self.square_output,
            calibration: StickCalibration {
                center_x: clamp(c.center_x, -0.5, 0.5, 0.0),
                center_y: clamp(c.center_y, -0.5, 0.5, 0.0),
                min_x: clamp(c.min_x, -1.0, -0.2, dc.min_x),
                max_x: clamp(c.max_x, 0.2, 1.0, dc.max_x),
                min_y: clamp(c.min_y, -1.0, -0.2, dc.min_y),
                max_y: clamp(c.max_y, 0.2, 1.0, dc.max_y),
            },
            buttons: self.buttons.sanitized(),
        }
    }
}

impl TriggerConfig {
    fn sanitized(&self) -> Self {
        let d = Self::default();
        let deadzone = clamp(self.deadzone, 0.0, 0.9, d.deadzone);
        let max_input = clamp(self.max_input, deadzone + 0.05, 1.0, 1.0);
        let output_min = clamp(self.output_min, 0.0, 1.0, d.output_min);
        let output_max = clamp(self.output_max, output_min, 1.0, d.output_max);
        let raw_min = clamp(self.raw_min, 0.0, 0.5, 0.0);
        let raw_max = clamp(self.raw_max, raw_min + 0.2, 1.0, 1.0);
        Self {
            deadzone,
            max_input,
            output_min,
            output_max,
            activation: clamp(self.activation, 0.01, 1.0, d.activation),
            curve: clamp(self.curve, 0.3, 3.0, 1.0),
            raw_min,
            raw_max,
        }
    }
}

/// First rule per button wins; rules with no effect are dropped.
fn sanitize_rules(rules: &[RemapRule]) -> Vec<RemapRule> {
    let mut seen = 0u32;
    rules
        .iter()
        .filter(|r| {
            let new = seen & r.from.bit() == 0;
            seen |= r.from.bit();
            new && !(r.to == Some(r.from) && r.also.is_empty())
        })
        .map(|r| {
            let mut also: Vec<Button> = Vec::new();
            for b in &r.also {
                if Some(*b) != r.to && !also.contains(b) && also.len() < MAX_EXTRA_ACTIONS {
                    also.push(*b);
                }
            }
            RemapRule {
                from: r.from,
                to: r.to,
                also,
            }
        })
        .collect()
}

impl ProcessingConfig {
    /// A copy with every value in its valid range, duplicate rules and
    /// layers removed (the first wins) and at most [`MAX_LAYERS`] layers.
    pub fn sanitized(&self) -> Self {
        let mut seen_activators = 0u32;
        let layers = self
            .layers
            .iter()
            .filter(|l| {
                let new = seen_activators & l.activator.bit() == 0;
                seen_activators |= l.activator.bit();
                new
            })
            .take(MAX_LAYERS)
            .map(|l| MappingLayer {
                name: l.name.trim().chars().take(30).collect(),
                activator: l.activator,
                mode: l.mode,
                remap: sanitize_rules(&l.remap),
            })
            .collect();
        // Combinations: 2–3 distinct buttons, 1–3 distinct outputs, no two with
        // the same buttons (the first wins), at most MAX_COMBOS.
        let mut combos: Vec<ComboRule> = Vec::new();
        for c in &self.combos {
            let mut buttons = c.buttons.clone();
            buttons.sort_by_key(|b| *b as usize);
            buttons.dedup();
            let mut sends = c.sends.clone();
            sends.dedup();
            sends.truncate(MAX_COMBO_SENDS);
            if !(2..=MAX_COMBO_BUTTONS).contains(&buttons.len()) || sends.is_empty() {
                continue;
            }
            if combos.iter().any(|x| x.buttons == buttons) || combos.len() >= MAX_COMBOS {
                continue;
            }
            combos.push(ComboRule {
                buttons,
                sends,
                hide_inputs: c.hide_inputs,
            });
        }
        let g = &self.gyro;
        let dg = GyroConfig::default();
        let gyro = GyroConfig {
            enabled: g.enabled,
            activation: g.activation,
            button: g.button,
            suppress_button: g.suppress_button,
            full_scale_dps: clamp(g.full_scale_dps, 30.0, 2000.0, dg.full_scale_dps),
            sensitivity_x: clamp(g.sensitivity_x, 0.1, 10.0, 1.0),
            sensitivity_y: clamp(g.sensitivity_y, 0.1, 10.0, 1.0),
            invert_x: g.invert_x,
            invert_y: g.invert_y,
            smoothing: clamp(g.smoothing, 0.0, 0.95, dg.smoothing),
            threshold_dps: clamp(g.threshold_dps, 0.0, 30.0, dg.threshold_dps),
            horizontal_axis: g.horizontal_axis,
            bias: g.bias.map(|b| clamp(b, -4096.0, 4096.0, 0.0)),
        };
        let t = &self.touchpad;
        let touchpad = TouchpadConfig {
            swipe_distance: clamp(t.swipe_distance, 0.05, 0.9, 0.25),
            swipe_max_ms: t.swipe_max_ms.clamp(100, 3000),
            swipe_press_ms: t.swipe_press_ms.clamp(20, 1000),
            ..t.clone()
        };
        let f = &self.feedback;
        let feedback = FeedbackConfig {
            brightness: clamp(f.brightness, 0.0, 1.0, 1.0),
            player_leds: f.player_leds & 0x1F,
            player_led_brightness: f.player_led_brightness.min(2),
            rumble_intensity: clamp(f.rumble_intensity, 0.0, 1.0, 1.0),
            ..f.clone()
        };
        Self {
            left_stick: self.left_stick.sanitized(),
            right_stick: self.right_stick.sanitized(),
            stick_routing: self.stick_routing,
            left_trigger: self.left_trigger.sanitized(),
            right_trigger: self.right_trigger.sanitized(),
            remap: sanitize_rules(&self.remap),
            layers,
            combos,
            gyro,
            touchpad,
            feedback,
        }
    }

    /// Settings that change nothing (pure pass-through).
    pub fn passthrough() -> Self {
        let stick = StickConfig {
            deadzone: 0.0,
            circular: false,
            ..StickConfig::default()
        };
        Self {
            left_stick: stick.clone(),
            right_stick: stick,
            ..Self::default()
        }
    }
}

// ---- Conflicts --------------------------------------------------------------

/// Something in the settings that probably won't do what the user expects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigConflict {
    pub message: String,
}

/// The name players know a button by (DualSense layout), for messages.
pub fn button_label(b: Button) -> &'static str {
    match b {
        Button::South => "Cross",
        Button::East => "Circle",
        Button::West => "Square",
        Button::North => "Triangle",
        Button::LeftShoulder => "L1",
        Button::RightShoulder => "R1",
        Button::LeftTrigger => "L2",
        Button::RightTrigger => "R2",
        Button::LeftStick => "L3",
        Button::RightStick => "R3",
        Button::Start => "Options",
        Button::Select => "Create",
        Button::Home => "PS",
        Button::Touchpad => "Touchpad click",
        Button::Mute => "Mute",
        Button::DpadUp => "D-pad up",
        Button::DpadDown => "D-pad down",
        Button::DpadLeft => "D-pad left",
        Button::DpadRight => "D-pad right",
    }
}

/// Buttons that have more than one rule in `rules` (only the first works).
fn remapped_twice(rules: &[RemapRule]) -> Vec<Button> {
    let mut seen = 0u32;
    let mut twice = Vec::new();
    for r in rules {
        if seen & r.from.bit() != 0 && !twice.contains(&r.from) {
            twice.push(r.from);
        }
        seen |= r.from.bit();
    }
    twice
}

/// Finds mapping conflicts, including with macro trigger buttons.
pub fn find_conflicts(c: &ProcessingConfig, macro_triggers: &[Button]) -> Vec<ConfigConflict> {
    let mut out = Vec::new();
    let mut push = |m: String| out.push(ConfigConflict { message: m });
    let mut activators: Vec<Button> = Vec::new();
    let name = button_label;
    if c.layers.len() > MAX_LAYERS {
        push(format!(
            "Only {MAX_LAYERS} layers are supported; the rest are ignored."
        ));
    }
    for b in remapped_twice(&c.remap) {
        push(format!(
            "{} has more than one remapping; only the first one works.",
            name(b)
        ));
    }
    let remap_rules = c
        .remap
        .iter()
        .chain(c.layers.iter().flat_map(|l| l.remap.iter()));
    let mut reported = 0u32;
    for r in remap_rules {
        if macro_triggers.contains(&r.from) && reported & r.from.bit() == 0 {
            reported |= r.from.bit();
            push(format!(
                "{} starts a macro and is also remapped. While the macro is on and hides its button (the default), the remapping has no effect; turn off “Hide the trigger button from games” in the macro, or remap another button.",
                name(r.from)
            ));
        }
    }
    for l in &c.layers {
        if activators.contains(&l.activator) {
            push(format!(
                "Two layers use the same button ({}); only the first one works.",
                name(l.activator)
            ));
        }
        activators.push(l.activator);
        if c.remap.iter().any(|r| r.from == l.activator) {
            push(format!(
                "{} switches the layer “{}”, so its own remapping is ignored.",
                name(l.activator),
                l.name
            ));
        }
        if macro_triggers.contains(&l.activator) {
            push(format!(
                "{} switches the layer “{}” and also starts a macro.",
                name(l.activator),
                l.name
            ));
        }
        for b in remapped_twice(&l.remap) {
            push(format!(
                "In the layer “{}”, {} has more than one remapping; only the first one works.",
                l.name,
                name(b)
            ));
        }
    }
    for combo in &c.combos {
        if let Some(b) = combo.buttons.iter().find(|b| macro_triggers.contains(b)) {
            let all: Vec<&str> = combo.buttons.iter().map(|b| name(*b)).collect();
            push(format!(
                "{} starts a macro and is also part of the combination {}, so pressing the combination starts the macro too.",
                name(*b),
                all.join(" + ")
            ));
        }
    }
    for (side, s) in [("Left", &c.left_stick), ("Right", &c.right_stick)] {
        if s.buttons.enabled && !s.buttons.any_direction() {
            push(format!(
                "{side} stick buttons are on, but no direction has a button."
            ));
        }
    }
    let r = c.stick_routing;
    if r.left_output == r.right_output && r.left_output != StickSource::Off {
        push(format!(
            "Both of the game's sticks follow the {} stick.",
            if r.left_output == StickSource::Left {
                "left"
            } else {
                "right"
            }
        ));
    }
    if c.gyro.enabled && c.gyro.activation != GyroActivation::Always {
        match c.gyro.button {
            None => push("Gyro is set to use a button, but no button is chosen.".into()),
            Some(b) if activators.contains(&b) => push(format!(
                "{} controls both the gyro and a mapping layer.",
                name(b)
            )),
            Some(b) if macro_triggers.contains(&b) => push(format!(
                "{} controls the gyro and also starts a macro.",
                name(b)
            )),
            _ => {}
        }
    }
    out
}
