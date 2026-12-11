//! The controller driver for GameSir controllers read through XInput.

use crate::report::XInputParser;
use crate::{slot_of_path, VENDOR_ID_GAMESIR};
use nexus_controller_core::{
    ConnectionType, ControllerDriver, ControllerModel, DeviceOrigin, HidDeviceInfo, Identification,
    ReportParser,
};

/// Claims the devices the XInput backend reports for GameSir controllers,
/// and nothing else: GameSir's own HID interfaces (found by the HID backend
/// under the same vendor ID) are never opened by it, so a controller is
/// never read twice.
#[derive(Debug, Default, Clone, Copy)]
pub struct GameSirXInputDriver;

/// Physical when Windows' USB device tree has a GameSir device with the same
/// IDs; unknown otherwise. (The identity check already rules out virtual
/// Xbox 360 controllers, so "unknown" is still read.)
fn origin(device: &HidDeviceInfo) -> DeviceOrigin {
    if device
        .ancestor_instance_ids
        .iter()
        .any(|a| a.to_ascii_uppercase().starts_with("USB\\"))
    {
        DeviceOrigin::Physical
    } else {
        DeviceOrigin::Unknown
    }
}

pub fn identify(device: &HidDeviceInfo) -> Option<Identification> {
    slot_of_path(&device.path)?;
    if device.vendor_id != VENDOR_ID_GAMESIR {
        return None;
    }
    Some(Identification {
        model: ControllerModel::GameSirG7Pro8K,
        // Wired and the 2.4 GHz receiver are both USB devices to Windows;
        // XInput does not say which link the controller itself uses.
        connection: ConnectionType::Usb,
        origin: origin(device),
    })
}

impl ControllerDriver for GameSirXInputDriver {
    fn name(&self) -> &'static str {
        "gamesir-xinput"
    }

    fn vendor_ids(&self) -> &'static [u16] {
        &[VENDOR_ID_GAMESIR]
    }

    fn identify(&self, device: &HidDeviceInfo) -> Option<Identification> {
        identify(device)
    }

    fn create_parser(&self, _identification: &Identification) -> Box<dyn ReportParser> {
        Box::new(XInputParser)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slot_path;

    fn xinput(slot: u8, vendor_id: u16, usb: bool) -> HidDeviceInfo {
        HidDeviceInfo {
            path: slot_path(slot),
            vendor_id,
            product_id: 0x1100,
            ancestor_instance_ids: if usb {
                vec![r"USB\VID_3537&PID_1100\5&1".into()]
            } else {
                vec![]
            },
            ..Default::default()
        }
    }

    #[test]
    fn gamesir_xinput_slots_are_claimed() {
        let id = identify(&xinput(0, VENDOR_ID_GAMESIR, true)).unwrap();
        assert_eq!(id.model, ControllerModel::GameSirG7Pro8K);
        assert_eq!(id.connection, ConnectionType::Usb);
        assert_eq!(id.origin, DeviceOrigin::Physical);
        let id = identify(&xinput(3, VENDOR_ID_GAMESIR, false)).unwrap();
        assert_eq!(id.origin, DeviceOrigin::Unknown);
    }

    #[test]
    fn gamesir_hid_interfaces_and_other_vendors_are_not_claimed() {
        let hid = HidDeviceInfo {
            path: r"\\?\hid#vid_3537&pid_1100&ig_00#1".into(),
            vendor_id: VENDOR_ID_GAMESIR,
            ..Default::default()
        };
        assert!(
            identify(&hid).is_none(),
            "the HID view of the same controller"
        );
        assert!(identify(&xinput(0, 0x045E, true)).is_none());
        let mut bad = xinput(0, VENDOR_ID_GAMESIR, true);
        bad.path = "xinput:slot9".into();
        assert!(identify(&bad).is_none());
    }

    #[test]
    fn the_driver_only_asks_for_gamesir_devices() {
        assert_eq!(GameSirXInputDriver.vendor_ids(), &[VENDOR_ID_GAMESIR]);
        let id = identify(&xinput(0, VENDOR_ID_GAMESIR, true)).unwrap();
        let mut p = GameSirXInputDriver.create_parser(&id);
        assert!(p.parse(&[]).is_err());
    }
}
