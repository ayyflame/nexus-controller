//! XInput controllers as NEXUS input: the GameSir G7 Pro 8K PC.
//!
//! The G7 Pro 8K in XInput mode (wired, or through its 2.4 GHz receiver)
//! is an Xbox-protocol controller: Windows exposes it through XInput, not
//! as a HID game pad NEXUS's PlayStation drivers could read. This crate
//! reads it through XInput and hands NEXUS the same normalized
//! [`nexus_controller_core::ControllerState`] the DualSense produces, so
//! remapping, stick and trigger settings, macros, profiles, the Live
//! Viewer and the virtual Xbox 360 / DualShock 4 output work unchanged.
//!
//! ```text
//! G7 Pro 8K ─USB/2.4 GHz─▶ Windows XInput driver ─XInputGetState─▶
//!   XInputConnection (polls at the chosen rate, delivers each change)
//!   ─▶ engine (processing, mapping, macros) ─▶ ViGEmBus virtual pad ─▶ game
//! ```
//!
//! - [`backend::XInputBackend`]: XInput slots as devices for the device
//!   manager, with GameSir identification and virtual-controller exclusion
//!   ([`exclusion`]).
//! - [`connection::XInputConnection`]: the polling loop ([`polling`]).
//! - [`report`]: the 20-byte report NEXUS packs each state into, and its
//!   parser. [`driver::GameSirXInputDriver`] ties them to the engine.
//! - [`stats`]: measured polling rate, call time, timer lateness, CPU.
//!
//! Only GameSir controllers (USB vendor `0x3537`) are read. One G7 Pro 8K
//! identified as `3537:1034` by cable (user report, December 2026); its
//! 2.4 GHz dongle's ID is still unknown, so any GameSir product in XInput
//! mode is accepted and shown as the G7 Pro 8K; see
//! `docs/gamesir-g7-pro-8k.md`.

pub mod api;
pub mod backend;
pub mod connection;
pub mod driver;
pub mod exclusion;
pub mod polling;
pub mod report;
pub mod stats;

#[cfg(windows)]
mod windows;

pub use backend::XInputBackend;
pub use driver::GameSirXInputDriver;
pub use exclusion::VirtualSlots;
pub use polling::{polling_mode, set_polling_mode, PollingMode};

use nexus_device_manager::HidBackend;
use std::sync::Arc;

/// GameSir's USB vendor ID (Guangzhou Chicken Run Network Technology),
/// from a public USB log of a G7 Pro (`3537:1022`). A G7 Pro 8K reported
/// `3537:1034` by cable (user report, 13 December 2026); the dongle is
/// unchecked.
pub const VENDOR_ID_GAMESIR: u16 = 0x3537;

/// XInput user indices 0–3.
pub const SLOTS: u8 = 4;

const PATH_PREFIX: &str = "xinput:slot";

/// The device path NEXUS uses for an XInput slot.
pub fn slot_path(slot: u8) -> String {
    format!("{PATH_PREFIX}{slot}")
}

/// The slot of an XInput device path, `None` for any other path.
pub fn slot_of_path(path: &str) -> Option<u8> {
    let slot: u8 = path.strip_prefix(PATH_PREFIX)?.parse().ok()?;
    (slot < SLOTS).then_some(slot)
}

/// The XInput backend for this platform. On Windows it reads
/// xinput1_4.dll; elsewhere it reports itself unavailable. `virtual_slots`
/// is the engine's set of its own virtual controllers' slots.
pub fn platform_backend(virtual_slots: VirtualSlots) -> Arc<dyn HidBackend> {
    #[cfg(windows)]
    {
        Arc::new(XInputBackend::new(
            Arc::new(windows::WindowsXInput::load()),
            Arc::new(|| Box::new(windows::TimerPacer::new()) as Box<dyn connection::Pacer>),
            virtual_slots,
        ))
    }
    #[cfg(not(windows))]
    {
        Arc::new(XInputBackend::new(
            Arc::new(backend::UnavailableXInput),
            Arc::new(|| Box::new(connection::SleepPacer) as Box<dyn connection::Pacer>),
            virtual_slots,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_paths_round_trip_and_nothing_else_parses() {
        for slot in 0..SLOTS {
            assert_eq!(slot_of_path(&slot_path(slot)), Some(slot));
        }
        assert_eq!(slot_of_path("xinput:slot4"), None);
        assert_eq!(slot_of_path("xinput:slot"), None);
        assert_eq!(slot_of_path(r"\\?\hid#vid_3537&pid_1022#1"), None);
    }
}
