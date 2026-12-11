//! The XInput calls NEXUS makes, behind a trait so the polling loop, the
//! slot policy and the virtual-controller exclusion are tested without
//! Windows. The real implementation is in `windows.rs`.

use serde::Serialize;

/// `XINPUT_GAMEPAD`, field for field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gamepad {
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub thumb_lx: i16,
    pub thumb_ly: i16,
    pub thumb_rx: i16,
    pub thumb_ry: i16,
}

/// `XINPUT_STATE`: the packet number and the gamepad.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sample {
    /// `dwPacketNumber`. Changes when the driver has new state; whether it
    /// advances on every USB report or only on a change is driver-specific
    /// and recorded in the polling statistics, not assumed.
    pub packet: u32,
    pub pad: Gamepad,
}

/// USB identity of an XInput slot, from the undocumented
/// `XInputGetCapabilitiesEx` (xinput1_4 ordinal 108).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlotIdentity {
    pub vendor_id: u16,
    pub product_id: u16,
    pub revision: u16,
}

/// `XINPUT_BATTERY_INFORMATION.BatteryType`. Shown as reported; a wireless
/// receiver may well report itself as wired.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BatteryKind {
    Disconnected,
    Wired,
    Alkaline,
    Nimh,
    Unknown,
}

/// `XINPUT_BATTERY_INFORMATION.BatteryLevel` (four coarse steps, no percent).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum BatteryLevel {
    Empty,
    Low,
    Medium,
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatteryInfo {
    pub kind: BatteryKind,
    pub level: BatteryLevel,
}

/// A USB device node present in Windows' device tree (Plug and Play).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsbDevice {
    /// e.g. `USB\VID_3537&PID_xxxx\...`.
    pub instance_id: String,
    pub vendor_id: u16,
    pub product_id: u16,
    /// The product string the device itself reports over USB, if Windows
    /// has it (`DEVPKEY_Device_BusReportedDeviceDesc`).
    pub description: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApiError {
    /// `ERROR_DEVICE_NOT_CONNECTED`: nothing in this slot.
    NotConnected,
    /// Any other Windows error code.
    Failed(u32),
}

/// The XInput (and Plug and Play) calls the backend needs. All must be
/// cheap and non-blocking; `state` is called on the hot path.
pub trait XInputApi: Send + Sync {
    /// `Err` with a sentence if XInput cannot be used at all (not Windows,
    /// xinput1_4.dll missing).
    fn check(&self) -> Result<(), String>;
    /// Current state of `slot` (0–3). Uses `XInputGetStateEx` when present,
    /// so the Guide bit is filled in (see [`XInputApi::guide_supported`]).
    fn state(&self, slot: u8) -> Result<Sample, ApiError>;
    /// Whether `state` reports the Guide button.
    fn guide_supported(&self) -> bool;
    /// USB vendor and product of the device in `slot`; `None` when Windows
    /// does not say (the undocumented call is missing or fails), in which
    /// case NEXUS does not use the slot.
    fn identity(&self, slot: u8) -> Option<SlotIdentity>;
    fn battery(&self, slot: u8) -> Option<BatteryInfo>;
    /// Present USB device nodes of `vendor_id` (not interface functions).
    fn usb_devices(&self, vendor_id: u16) -> Vec<UsbDevice>;
}

/// Scripted XInput for tests: four slots whose contents tests change while
/// a connection reads them.
#[cfg(any(test, feature = "test-support"))]
pub mod scripted {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;

    #[derive(Clone, Debug, Default)]
    pub struct ScriptedSlot {
        pub sample: Option<Sample>,
        pub identity: Option<SlotIdentity>,
        pub battery: Option<BatteryInfo>,
        /// Returned instead of the sample when set.
        pub error: Option<u32>,
    }

    #[derive(Debug, Default)]
    pub struct ScriptedXInput {
        pub slots: Mutex<[ScriptedSlot; 4]>,
        pub usb: Mutex<Vec<UsbDevice>>,
        pub guide: bool,
        pub unavailable: Option<String>,
        /// Number of `state` calls, for tests that count polls.
        pub state_calls: AtomicU64,
    }

    impl ScriptedXInput {
        pub fn new() -> Self {
            Self {
                guide: true,
                ..Self::default()
            }
        }

        pub fn set(&self, slot: u8, f: impl FnOnce(&mut ScriptedSlot)) {
            f(&mut self.slots.lock().unwrap()[slot as usize]);
        }

        /// A connected pad in `slot` with this USB identity.
        pub fn plug(&self, slot: u8, vendor_id: u16, product_id: u16) {
            self.set(slot, |s| {
                *s = ScriptedSlot {
                    sample: Some(Sample::default()),
                    identity: Some(SlotIdentity {
                        vendor_id,
                        product_id,
                        revision: 0x0100,
                    }),
                    battery: None,
                    error: None,
                }
            });
        }

        pub fn unplug(&self, slot: u8) {
            self.set(slot, |s| *s = ScriptedSlot::default());
        }

        /// Sets the gamepad in `slot` and advances its packet number.
        pub fn press(&self, slot: u8, pad: Gamepad) {
            self.set(slot, |s| {
                let packet = s.sample.map_or(1, |p| p.packet.wrapping_add(1));
                s.sample = Some(Sample { packet, pad });
            });
        }

        /// Advances the packet number without changing the gamepad, as a
        /// driver that numbers every USB report would.
        pub fn tick_packet(&self, slot: u8) {
            self.set(slot, |s| {
                if let Some(p) = s.sample.as_mut() {
                    p.packet = p.packet.wrapping_add(1);
                }
            });
        }

        pub fn add_usb(&self, vendor_id: u16, product_id: u16, description: &str) {
            let mut usb = self.usb.lock().unwrap();
            let n = usb.len() + 1;
            usb.push(UsbDevice {
                instance_id: format!(r"USB\VID_{vendor_id:04X}&PID_{product_id:04X}\{n}"),
                vendor_id,
                product_id,
                description: Some(description.to_owned()),
            });
        }
    }

    impl XInputApi for ScriptedXInput {
        fn check(&self) -> Result<(), String> {
            match &self.unavailable {
                Some(why) => Err(why.clone()),
                None => Ok(()),
            }
        }
        fn state(&self, slot: u8) -> Result<Sample, ApiError> {
            self.state_calls.fetch_add(1, Ordering::Relaxed);
            let slots = self.slots.lock().unwrap();
            let s = &slots[slot as usize];
            if let Some(code) = s.error {
                return Err(ApiError::Failed(code));
            }
            s.sample.ok_or(ApiError::NotConnected)
        }
        fn guide_supported(&self) -> bool {
            self.guide
        }
        fn identity(&self, slot: u8) -> Option<SlotIdentity> {
            let slots = self.slots.lock().unwrap();
            let s = &slots[slot as usize];
            s.sample.and(s.identity)
        }
        fn battery(&self, slot: u8) -> Option<BatteryInfo> {
            self.slots.lock().unwrap()[slot as usize].battery
        }
        fn usb_devices(&self, vendor_id: u16) -> Vec<UsbDevice> {
            self.usb
                .lock()
                .unwrap()
                .iter()
                .filter(|d| d.vendor_id == vendor_id)
                .cloned()
                .collect()
        }
    }
}
