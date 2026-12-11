//! Translation from NEXUS output state to virtual controller report formats.
//!
//! These layouts are the public report structures used by Xbox 360 (XUSB /
//! XInput) and DualShock 4 virtual devices (as defined by the ViGEm client
//! headers `XUSB_REPORT` and `DS4_REPORT`). They are independent of any
//! driver, so every backend shares them and they are fully unit-tested.
//!
//! | DualSense            | Xbox 360        | DualShock 4      |
//! |----------------------|-----------------|------------------|
//! | Cross / Circle       | A / B           | Cross / Circle   |
//! | Square / Triangle    | X / Y           | Square / Triangle|
//! | L1 / R1              | LB / RB         | L1 / R1          |
//! | L2 / R2 (analog)     | LT / RT         | L2 / R2 + bits   |
//! | L3 / R3              | LS / RS         | L3 / R3          |
//! | Create / Options     | Back / Start    | Share / Options  |
//! | PS                   | Guide           | PS               |
//! | Touchpad click       | — (not sent)    | Touchpad click   |
//! | Mute                 | — (not sent)    | — (not sent)     |
//! | D-pad                | D-pad bits      | Hat switch       |

use nexus_controller_core::{ControllerState, DpadDirection, VirtualOutputKind};

/// `XUSB_REPORT`: what an Xbox 360 controller reports through XInput.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XusbReport {
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    /// −32768 … 32767, Y positive **up** (XInput convention).
    pub thumb_lx: i16,
    pub thumb_ly: i16,
    pub thumb_rx: i16,
    pub thumb_ry: i16,
}

/// `XUSB_GAMEPAD_*` button bits.
pub mod xusb {
    pub const DPAD_UP: u16 = 0x0001;
    pub const DPAD_DOWN: u16 = 0x0002;
    pub const DPAD_LEFT: u16 = 0x0004;
    pub const DPAD_RIGHT: u16 = 0x0008;
    pub const START: u16 = 0x0010;
    pub const BACK: u16 = 0x0020;
    pub const LEFT_THUMB: u16 = 0x0040;
    pub const RIGHT_THUMB: u16 = 0x0080;
    pub const LEFT_SHOULDER: u16 = 0x0100;
    pub const RIGHT_SHOULDER: u16 = 0x0200;
    pub const GUIDE: u16 = 0x0400;
    pub const A: u16 = 0x1000;
    pub const B: u16 = 0x2000;
    pub const X: u16 = 0x4000;
    pub const Y: u16 = 0x8000;
}

/// `DS4_REPORT`: the basic DualShock 4 input report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ds4Report {
    /// 0 … 255, centre 128, Y grows **downward** (DS4 convention).
    pub thumb_lx: u8,
    pub thumb_ly: u8,
    pub thumb_rx: u8,
    pub thumb_ry: u8,
    /// Low nibble: hat switch (`ds4::HAT_*`); high bits: `ds4::*` buttons.
    pub buttons: u16,
    /// `ds4::SPECIAL_*` bits.
    pub special: u8,
    pub trigger_l: u8,
    pub trigger_r: u8,
}

impl Default for Ds4Report {
    fn default() -> Self {
        Self {
            thumb_lx: 0x80,
            thumb_ly: 0x80,
            thumb_rx: 0x80,
            thumb_ry: 0x80,
            buttons: ds4::HAT_NONE,
            special: 0,
            trigger_l: 0,
            trigger_r: 0,
        }
    }
}

/// `DS4_BUTTON_*`, `DS4_BUTTON_DPAD_*` and `DS4_SPECIAL_BUTTON_*` values.
pub mod ds4 {
    pub const HAT_NORTH: u16 = 0;
    pub const HAT_NORTHEAST: u16 = 1;
    pub const HAT_EAST: u16 = 2;
    pub const HAT_SOUTHEAST: u16 = 3;
    pub const HAT_SOUTH: u16 = 4;
    pub const HAT_SOUTHWEST: u16 = 5;
    pub const HAT_WEST: u16 = 6;
    pub const HAT_NORTHWEST: u16 = 7;
    pub const HAT_NONE: u16 = 8;
    pub const SQUARE: u16 = 1 << 4;
    pub const CROSS: u16 = 1 << 5;
    pub const CIRCLE: u16 = 1 << 6;
    pub const TRIANGLE: u16 = 1 << 7;
    pub const SHOULDER_LEFT: u16 = 1 << 8;
    pub const SHOULDER_RIGHT: u16 = 1 << 9;
    pub const TRIGGER_LEFT: u16 = 1 << 10;
    pub const TRIGGER_RIGHT: u16 = 1 << 11;
    pub const SHARE: u16 = 1 << 12;
    pub const OPTIONS: u16 = 1 << 13;
    pub const THUMB_LEFT: u16 = 1 << 14;
    pub const THUMB_RIGHT: u16 = 1 << 15;
    pub const SPECIAL_PS: u8 = 1 << 0;
    pub const SPECIAL_TOUCHPAD: u8 = 1 << 1;
}

fn axis_i16(v: f32) -> i16 {
    let v = if v.is_finite() {
        v.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    if v >= 0.0 {
        (v * 32767.0).round() as i16
    } else {
        (v * 32768.0).round() as i16
    }
}

/// `[-1, 1]` to a DS4 axis byte (centre 128): the exact inverse of how a
/// PlayStation controller's byte is read (`axis_from_u8`: `(raw - 128) / 127`),
/// so an unprocessed stick passes through unchanged. Reading clamps raw 0 to
/// −1, so −1 (and below) is written as 0, the true end of travel.
fn axis_u8(v: f32) -> u8 {
    let v = if v.is_finite() {
        v.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    if v <= -1.0 {
        return 0;
    }
    (128.0 + v * 127.0).round().clamp(0.0, 255.0) as u8
}

fn trigger_u8(v: f32) -> u8 {
    if v.is_finite() {
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    } else {
        0
    }
}

pub fn to_xusb(s: &ControllerState) -> XusbReport {
    let b = &s.buttons;
    let mut buttons = 0u16;
    let mut set = |on: bool, bit: u16| {
        if on {
            buttons |= bit;
        }
    };
    set(s.dpad.up(), xusb::DPAD_UP);
    set(s.dpad.down(), xusb::DPAD_DOWN);
    set(s.dpad.left(), xusb::DPAD_LEFT);
    set(s.dpad.right(), xusb::DPAD_RIGHT);
    set(b.start, xusb::START);
    set(b.select, xusb::BACK);
    set(b.left_stick, xusb::LEFT_THUMB);
    set(b.right_stick, xusb::RIGHT_THUMB);
    set(b.left_shoulder, xusb::LEFT_SHOULDER);
    set(b.right_shoulder, xusb::RIGHT_SHOULDER);
    set(b.home, xusb::GUIDE);
    set(b.south, xusb::A);
    set(b.east, xusb::B);
    set(b.west, xusb::X);
    set(b.north, xusb::Y);
    XusbReport {
        buttons,
        left_trigger: trigger_u8(s.left_trigger.value),
        right_trigger: trigger_u8(s.right_trigger.value),
        thumb_lx: axis_i16(s.left_stick.x),
        thumb_ly: axis_i16(s.left_stick.y),
        thumb_rx: axis_i16(s.right_stick.x),
        thumb_ry: axis_i16(s.right_stick.y),
    }
}

fn hat(d: DpadDirection) -> u16 {
    match d {
        DpadDirection::Up => ds4::HAT_NORTH,
        DpadDirection::UpRight => ds4::HAT_NORTHEAST,
        DpadDirection::Right => ds4::HAT_EAST,
        DpadDirection::DownRight => ds4::HAT_SOUTHEAST,
        DpadDirection::Down => ds4::HAT_SOUTH,
        DpadDirection::DownLeft => ds4::HAT_SOUTHWEST,
        DpadDirection::Left => ds4::HAT_WEST,
        DpadDirection::UpLeft => ds4::HAT_NORTHWEST,
        DpadDirection::Neutral => ds4::HAT_NONE,
    }
}

pub fn to_ds4(s: &ControllerState) -> Ds4Report {
    let b = &s.buttons;
    let mut buttons = hat(s.dpad);
    let mut set = |on: bool, bit: u16| {
        if on {
            buttons |= bit;
        }
    };
    set(b.west, ds4::SQUARE);
    set(b.south, ds4::CROSS);
    set(b.east, ds4::CIRCLE);
    set(b.north, ds4::TRIANGLE);
    set(b.left_shoulder, ds4::SHOULDER_LEFT);
    set(b.right_shoulder, ds4::SHOULDER_RIGHT);
    set(s.left_trigger.value > 0.0, ds4::TRIGGER_LEFT);
    set(s.right_trigger.value > 0.0, ds4::TRIGGER_RIGHT);
    set(b.select, ds4::SHARE);
    set(b.start, ds4::OPTIONS);
    set(b.left_stick, ds4::THUMB_LEFT);
    set(b.right_stick, ds4::THUMB_RIGHT);
    let mut special = 0u8;
    if b.home {
        special |= ds4::SPECIAL_PS;
    }
    if b.touchpad {
        special |= ds4::SPECIAL_TOUCHPAD;
    }
    Ds4Report {
        thumb_lx: axis_u8(s.left_stick.x),
        thumb_ly: axis_u8(-s.left_stick.y),
        thumb_rx: axis_u8(s.right_stick.x),
        thumb_ry: axis_u8(-s.right_stick.y),
        buttons,
        special,
        trigger_l: trigger_u8(s.left_trigger.value),
        trigger_r: trigger_u8(s.right_trigger.value),
    }
}

/// One frame in the format of the virtual controller that receives it.
///
/// Two states that produce the same `OutputReport` look identical to a game,
/// so comparing reports (not `ControllerState`s) tells whether a frame
/// changed anything for that controller type. For example, a touchpad click
/// changes a DualShock 4 frame but not an Xbox 360 one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputReport {
    Xbox360(XusbReport),
    DualShock4(Ds4Report),
}

impl OutputReport {
    /// The report `kind` would receive for `state`; `None` for
    /// [`VirtualOutputKind::Disabled`].
    pub fn build(kind: VirtualOutputKind, state: &ControllerState) -> Option<Self> {
        match kind {
            VirtualOutputKind::Disabled => None,
            VirtualOutputKind::Xbox360 => Some(Self::Xbox360(to_xusb(state))),
            VirtualOutputKind::DualShock4 => Some(Self::DualShock4(to_ds4(state))),
        }
    }
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;
    use nexus_controller_core::{Button, StickState, TriggerState};

    fn with(buttons: &[Button]) -> ControllerState {
        let mut s = ControllerState::default();
        for b in buttons {
            b.set(&mut s, true);
        }
        s
    }

    #[test]
    fn neutral_state() {
        let s = ControllerState::default();
        assert_eq!(to_xusb(&s), XusbReport::default());
        assert_eq!(to_ds4(&s), Ds4Report::default());
    }

    #[test]
    fn xusb_button_mapping_is_one_to_one() {
        let cases = [
            (Button::South, xusb::A),
            (Button::East, xusb::B),
            (Button::West, xusb::X),
            (Button::North, xusb::Y),
            (Button::LeftShoulder, xusb::LEFT_SHOULDER),
            (Button::RightShoulder, xusb::RIGHT_SHOULDER),
            (Button::LeftStick, xusb::LEFT_THUMB),
            (Button::RightStick, xusb::RIGHT_THUMB),
            (Button::Start, xusb::START),
            (Button::Select, xusb::BACK),
            (Button::Home, xusb::GUIDE),
            (Button::DpadUp, xusb::DPAD_UP),
            (Button::DpadDown, xusb::DPAD_DOWN),
            (Button::DpadLeft, xusb::DPAD_LEFT),
            (Button::DpadRight, xusb::DPAD_RIGHT),
        ];
        for (b, bit) in cases {
            assert_eq!(to_xusb(&with(&[b])).buttons, bit, "{b:?}");
        }
        assert_eq!(
            to_xusb(&with(&[Button::Touchpad, Button::Mute])).buttons,
            0,
            "not representable"
        );
    }

    #[test]
    fn ds4_button_mapping_is_one_to_one() {
        let cases = [
            (Button::West, ds4::SQUARE),
            (Button::South, ds4::CROSS),
            (Button::East, ds4::CIRCLE),
            (Button::North, ds4::TRIANGLE),
            (Button::LeftShoulder, ds4::SHOULDER_LEFT),
            (Button::RightShoulder, ds4::SHOULDER_RIGHT),
            (Button::Select, ds4::SHARE),
            (Button::Start, ds4::OPTIONS),
            (Button::LeftStick, ds4::THUMB_LEFT),
            (Button::RightStick, ds4::THUMB_RIGHT),
        ];
        for (b, bit) in cases {
            let r = to_ds4(&with(&[b]));
            assert_eq!(r.buttons, bit | ds4::HAT_NONE, "{b:?}");
            assert_eq!(r.special, 0);
        }
        assert_eq!(to_ds4(&with(&[Button::Home])).special, ds4::SPECIAL_PS);
        assert_eq!(
            to_ds4(&with(&[Button::Touchpad])).special,
            ds4::SPECIAL_TOUCHPAD
        );
    }

    #[test]
    fn dpad_including_diagonals() {
        let cases = [
            (vec![Button::DpadUp], ds4::HAT_NORTH, xusb::DPAD_UP),
            (
                vec![Button::DpadUp, Button::DpadRight],
                ds4::HAT_NORTHEAST,
                xusb::DPAD_UP | xusb::DPAD_RIGHT,
            ),
            (
                vec![Button::DpadDown, Button::DpadLeft],
                ds4::HAT_SOUTHWEST,
                xusb::DPAD_DOWN | xusb::DPAD_LEFT,
            ),
            (vec![Button::DpadLeft], ds4::HAT_WEST, xusb::DPAD_LEFT),
        ];
        for (buttons, hat, bits) in cases {
            let s = with(&buttons);
            assert_eq!(to_ds4(&s).buttons & 0x0F, hat);
            assert_eq!(to_xusb(&s).buttons, bits);
        }
    }

    #[test]
    fn sticks_keep_full_range_and_direction() {
        let mut s = ControllerState::default();
        s.left_stick = StickState {
            x: 1.0,
            y: 1.0,
            raw_x: 255,
            raw_y: 0,
        }; // right + up
        s.right_stick = StickState {
            x: -1.0,
            y: -1.0,
            raw_x: 0,
            raw_y: 255,
        };
        let x = to_xusb(&s);
        assert_eq!(
            (x.thumb_lx, x.thumb_ly),
            (32767, 32767),
            "XInput: up is positive"
        );
        assert_eq!((x.thumb_rx, x.thumb_ry), (-32768, -32768));
        let d = to_ds4(&s);
        assert_eq!((d.thumb_lx, d.thumb_ly), (255, 0), "DS4: up is 0");
        assert_eq!((d.thumb_rx, d.thumb_ry), (0, 255));
    }

    #[test]
    fn analog_values_are_preserved() {
        let mut s = ControllerState::default();
        s.left_stick = StickState::from_u8(64, 192); // left-ish, down-ish
        s.left_trigger = TriggerState::from_u8(100, false);
        s.right_trigger = TriggerState::from_u8(255, true);
        let x = to_xusb(&s);
        assert_eq!((x.left_trigger, x.right_trigger), (100, 255));
        assert!((x.thumb_lx as f32 / 32768.0 - s.left_stick.x).abs() < 0.001);
        let d = to_ds4(&s);
        assert_eq!((d.trigger_l, d.trigger_r), (100, 255));
        assert_eq!(
            (d.thumb_lx, d.thumb_ly),
            (64, 192),
            "DualSense raw survives exactly"
        );
        assert_eq!(
            d.buttons & ds4::TRIGGER_LEFT,
            ds4::TRIGGER_LEFT,
            "pressed bit while analog > 0"
        );
    }

    #[test]
    fn centre_maps_exactly_and_bad_values_are_safe() {
        let mut s = ControllerState::default();
        s.left_stick.x = f32::NAN;
        s.left_trigger.value = 7.0;
        let x = to_xusb(&s);
        assert_eq!(x.thumb_lx, 0);
        assert_eq!(x.left_trigger, 255);
        assert_eq!(to_ds4(&ControllerState::default()).thumb_lx, 128);
    }

    #[test]
    fn ds4_every_control_at_once_then_released_to_neutral() {
        // Everything a DualShock 4 report can carry, pressed together.
        let mut s = with(&[
            Button::South,
            Button::East,
            Button::West,
            Button::North,
            Button::LeftShoulder,
            Button::RightShoulder,
            Button::LeftStick,
            Button::RightStick,
            Button::Start,
            Button::Select,
            Button::Home,
            Button::Touchpad,
            Button::DpadDown,
            Button::DpadRight,
        ]);
        s.left_trigger = TriggerState::from_u8(1, false);
        s.right_trigger = TriggerState::from_u8(255, true);
        let r = to_ds4(&s);
        let all = ds4::SQUARE
            | ds4::CROSS
            | ds4::CIRCLE
            | ds4::TRIANGLE
            | ds4::SHOULDER_LEFT
            | ds4::SHOULDER_RIGHT
            | ds4::TRIGGER_LEFT
            | ds4::TRIGGER_RIGHT
            | ds4::SHARE
            | ds4::OPTIONS
            | ds4::THUMB_LEFT
            | ds4::THUMB_RIGHT;
        assert_eq!(r.buttons, all | ds4::HAT_SOUTHEAST);
        assert_eq!(r.special, ds4::SPECIAL_PS | ds4::SPECIAL_TOUCHPAD);
        assert_eq!((r.trigger_l, r.trigger_r), (1, 255));
        // Released: exactly the neutral report (hat 8, sticks 128), nothing held.
        assert_eq!(to_ds4(&ControllerState::default()), Ds4Report::default());
        assert_eq!(Ds4Report::default().buttons, ds4::HAT_NONE);
    }

    #[test]
    fn ds4_trigger_bits_follow_the_analog_value() {
        for (v, bit) in [(0u8, false), (1, true), (128, true), (255, true)] {
            let mut s = ControllerState::default();
            s.left_trigger = TriggerState::from_u8(v, v > 0);
            let r = to_ds4(&s);
            assert_eq!(r.trigger_l, v);
            assert_eq!(r.buttons & ds4::TRIGGER_LEFT != 0, bit, "L2 at {v}");
        }
    }

    #[test]
    fn ds4_stick_range_ends_and_centre() {
        // (value, DS4 X, DS4 Y): up is positive in NEXUS, 0 on a DS4.
        let cases = [
            (-1.0f32, 0u8, 255u8),
            (-0.5, 65, 192),
            (0.0, 128, 128),
            (0.5, 192, 65),
            (1.0, 255, 0),
        ];
        for (v, x, y) in cases {
            let mut s = ControllerState::default();
            s.right_stick.x = v;
            s.right_stick.y = v;
            let r = to_ds4(&s);
            assert_eq!((r.thumb_rx, r.thumb_ry), (x, y), "value {v}");
        }
    }

    #[test]
    fn ds4_uses_playstation_positions_not_xbox_letters() {
        // Same physical position, different meaning per layout: the top face
        // button is Y on Xbox and Triangle on PlayStation.
        let s = with(&[Button::North]);
        assert_eq!(to_xusb(&s).buttons, xusb::Y);
        assert_eq!(to_ds4(&s).buttons & !0x0F, ds4::TRIANGLE);
        // Mute has no DualShock 4 equivalent and is never sent.
        assert_eq!(to_ds4(&with(&[Button::Mute])), Ds4Report::default());
    }

    #[test]
    fn output_report_follows_the_kind() {
        let s = with(&[Button::Touchpad]);
        assert_eq!(OutputReport::build(VirtualOutputKind::Disabled, &s), None);
        assert_eq!(
            OutputReport::build(VirtualOutputKind::Xbox360, &s),
            Some(OutputReport::Xbox360(XusbReport::default())),
            "Xbox 360 has no touchpad: unchanged frame"
        );
        assert_ne!(
            OutputReport::build(VirtualOutputKind::DualShock4, &s),
            OutputReport::build(VirtualOutputKind::DualShock4, &ControllerState::default()),
            "DualShock 4 frame changes"
        );
    }

    // ---- Explicit DS4 vectors (Phase 4) ---------------------------------------

    /// Every button NEXUS knows, alone: the exact DS4 `buttons` (hat in the
    /// low nibble) and `special` bytes it must produce.
    #[test]
    fn ds4_vector_for_every_button() {
        let n = ds4::HAT_NONE;
        let table: [(Button, u16, u8); 19] = [
            (Button::South, ds4::CROSS | n, 0),
            (Button::East, ds4::CIRCLE | n, 0),
            (Button::West, ds4::SQUARE | n, 0),
            (Button::North, ds4::TRIANGLE | n, 0),
            (Button::LeftShoulder, ds4::SHOULDER_LEFT | n, 0),
            (Button::RightShoulder, ds4::SHOULDER_RIGHT | n, 0),
            // Analog triggers pressed as buttons are fully pressed: bit + 255.
            (Button::LeftTrigger, ds4::TRIGGER_LEFT | n, 0),
            (Button::RightTrigger, ds4::TRIGGER_RIGHT | n, 0),
            (Button::LeftStick, ds4::THUMB_LEFT | n, 0),
            (Button::RightStick, ds4::THUMB_RIGHT | n, 0),
            (Button::Start, ds4::OPTIONS | n, 0),
            (Button::Select, ds4::SHARE | n, 0),
            (Button::Home, n, ds4::SPECIAL_PS),
            (Button::Touchpad, n, ds4::SPECIAL_TOUCHPAD),
            (Button::Mute, n, 0),
            (Button::DpadUp, ds4::HAT_NORTH, 0),
            (Button::DpadDown, ds4::HAT_SOUTH, 0),
            (Button::DpadLeft, ds4::HAT_WEST, 0),
            (Button::DpadRight, ds4::HAT_EAST, 0),
        ];
        assert_eq!(table.len(), Button::ALL.len(), "every button is listed");
        for (b, buttons, special) in table {
            let r = to_ds4(&with(&[b]));
            assert_eq!((r.buttons, r.special), (buttons, special), "{b:?}");
            let full = matches!(b, Button::LeftTrigger | Button::RightTrigger);
            assert_eq!(
                (r.trigger_l, r.trigger_r),
                (
                    if b == Button::LeftTrigger { 255 } else { 0 },
                    if b == Button::RightTrigger { 255 } else { 0 }
                ),
                "{b:?} triggers (full: {full})"
            );
            assert_eq!(
                (r.thumb_lx, r.thumb_ly, r.thumb_rx, r.thumb_ry),
                (128, 128, 128, 128),
                "{b:?}: sticks stay centred"
            );
        }
    }

    /// Every D-pad state the controller can report, as a DS4 hat value.
    #[test]
    fn ds4_vector_for_every_dpad_direction() {
        use nexus_controller_core::DpadDirection as D;
        let table = [
            (D::Neutral, ds4::HAT_NONE),
            (D::Up, ds4::HAT_NORTH),
            (D::UpRight, ds4::HAT_NORTHEAST),
            (D::Right, ds4::HAT_EAST),
            (D::DownRight, ds4::HAT_SOUTHEAST),
            (D::Down, ds4::HAT_SOUTH),
            (D::DownLeft, ds4::HAT_SOUTHWEST),
            (D::Left, ds4::HAT_WEST),
            (D::UpLeft, ds4::HAT_NORTHWEST),
        ];
        for (d, hat) in table {
            let mut s = ControllerState::default();
            s.dpad = d;
            assert_eq!(to_ds4(&s).buttons, hat, "{d:?}");
            // The hat never leaks into button bits, and buttons never into the hat.
            let mut with_cross = s;
            with_cross.buttons.south = true;
            assert_eq!(
                to_ds4(&with_cross).buttons,
                hat | ds4::CROSS,
                "{d:?} + Cross"
            );
        }
        // A hat value read from a controller comes back unchanged.
        for hat in 0u8..=8 {
            let mut s = ControllerState::default();
            s.dpad = D::from_hat(hat);
            assert_eq!(to_ds4(&s).buttons, u16::from(hat), "hat {hat}");
        }
    }

    /// Every raw stick byte a PlayStation controller can send passes through
    /// to the DS4 output unchanged, on both axes of both sticks. The one
    /// exception: reading maps both 0 and 1 to full travel (−1), which is
    /// written as 0.
    fn passed(raw: u8) -> u8 {
        if raw == 1 {
            0
        } else {
            raw
        }
    }

    #[test]
    fn ds4_every_raw_stick_value_passes_through_exactly() {
        for raw in 0u8..=255 {
            let mut s = ControllerState::default();
            s.left_stick = StickState::from_u8(raw, 255 - raw);
            s.right_stick = StickState::from_u8(255 - raw, raw);
            let r = to_ds4(&s);
            assert_eq!(
                (r.thumb_lx, r.thumb_ly, r.thumb_rx, r.thumb_ry),
                (
                    passed(raw),
                    passed(255 - raw),
                    passed(255 - raw),
                    passed(raw)
                ),
                "raw {raw}"
            );
        }
    }

    /// Every raw trigger byte passes through, and the L2/R2 bit is set
    /// exactly when the value is above 0.
    #[test]
    fn ds4_every_raw_trigger_value_passes_through_exactly() {
        for raw in 0u8..=255 {
            let mut s = ControllerState::default();
            s.left_trigger = TriggerState::from_u8(raw, raw > 0);
            s.right_trigger = TriggerState::from_u8(255 - raw, raw < 255);
            let r = to_ds4(&s);
            assert_eq!((r.trigger_l, r.trigger_r), (raw, 255 - raw), "raw {raw}");
            assert_eq!(
                r.buttons & ds4::TRIGGER_LEFT != 0,
                raw > 0,
                "L2 bit at {raw}"
            );
            assert_eq!(
                r.buttons & ds4::TRIGGER_RIGHT != 0,
                raw < 255,
                "R2 bit at {raw}"
            );
        }
    }

    /// Values that aren't valid controller input never produce garbage.
    #[test]
    fn ds4_invalid_values_are_safe() {
        let cases: [(f32, u8); 7] = [
            (f32::NAN, 128),
            (f32::INFINITY, 128),
            (f32::NEG_INFINITY, 128),
            (-7.0, 0),
            (7.0, 255),
            (-1.0, 0),
            (1.0, 255),
        ];
        for (v, axis) in cases {
            let mut s = ControllerState::default();
            s.left_stick.x = v;
            s.left_trigger.value = v;
            let r = to_ds4(&s);
            assert_eq!(r.thumb_lx, axis, "stick {v}");
            let trig = if v.is_finite() {
                if v > 0.0 {
                    255
                } else {
                    0
                }
            } else {
                0
            };
            assert_eq!(r.trigger_l, trig, "trigger {v}");
        }
    }

    /// Decodes a DS4 report back into what it says is pressed (the reading
    /// side, written independently of `to_ds4`).
    fn decode_ds4(r: &Ds4Report) -> (u32, u8, [u8; 4], [u8; 2]) {
        let bits = [
            (ds4::SQUARE, Button::West),
            (ds4::CROSS, Button::South),
            (ds4::CIRCLE, Button::East),
            (ds4::TRIANGLE, Button::North),
            (ds4::SHOULDER_LEFT, Button::LeftShoulder),
            (ds4::SHOULDER_RIGHT, Button::RightShoulder),
            (ds4::SHARE, Button::Select),
            (ds4::OPTIONS, Button::Start),
            (ds4::THUMB_LEFT, Button::LeftStick),
            (ds4::THUMB_RIGHT, Button::RightStick),
        ];
        let mut mask = 0u32;
        for (bit, b) in bits {
            if r.buttons & bit != 0 {
                mask |= b.bit();
            }
        }
        if r.special & ds4::SPECIAL_PS != 0 {
            mask |= Button::Home.bit();
        }
        if r.special & ds4::SPECIAL_TOUCHPAD != 0 {
            mask |= Button::Touchpad.bit();
        }
        (
            mask,
            (r.buttons & 0x0F) as u8,
            [r.thumb_lx, r.thumb_ly, r.thumb_rx, r.thumb_ry],
            [r.trigger_l, r.trigger_r],
        )
    }

    /// 10 000 pseudo-random controller states (fixed seed): each DS4 report
    /// decodes back to exactly the state it was built from, so no button is
    /// lost, added or left over from a previous state.
    #[test]
    fn ds4_random_states_round_trip() {
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let digital = [
            Button::South,
            Button::East,
            Button::West,
            Button::North,
            Button::LeftShoulder,
            Button::RightShoulder,
            Button::LeftStick,
            Button::RightStick,
            Button::Start,
            Button::Select,
            Button::Home,
            Button::Touchpad,
        ];
        for i in 0..10_000 {
            let x = next();
            let mut s = ControllerState::default();
            let mut want = 0u32;
            for (k, b) in digital.iter().enumerate() {
                if x >> k & 1 == 1 {
                    b.set(&mut s, true);
                    want |= b.bit();
                }
            }
            let hat = ((x >> 12) % 9) as u8;
            s.dpad = nexus_controller_core::DpadDirection::from_hat(hat);
            let raw = |shift: u32| (x >> shift) as u8;
            s.left_stick = StickState::from_u8(raw(16), raw(24));
            s.right_stick = StickState::from_u8(raw(32), raw(40));
            s.left_trigger = TriggerState::from_u8(raw(48), raw(48) > 0);
            s.right_trigger = TriggerState::from_u8(raw(56), raw(56) > 0);
            let got = decode_ds4(&to_ds4(&s));
            assert_eq!(
                got,
                (
                    want,
                    hat,
                    [raw(16), raw(24), raw(32), raw(40)].map(passed),
                    [raw(48), raw(56)]
                ),
                "state {i}"
            );
        }
    }
}
