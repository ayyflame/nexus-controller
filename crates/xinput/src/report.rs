//! NEXUS's own report for an XInput controller, and its parser.
//!
//! XInput has no report bytes: `XInputGetState` fills an `XINPUT_STATE`. The
//! XInput connection packs each state it delivers into this small report so
//! the rest of NEXUS (reader thread, raw-report history, Report Inspector,
//! engine) handles an XInput controller exactly like a HID one. Nothing is
//! lost: every field of `XINPUT_STATE` is kept at full width.
//!
//! | Offset | Size | Field |
//! |---|---|---|
//! | 0 | 1 | Report ID [`REPORT_ID`] (`'X'`) |
//! | 1 | 1 | Flags: [`FLAG_REPEAT`], [`FLAG_GUIDE_VALID`] |
//! | 2 | 1 | XInput user index (slot, 0–3) |
//! | 3 | 1 | NEXUS counter: +1 per delivered report, wraps |
//! | 4 | 4 | `dwPacketNumber` (little-endian) |
//! | 8 | 2 | `wButtons` (little-endian) |
//! | 10 | 1 | `bLeftTrigger` |
//! | 11 | 1 | `bRightTrigger` |
//! | 12 | 8 | `sThumbLX`, `sThumbLY`, `sThumbRX`, `sThumbRY` (i16 little-endian) |

use crate::api::{Gamepad, Sample};
use nexus_controller_core::{
    Buttons, ControllerState, DpadDirection, ReportError, ReportFormat, ReportParser, StickState,
    TriggerState,
};

pub const REPORT_ID: u8 = b'X';
pub const REPORT_LEN: usize = 20;

/// The state did not change since the previous report: this one only tells
/// the engine the controller is still there (sent every
/// [`crate::connection::KEEPALIVE_INTERVAL`] while nothing changes).
pub const FLAG_REPEAT: u8 = 0x01;
/// `wButtons` came from `XInputGetStateEx`, so the Guide bit is meaningful.
/// Without it the Guide button is always reported as released.
pub const FLAG_GUIDE_VALID: u8 = 0x02;

/// `XINPUT_GAMEPAD_*` button bits.
pub mod bits {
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
    /// Only reported by the undocumented `XInputGetStateEx` (ordinal 100).
    pub const GUIDE: u16 = 0x0400;
    pub const A: u16 = 0x1000;
    pub const B: u16 = 0x2000;
    pub const X: u16 = 0x4000;
    pub const Y: u16 = 0x8000;
    /// Every bit NEXUS maps. Anything else (only 0x0800 is left) is shown
    /// in diagnostics as an unmapped bit, never guessed at.
    pub const KNOWN: u16 = DPAD_UP
        | DPAD_DOWN
        | DPAD_LEFT
        | DPAD_RIGHT
        | START
        | BACK
        | LEFT_THUMB
        | RIGHT_THUMB
        | LEFT_SHOULDER
        | RIGHT_SHOULDER
        | GUIDE
        | A
        | B
        | X
        | Y;
}

/// `XINPUT_GAMEPAD_TRIGGER_THRESHOLD`: Microsoft's suggested point where an
/// analog trigger counts as pressed. Only used for the raw state's
/// `digital` flag (the processing pipeline applies its own activation point).
pub const TRIGGER_THRESHOLD: u8 = 30;

/// Packs one state into `buf` (at least [`REPORT_LEN`] bytes) and returns
/// the length. No allocation.
pub fn encode(buf: &mut [u8], slot: u8, counter: u8, flags: u8, sample: &Sample) -> usize {
    let p = &sample.pad;
    buf[0] = REPORT_ID;
    buf[1] = flags;
    buf[2] = slot;
    buf[3] = counter;
    buf[4..8].copy_from_slice(&sample.packet.to_le_bytes());
    buf[8..10].copy_from_slice(&p.buttons.to_le_bytes());
    buf[10] = p.left_trigger;
    buf[11] = p.right_trigger;
    buf[12..14].copy_from_slice(&p.thumb_lx.to_le_bytes());
    buf[14..16].copy_from_slice(&p.thumb_ly.to_le_bytes());
    buf[16..18].copy_from_slice(&p.thumb_rx.to_le_bytes());
    buf[18..20].copy_from_slice(&p.thumb_ry.to_le_bytes());
    REPORT_LEN
}

/// The fields of a packed report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decoded {
    pub flags: u8,
    pub slot: u8,
    pub counter: u8,
    pub sample: Sample,
}

pub fn decode(report: &[u8]) -> Result<Decoded, ReportError> {
    let Some(&id) = report.first() else {
        return Err(ReportError::Empty);
    };
    if id != REPORT_ID {
        return Err(ReportError::UnsupportedReportId(id));
    }
    if report.len() < REPORT_LEN {
        return Err(ReportError::TooShort {
            report_id: id,
            expected: REPORT_LEN,
            actual: report.len(),
        });
    }
    let u16_at = |i: usize| u16::from_le_bytes([report[i], report[i + 1]]);
    let i16_at = |i: usize| i16::from_le_bytes([report[i], report[i + 1]]);
    Ok(Decoded {
        flags: report[1],
        slot: report[2],
        counter: report[3],
        sample: Sample {
            packet: u32::from_le_bytes([report[4], report[5], report[6], report[7]]),
            pad: Gamepad {
                buttons: u16_at(8),
                left_trigger: report[10],
                right_trigger: report[11],
                thumb_lx: i16_at(12),
                thumb_ly: i16_at(14),
                thumb_rx: i16_at(16),
                thumb_ry: i16_at(18),
            },
        },
    })
}

/// XInput axis to `[-1, 1]`: the exact inverse of how NEXUS writes an
/// Xbox 360 axis (positive values scale by 32767, negative by 32768), so an
/// unprocessed stick reaches the virtual controller bit for bit.
pub fn axis_from_i16(v: i16) -> f32 {
    if v >= 0 {
        v as f32 / 32767.0
    } else {
        v as f32 / 32768.0
    }
}

/// An 8-bit view of an XInput axis in the PlayStation convention the
/// `raw_*` fields use (centre 128, raw Y grows downward). Display only: the
/// full 16-bit value is in the normalized `x`/`y` and in the raw report.
fn raw_u8(v: i16, invert: bool) -> u8 {
    let hi = (v >> 8) as i32; // -128..=127
    let hi = if invert { -hi } else { hi };
    (hi + 128).clamp(0, 255) as u8
}

fn stick(x: i16, y: i16) -> StickState {
    StickState {
        x: axis_from_i16(x),
        // XInput Y is already positive up, like NEXUS's convention.
        y: axis_from_i16(y),
        raw_x: raw_u8(x, false),
        raw_y: raw_u8(y, true),
    }
}

/// The D-pad bits as one direction. Opposite directions pressed together
/// (possible on some pads) cancel out on that axis, as on a PlayStation
/// hat switch, which cannot express them.
pub fn dpad(buttons: u16) -> DpadDirection {
    let up = buttons & bits::DPAD_UP != 0;
    let down = buttons & bits::DPAD_DOWN != 0;
    let left = buttons & bits::DPAD_LEFT != 0;
    let right = buttons & bits::DPAD_RIGHT != 0;
    let v = (up as i8) - (down as i8);
    let h = (right as i8) - (left as i8);
    match (v, h) {
        (1, 0) => DpadDirection::Up,
        (1, 1) => DpadDirection::UpRight,
        (0, 1) => DpadDirection::Right,
        (-1, 1) => DpadDirection::DownRight,
        (-1, 0) => DpadDirection::Down,
        (-1, -1) => DpadDirection::DownLeft,
        (0, -1) => DpadDirection::Left,
        (1, -1) => DpadDirection::UpLeft,
        _ => DpadDirection::Neutral,
    }
}

/// The normalized state for one XInput sample. Button names are positional:
/// A = south, B = east, X = west, Y = north, Menu = start, View = select,
/// Guide = home.
pub fn to_state(pad: &Gamepad, guide_valid: bool, counter: u8) -> ControllerState {
    let b = pad.buttons;
    let on = |bit: u16| b & bit != 0;
    ControllerState {
        left_stick: stick(pad.thumb_lx, pad.thumb_ly),
        right_stick: stick(pad.thumb_rx, pad.thumb_ry),
        left_trigger: TriggerState::from_u8(pad.left_trigger, pad.left_trigger > TRIGGER_THRESHOLD),
        right_trigger: TriggerState::from_u8(
            pad.right_trigger,
            pad.right_trigger > TRIGGER_THRESHOLD,
        ),
        dpad: dpad(b),
        buttons: Buttons {
            south: on(bits::A),
            east: on(bits::B),
            west: on(bits::X),
            north: on(bits::Y),
            left_shoulder: on(bits::LEFT_SHOULDER),
            right_shoulder: on(bits::RIGHT_SHOULDER),
            left_stick: on(bits::LEFT_THUMB),
            right_stick: on(bits::RIGHT_THUMB),
            start: on(bits::START),
            select: on(bits::BACK),
            home: guide_valid && on(bits::GUIDE),
            touchpad: false,
            mute: false,
        },
        touchpad: None,
        motion: None,
        battery: None,
        // NEXUS's own delivery counter: it never skips, so the engine treats
        // the stream as continuous (silence detection applies) and counts no
        // false gaps. Real driver-level misses are in the polling statistics.
        sequence: Some(counter),
        format: ReportFormat::XInput,
    }
}

/// Parser for [`REPORT_ID`] reports. Stateless and allocation-free.
#[derive(Debug, Default, Clone, Copy)]
pub struct XInputParser;

impl ReportParser for XInputParser {
    fn parse(&mut self, report: &[u8]) -> Result<ControllerState, ReportError> {
        let d = decode(report)?;
        Ok(to_state(
            &d.sample.pad,
            d.flags & FLAG_GUIDE_VALID != 0,
            d.counter,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(buttons: u16) -> Sample {
        Sample {
            packet: 7,
            pad: Gamepad {
                buttons,
                ..Gamepad::default()
            },
        }
    }

    fn parse(buttons: u16, guide_valid: bool) -> ControllerState {
        let mut buf = [0u8; REPORT_LEN];
        let flags = if guide_valid { FLAG_GUIDE_VALID } else { 0 };
        let n = encode(&mut buf, 0, 1, flags, &sample(buttons));
        XInputParser.parse(&buf[..n]).unwrap()
    }

    #[test]
    fn encode_and_decode_round_trip_every_field() {
        let s = Sample {
            packet: 0xDEAD_BEEF,
            pad: Gamepad {
                buttons: 0xF3FF,
                left_trigger: 1,
                right_trigger: 254,
                thumb_lx: i16::MIN,
                thumb_ly: i16::MAX,
                thumb_rx: -1,
                thumb_ry: 12345,
            },
        };
        let mut buf = [0u8; 32];
        assert_eq!(encode(&mut buf, 3, 200, FLAG_REPEAT, &s), REPORT_LEN);
        let d = decode(&buf[..REPORT_LEN]).unwrap();
        assert_eq!(
            d,
            Decoded {
                flags: FLAG_REPEAT,
                slot: 3,
                counter: 200,
                sample: s
            }
        );
    }

    #[test]
    fn neutral_state_is_exactly_neutral() {
        let s = parse(0, true);
        assert_eq!(s.left_stick.x, 0.0);
        assert_eq!(s.left_stick.y, 0.0);
        assert_eq!(s.right_stick.x, 0.0);
        assert_eq!(s.right_stick.y, 0.0);
        assert_eq!(s.left_trigger.value, 0.0);
        assert!(!s.left_trigger.digital && !s.right_trigger.digital);
        assert_eq!(s.dpad, DpadDirection::Neutral);
        assert_eq!(s.buttons, Buttons::default());
        assert_eq!((s.left_stick.raw_x, s.left_stick.raw_y), (128, 128));
        assert_eq!(s.format, ReportFormat::XInput);
        assert!(s.touchpad.is_none() && s.motion.is_none() && s.battery.is_none());
    }

    #[test]
    fn every_face_shoulder_stick_and_menu_button_maps_to_its_position() {
        type Case = (u16, fn(&Buttons) -> bool, &'static str);
        let cases: [Case; 10] = [
            (bits::A, |b| b.south, "A"),
            (bits::B, |b| b.east, "B"),
            (bits::X, |b| b.west, "X"),
            (bits::Y, |b| b.north, "Y"),
            (bits::LEFT_SHOULDER, |b| b.left_shoulder, "LB"),
            (bits::RIGHT_SHOULDER, |b| b.right_shoulder, "RB"),
            (bits::LEFT_THUMB, |b| b.left_stick, "LS"),
            (bits::RIGHT_THUMB, |b| b.right_stick, "RS"),
            (bits::START, |b| b.start, "Menu"),
            (bits::BACK, |b| b.select, "View"),
        ];
        for (bit, get, name) in cases {
            let s = parse(bit, true);
            assert!(get(&s.buttons), "{name} pressed");
            // Exactly one button set.
            let mut only = Buttons::default();
            assert_ne!(s.buttons, only, "{name}");
            only = s.buttons;
            let count = [
                only.south,
                only.east,
                only.west,
                only.north,
                only.left_shoulder,
                only.right_shoulder,
                only.left_stick,
                only.right_stick,
                only.start,
                only.select,
                only.home,
                only.touchpad,
                only.mute,
            ]
            .iter()
            .filter(|b| **b)
            .count();
            assert_eq!(count, 1, "{name} sets exactly one button");
            assert_eq!(s.dpad, DpadDirection::Neutral, "{name}");
        }
    }

    #[test]
    fn guide_is_only_trusted_when_get_state_ex_supplied_it() {
        assert!(parse(bits::GUIDE, true).buttons.home);
        assert!(!parse(bits::GUIDE, false).buttons.home);
    }

    #[test]
    fn unmapped_bit_0x0800_presses_nothing() {
        let s = parse(0x0800, true);
        assert_eq!(s.buttons, Buttons::default());
        assert_eq!(s.dpad, DpadDirection::Neutral);
        assert_eq!(bits::KNOWN, !0x0800u16);
    }

    #[test]
    fn dpad_covers_all_eight_directions_and_cancels_opposites() {
        use bits::*;
        let cases = [
            (DPAD_UP, DpadDirection::Up),
            (DPAD_UP | DPAD_RIGHT, DpadDirection::UpRight),
            (DPAD_RIGHT, DpadDirection::Right),
            (DPAD_DOWN | DPAD_RIGHT, DpadDirection::DownRight),
            (DPAD_DOWN, DpadDirection::Down),
            (DPAD_DOWN | DPAD_LEFT, DpadDirection::DownLeft),
            (DPAD_LEFT, DpadDirection::Left),
            (DPAD_UP | DPAD_LEFT, DpadDirection::UpLeft),
            (DPAD_UP | DPAD_DOWN, DpadDirection::Neutral),
            (DPAD_LEFT | DPAD_RIGHT, DpadDirection::Neutral),
            (DPAD_UP | DPAD_DOWN | DPAD_LEFT, DpadDirection::Left),
            (
                DPAD_UP | DPAD_DOWN | DPAD_LEFT | DPAD_RIGHT,
                DpadDirection::Neutral,
            ),
        ];
        for (b, d) in cases {
            assert_eq!(dpad(b), d, "bits {b:#06x}");
        }
    }

    #[test]
    fn sticks_cover_the_full_range_with_y_positive_up() {
        let mut pad = Gamepad {
            thumb_lx: i16::MAX,
            thumb_ly: i16::MIN,
            thumb_rx: i16::MIN,
            thumb_ry: i16::MAX,
            ..Gamepad::default()
        };
        let s = to_state(&pad, true, 0);
        assert_eq!(s.left_stick.x, 1.0);
        assert_eq!(s.left_stick.y, -1.0, "XInput -32768 is fully down");
        assert_eq!(s.right_stick.x, -1.0);
        assert_eq!(s.right_stick.y, 1.0, "XInput +32767 is fully up");
        assert_eq!((s.left_stick.raw_x, s.left_stick.raw_y), (255, 255));
        assert_eq!((s.right_stick.raw_x, s.right_stick.raw_y), (0, 1));
        pad.thumb_lx = 1;
        let s = to_state(&pad, true, 0);
        assert!(
            s.left_stick.x > 0.0 && s.left_stick.x < 1e-4,
            "1 LSB survives"
        );
    }

    #[test]
    fn every_axis_value_is_monotonic_and_bounded() {
        let mut prev = -2.0f32;
        for v in i16::MIN..=i16::MAX {
            let a = axis_from_i16(v);
            assert!((-1.0..=1.0).contains(&a), "{v}");
            assert!(a > prev, "strictly increasing at {v}");
            prev = a;
        }
        assert_eq!(axis_from_i16(0), 0.0);
    }

    #[test]
    fn triggers_keep_all_256_steps() {
        for raw in 0..=255u8 {
            let pad = Gamepad {
                left_trigger: raw,
                right_trigger: 255 - raw,
                ..Gamepad::default()
            };
            let s = to_state(&pad, true, 0);
            assert_eq!(s.left_trigger.raw, raw);
            assert_eq!(s.left_trigger.value, raw as f32 / 255.0);
            assert_eq!(s.right_trigger.raw, 255 - raw);
            assert_eq!(s.left_trigger.digital, raw > TRIGGER_THRESHOLD);
        }
    }

    #[test]
    fn malformed_reports_are_errors_not_panics() {
        let mut p = XInputParser;
        assert_eq!(p.parse(&[]), Err(ReportError::Empty));
        assert_eq!(
            p.parse(&[0x01; REPORT_LEN]),
            Err(ReportError::UnsupportedReportId(0x01))
        );
        assert_eq!(
            p.parse(&[REPORT_ID; 5]),
            Err(ReportError::TooShort {
                report_id: REPORT_ID,
                expected: REPORT_LEN,
                actual: 5
            })
        );
    }

    #[test]
    fn the_delivery_counter_becomes_the_sequence() {
        let mut buf = [0u8; REPORT_LEN];
        encode(&mut buf, 0, 42, 0, &sample(0));
        assert_eq!(XInputParser.parse(&buf).unwrap().sequence, Some(42));
    }
}
