//! **Experimental** ViGEmBus backend: a virtual Xbox 360 or DualShock 4
//! controller.
//!
//! - ViGEmBus is a third-party driver that was retired upstream (Nov 2023).
//!   It is used for experimental testing only, never bundled or installed by
//!   NEXUS; the user installs it from the official release themselves.
//! - Xbox 360 output is an XInput (XUSB) device. DualShock 4 output is a HID
//!   device with Sony's IDs (054C:05C4): games that read PlayStation
//!   controllers see it, games that read only XInput do not. Both come from
//!   the same driver, so nothing else has to be installed for DS4.
//! - DualShock 4 output sends the basic report (sticks, buttons, D-pad,
//!   triggers, PS and touchpad click). Touch positions, motion, battery and
//!   the game's lightbar/rumble requests are not passed through.
//! - Each virtual controller has its own connection to the bus driver. If
//!   NEXUS exits or crashes, Windows closes that connection and ViGEmBus
//!   removes the controller, so no virtual device is left behind.
//! - Talks to the driver through the MIT-licensed `vigem-client` crate (pure
//!   Rust, no DLL). Replace this file to change drivers; nothing else in NEXUS
//!   depends on ViGEm.

use std::collections::HashMap;
use std::time::Duration;

use nexus_controller_core::{ControllerState, VirtualOutputKind};
use vigem_client::{
    Client, DS4Report, DualShock4Wired, Error as VigemError, TargetId, XButtons, XGamepad,
    Xbox360Wired,
};

use crate::ds4_ready;
use crate::translate::{to_ds4, to_xusb, Ds4Report};
use crate::{BackendStatus, OutputError, VirtualControllerBackend, VirtualDeviceHandle};

pub const NOT_INSTALLED: &str = "ViGEmBus is not installed. It is an optional third-party driver: \
see Controller › Virtual Output for how to install it yourself.";

/// The identity NEXUS's virtual Xbox 360 controller reports ([`crate::XBOX360_USB_ID`]).
fn xbox360_target() -> TargetId {
    TargetId {
        vendor: crate::XBOX360_USB_ID.0,
        product: crate::XBOX360_USB_ID.1,
    }
}

fn describe(e: VigemError) -> String {
    match e {
        VigemError::BusNotFound => NOT_INSTALLED.to_owned(),
        VigemError::BusAccessFailed(code) => {
            format!("ViGEmBus is installed but could not be opened (Windows error {code}). Restart the PC or reinstall ViGEmBus.")
        }
        VigemError::BusVersionMismatch => "The installed ViGEmBus version is not compatible. Install ViGEmBus 1.22.".to_owned(),
        VigemError::NoFreeSlot => "ViGEmBus has no free controller slots. Close other apps that create virtual controllers.".to_owned(),
        // Rare; the variant name is kept in brackets for support.
        other => format!(
            "ViGEmBus reported an unexpected problem ({other:?}). If it keeps happening, restart Windows or reinstall ViGEmBus 1.22."
        ),
    }
}

/// A virtual controller and the report most recently sent to it (resent by
/// [`ViGEmBackend::keep_alive`]).
enum Pad {
    Xbox {
        target: Xbox360Wired<Client>,
        last: XGamepad,
    },
    Ds4 {
        target: DualShock4Wired<Client>,
        last: DS4Report,
    },
}

impl Pad {
    fn send(&mut self, state: &ControllerState) -> Result<(), VigemError> {
        match self {
            Pad::Xbox { target, last } => {
                *last = xgamepad(state);
                target.update(last)
            }
            Pad::Ds4 { target, last } => {
                *last = ds4_report(&to_ds4(state));
                target.update(last)
            }
        }
    }

    fn resend(&mut self) -> Result<(), VigemError> {
        match self {
            Pad::Xbox { target, last } => target.update(last),
            Pad::Ds4 { target, last } => target.update(last),
        }
    }

    /// Neutral report, then unplug.
    fn unplug(&mut self) -> Result<(), VigemError> {
        match self {
            Pad::Xbox { target, .. } => {
                let _ = target.update(&XGamepad::default());
                target.unplug()
            }
            Pad::Ds4 { target, .. } => {
                let _ = target.update(&DS4Report::default());
                target.unplug()
            }
        }
    }
}

fn xgamepad(state: &ControllerState) -> XGamepad {
    let r = to_xusb(state);
    XGamepad {
        buttons: XButtons(r.buttons),
        left_trigger: r.left_trigger,
        right_trigger: r.right_trigger,
        thumb_lx: r.thumb_lx,
        thumb_ly: r.thumb_ly,
        thumb_rx: r.thumb_rx,
        thumb_ry: r.thumb_ry,
    }
}

/// The driver's `DS4_REPORT` has the same fields and order as
/// [`Ds4Report`]; this only changes the type.
fn ds4_report(r: &Ds4Report) -> DS4Report {
    DS4Report {
        thumb_lx: r.thumb_lx,
        thumb_ly: r.thumb_ly,
        thumb_rx: r.thumb_rx,
        thumb_ry: r.thumb_ry,
        buttons: r.buttons,
        special: r.special,
        trigger_l: r.trigger_l,
        trigger_r: r.trigger_r,
    }
}

#[derive(Default)]
pub struct ViGEmBackend {
    targets: HashMap<u64, Pad>,
    next: u64,
}

/// Pause between the priming reports of a new controller.
const PRIME_GAP: Duration = Duration::from_millis(4);

/// Brings a new virtual controller to a true neutral state.
///
/// Measured through XInput on Windows 11 with ViGEmBus 1.22: a new Xbox 360
/// device reports non-zero stick values (about 10 % deflection) until its
/// first report, and the driver ignores a report equal to its own initial
/// all-zero state. So an all-zero first report changes nothing. A report
/// that differs by the smallest possible amount, followed by zeros, does.
/// It is sent twice because a single update can be lost (see `keep_alive`).
fn prime(target: &mut Xbox360Wired<Client>) {
    let nudge = XGamepad {
        thumb_lx: 1,
        ..XGamepad::default()
    };
    for _ in 0..2 {
        let _ = target.update(&nudge);
        std::thread::sleep(PRIME_GAP);
        let _ = target.update(&XGamepad::default());
        std::thread::sleep(PRIME_GAP);
    }
}

impl ViGEmBackend {
    pub fn new() -> Self {
        Self::default()
    }
}

impl VirtualControllerBackend for ViGEmBackend {
    fn name(&self) -> &'static str {
        "vigembus (experimental)"
    }

    fn status(&self) -> BackendStatus {
        // Opening the bus is read-only and cheap; the handle closes at once.
        match Client::connect() {
            Ok(_) => BackendStatus::Ready { version: None },
            Err(e) => BackendStatus::Unavailable {
                reason: describe(e),
            },
        }
    }

    fn supports(&self, kind: VirtualOutputKind) -> bool {
        matches!(
            kind,
            VirtualOutputKind::Xbox360 | VirtualOutputKind::DualShock4
        )
    }

    fn connect(&mut self, kind: VirtualOutputKind) -> Result<VirtualDeviceHandle, OutputError> {
        let backend = |e| OutputError::Backend(describe(e));
        let pad = match kind {
            VirtualOutputKind::Xbox360 => {
                let client =
                    Client::connect().map_err(|e| OutputError::Unavailable(describe(e)))?;
                let mut target = Xbox360Wired::new(client, xbox360_target());
                target.plugin().map_err(backend)?;
                target.wait_ready().map_err(backend)?;
                prime(&mut target);
                Pad::Xbox {
                    target,
                    last: XGamepad::default(),
                }
            }
            VirtualOutputKind::DualShock4 => {
                let client =
                    Client::connect().map_err(|e| OutputError::Unavailable(describe(e)))?;
                let mut target = DualShock4Wired::new(client, TargetId::DUALSHOCK4_WIRED);
                target.plugin().map_err(backend)?;
                target.wait_ready().map_err(backend)?;
                // A HID device: Windows reads the current report whenever it
                // asks, so one neutral report sets a known state (no
                // XInput-style priming is needed). The driver can refuse it
                // with 259 for a few ms after wait_ready(): see ds4_ready.
                let neutral = DS4Report::default();
                ds4_ready::send_first_report(
                    || target.update(&neutral),
                    |e| *e == VigemError::WinError(ds4_ready::ERROR_NO_MORE_ITEMS),
                    &mut ds4_ready::SystemClock::start(),
                )
                .map_err(backend)?;
                Pad::Ds4 {
                    target,
                    last: neutral,
                }
            }
            VirtualOutputKind::Disabled => return Err(OutputError::UnsupportedMode(kind)),
        };
        self.next += 1;
        self.targets.insert(self.next, pad);
        Ok(VirtualDeviceHandle(self.next))
    }

    fn update(
        &mut self,
        handle: VirtualDeviceHandle,
        state: &ControllerState,
    ) -> Result<(), OutputError> {
        self.targets
            .get_mut(&handle.0)
            .ok_or_else(|| OutputError::Backend("virtual controller no longer exists".into()))?
            .send(state)
            .map_err(|e| OutputError::Backend(describe(e)))
    }

    /// ViGEmBus hands a report to Windows only if the Xbox driver is waiting
    /// for one at that instant; otherwise the update is dropped without an
    /// error (measured through XInput). The driver also keeps its previous
    /// state in that case, so sending the same state again delivers it, and
    /// a state that did arrive is recognised as unchanged and ignored.
    ///
    /// For a DualShock 4 the same resend is harmless: the driver keeps the
    /// report and hands it to Windows on its next read either way.
    fn keep_alive(&mut self, handle: VirtualDeviceHandle) -> Result<(), OutputError> {
        let Some(p) = self.targets.get_mut(&handle.0) else {
            return Ok(());
        };
        p.resend().map_err(|e| OutputError::Backend(describe(e)))
    }

    /// XInput slot of an Xbox 360 device. A DualShock 4 has no XInput slot.
    fn player_index(&mut self, handle: VirtualDeviceHandle) -> Option<u8> {
        match self.targets.get_mut(&handle.0)? {
            Pad::Xbox { target, .. } => target
                .get_user_index()
                .ok()
                .and_then(|i| u8::try_from(i).ok())
                .filter(|i| *i < 4),
            Pad::Ds4 { .. } => None,
        }
    }

    fn disconnect(&mut self, handle: VirtualDeviceHandle) -> Result<(), OutputError> {
        if let Some(mut pad) = self.targets.remove(&handle.0) {
            // Neutral first (the manager also does this), then unplug.
            pad.unplug()
                .map_err(|e| OutputError::Backend(describe(e)))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_xbox_360_target_keeps_vigembus_default_identity() {
        let t = xbox360_target();
        let d = TargetId::XBOX360_WIRED;
        assert_eq!((t.vendor, t.product), (d.vendor, d.product));
    }
}
