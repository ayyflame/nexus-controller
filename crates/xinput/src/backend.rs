//! XInput slots as NEXUS input devices.
//!
//! [`XInputBackend`] implements the device manager's [`HidBackend`], so an
//! XInput controller gets the same lifecycle as a HID one: discovery,
//! reconnection with backoff, one reader thread per controller, the
//! engine's processing, macros and virtual output. Each XInput slot (user
//! index 0–3) is one device, with the path `xinput:slot<N>`.

use crate::api::{ApiError, SlotIdentity, UsbDevice, XInputApi};
use crate::connection::{Pacer, XInputConnection};
use crate::exclusion::{self, SlotOverview, SlotUse, VirtualSlots};
use crate::report::REPORT_LEN;
use crate::{slot_of_path, slot_path, SLOTS, VENDOR_ID_GAMESIR};
use nexus_controller_core::{HidConnection, HidDeviceInfo, HidError};
use nexus_device_manager::HidBackend;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// After a GameSir USB device appears without an XInput slot yet (Windows
/// assigns the slot moments after the device arrives), the device manager
/// is asked to scan again soon for this long.
pub const SLOT_WAIT: Duration = Duration::from_secs(5);

pub type PacerFactory = Arc<dyn Fn() -> Box<dyn Pacer> + Send + Sync>;

/// HID usage of a game pad, reported for XInput devices so diagnostics
/// group them with other game controllers.
const USAGE_PAGE_GENERIC_DESKTOP: u16 = 0x01;
const USAGE_GAMEPAD: u16 = 0x05;

pub struct XInputBackend {
    api: Arc<dyn XInputApi>,
    pacer: PacerFactory,
    virtual_slots: VirtualSlots,
    /// Since when a GameSir USB device has been present with no usable slot.
    waiting_since: Mutex<Option<Instant>>,
}

impl XInputBackend {
    /// `virtual_slots`: the set the engine keeps up to date with the XInput
    /// slots of its own virtual controllers.
    pub fn new(api: Arc<dyn XInputApi>, pacer: PacerFactory, virtual_slots: VirtualSlots) -> Self {
        Self {
            api,
            pacer,
            virtual_slots,
            waiting_since: Mutex::new(None),
        }
    }

    /// What is in `slot`, and the device info if NEXUS should read it.
    fn inspect(
        &self,
        slot: u8,
        virtual_mask: u8,
        vendor_ids: &[u16],
        usb: &[UsbDevice],
    ) -> (SlotUse, Option<HidDeviceInfo>) {
        let flagged = virtual_mask & (1 << slot) != 0;
        match self.api.state(slot) {
            Ok(_) => {}
            Err(ApiError::NotConnected) => return (SlotUse::Empty, None),
            Err(ApiError::Failed(code)) => return (SlotUse::Error { code }, None),
        }
        let identity = self.api.identity(slot);
        // The engine's report says this is NEXUS's own controller. Shown as
        // such only if XInput's identity fits (045E:028E, or none); a
        // GameSir there is read (exclusion layer 2), and any other device is
        // shown as itself and not read (layer 1).
        if flagged && exclusion::could_be_nexus_virtual(identity.as_ref()) {
            debug_assert!(exclusion::flag_applies(identity.as_ref()));
            return (SlotUse::NexusVirtual, None);
        }
        let Some(id) = identity else {
            return (SlotUse::Unidentified, None);
        };
        if !is_supported(&id) || !vendor_ids.contains(&id.vendor_id) {
            return (
                SlotUse::NotSupported {
                    vendor_id: id.vendor_id,
                    product_id: id.product_id,
                },
                None,
            );
        }
        // XInput doesn't say which USB device a slot is. With one matching
        // USB device it is that one; with several (two identical pads)
        // NEXUS can't tell which, so it names none rather than guess.
        let mut matching = usb
            .iter()
            .filter(|d| d.vendor_id == id.vendor_id && d.product_id == id.product_id);
        let first = matching.next();
        let node = first.filter(|_| matching.next().is_none());
        let seen_on_usb = first.is_some();
        let description = first.and_then(|d| d.description.clone());
        let info = HidDeviceInfo {
            path: slot_path(slot),
            vendor_id: id.vendor_id,
            product_id: id.product_id,
            release_number: id.revision,
            usage_page: USAGE_PAGE_GENERIC_DESKTOP,
            usage: USAGE_GAMEPAD,
            input_report_len: REPORT_LEN as u16,
            output_report_len: 0,
            feature_report_len: 0,
            manufacturer: Some("GameSir".into()),
            product: Some(
                description
                    .clone()
                    .unwrap_or_else(|| "GameSir controller (XInput)".into()),
            ),
            serial_number: None,
            instance_id: node.map(|d| d.instance_id.clone()),
            ancestor_instance_ids: node
                .map(|d| vec![d.instance_id.clone()])
                .unwrap_or_default(),
        };
        (
            SlotUse::Used {
                vendor_id: id.vendor_id,
                product_id: id.product_id,
                description,
                physical: seen_on_usb,
            },
            Some(info),
        )
    }
}

/// Controllers NEXUS reads through XInput: GameSir's (vendor `0x3537`),
/// any product. Every other XInput device, including all Xbox 360
/// compatible virtual controllers (`045E:028E`), is left alone.
pub fn is_supported(id: &SlotIdentity) -> bool {
    id.vendor_id == VENDOR_ID_GAMESIR
}

impl HidBackend for XInputBackend {
    fn name(&self) -> &'static str {
        "xinput"
    }

    fn is_available(&self) -> bool {
        self.api.check().is_ok()
    }

    fn enumerate(&self, vendor_ids: &[u16]) -> Result<Vec<HidDeviceInfo>, HidError> {
        self.api.check().map_err(HidError::Unsupported)?;
        if !vendor_ids.contains(&VENDOR_ID_GAMESIR) {
            *self.waiting_since.lock().unwrap_or_else(|e| e.into_inner()) = None;
            return Ok(Vec::new());
        }
        let virtual_mask = self.virtual_slots.mask();
        let usb = self.api.usb_devices(VENDOR_ID_GAMESIR);
        let mut found = Vec::new();
        let mut overview = Vec::with_capacity(SLOTS as usize);
        for slot in 0..SLOTS {
            let (status, info) = self.inspect(slot, virtual_mask, vendor_ids, &usb);
            overview.push(SlotOverview { slot, status });
            found.extend(info);
        }
        exclusion::publish_overview(overview);
        let mut waiting = self.waiting_since.lock().unwrap_or_else(|e| e.into_inner());
        if !usb.is_empty() && found.is_empty() {
            waiting.get_or_insert_with(Instant::now);
        } else {
            *waiting = None;
        }
        Ok(found)
    }

    fn handles(&self, device: &HidDeviceInfo) -> bool {
        slot_of_path(&device.path).is_some()
    }

    fn rescan_soon(&self) -> bool {
        self.waiting_since
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some_and(|t| t.elapsed() < SLOT_WAIT)
    }

    fn open(&self, device: &HidDeviceInfo) -> Result<Box<dyn HidConnection>, HidError> {
        let slot = slot_of_path(&device.path).ok_or(HidError::NotFound)?;
        // Only a slot XInput identifies as a supported controller is opened,
        // whatever the engine's virtual-slot report says (exclusion layer 2).
        let identity = self.api.identity(slot).ok_or(HidError::NotFound)?;
        if !is_supported(&identity)
            || identity.vendor_id != device.vendor_id
            || identity.product_id != device.product_id
        {
            // The slot changed hands since the scan.
            return Err(HidError::NotFound);
        }
        match self.api.state(slot) {
            Ok(_) => {}
            Err(ApiError::NotConnected) => return Err(HidError::NotFound),
            Err(ApiError::Failed(code)) => {
                return Err(HidError::Io(format!(
                    "XInputGetState({slot}) failed with Windows error {code}"
                )))
            }
        }
        Ok(Box::new(XInputConnection::new(
            self.api.clone(),
            slot,
            identity,
            (self.pacer)(),
            self.virtual_slots.clone(),
        )))
    }
}

/// XInput on a platform without it: never finds anything and says why.
#[derive(Debug, Default)]
pub struct UnavailableXInput;

impl XInputApi for UnavailableXInput {
    fn check(&self) -> Result<(), String> {
        Err(format!(
            "XInput is only available on Windows; this build is running on {}",
            std::env::consts::OS
        ))
    }
    fn state(&self, _: u8) -> Result<crate::api::Sample, ApiError> {
        Err(ApiError::NotConnected)
    }
    fn guide_supported(&self) -> bool {
        false
    }
    fn identity(&self, _: u8) -> Option<SlotIdentity> {
        None
    }
    fn battery(&self, _: u8) -> Option<crate::api::BatteryInfo> {
        None
    }
    fn usb_devices(&self, _: u16) -> Vec<UsbDevice> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::scripted::ScriptedXInput;
    use crate::connection::fake::{FakeClock, FakePacer};

    const PID_WIRED: u16 = 0x1100;
    const PID_RECEIVER: u16 = 0x1101;

    fn backend(api: Arc<ScriptedXInput>, virtual_mask: u8) -> XInputBackend {
        let clock = FakeClock::new();
        let slots = VirtualSlots::new();
        slots.set(virtual_mask);
        XInputBackend::new(
            api,
            Arc::new(move || Box::new(FakePacer::new(clock.clone())) as Box<dyn Pacer>),
            slots,
        )
    }

    #[test]
    fn a_gamesir_controller_is_found_with_its_usb_name() {
        let api = Arc::new(ScriptedXInput::new());
        api.plug(1, VENDOR_ID_GAMESIR, PID_WIRED);
        api.add_usb(VENDOR_ID_GAMESIR, PID_WIRED, "GameSir-G7 Pro 8K");
        let b = backend(api, 0);
        let found = b.enumerate(&[VENDOR_ID_GAMESIR]).unwrap();
        assert_eq!(found.len(), 1);
        let d = &found[0];
        assert_eq!(d.path, "xinput:slot1");
        assert_eq!((d.vendor_id, d.product_id), (VENDOR_ID_GAMESIR, PID_WIRED));
        assert_eq!(d.product.as_deref(), Some("GameSir-G7 Pro 8K"));
        assert!(d.ancestor_instance_ids[0].starts_with(r"USB\VID_3537&PID_1100"));
        assert_eq!(d.input_report_len as usize, REPORT_LEN);
    }

    #[test]
    fn without_a_usb_name_the_controller_is_still_found() {
        let api = Arc::new(ScriptedXInput::new());
        api.plug(0, VENDOR_ID_GAMESIR, PID_RECEIVER);
        let found = backend(api, 0).enumerate(&[VENDOR_ID_GAMESIR]).unwrap();
        assert_eq!(
            found[0].product.as_deref(),
            Some("GameSir controller (XInput)")
        );
        assert!(found[0].ancestor_instance_ids.is_empty());
    }

    #[test]
    fn xbox_360_compatible_pads_and_virtual_controllers_are_never_used() {
        let api = Arc::new(ScriptedXInput::new());
        api.plug(0, 0x045E, 0x028E); // ViGEmBus virtual pad (or a real 360 pad)
        api.plug(1, 0x045E, 0x0B12); // Xbox Series pad
        api.plug(2, VENDOR_ID_GAMESIR, PID_WIRED);
        let found = backend(api, 0).enumerate(&[VENDOR_ID_GAMESIR]).unwrap();
        assert_eq!(
            found.iter().map(|d| d.path.as_str()).collect::<Vec<_>>(),
            ["xinput:slot2"]
        );
    }

    #[test]
    fn a_slot_without_a_reported_identity_is_never_used() {
        let api = Arc::new(ScriptedXInput::new());
        api.plug(0, VENDOR_ID_GAMESIR, PID_WIRED);
        api.set(0, |s| s.identity = None);
        let b = backend(api, 0);
        assert!(b.enumerate(&[VENDOR_ID_GAMESIR]).unwrap().is_empty());
    }

    fn paths(found: &[HidDeviceInfo]) -> Vec<&str> {
        found.iter().map(|d| d.path.as_str()).collect()
    }

    /// What the backend makes of every slot under `mask`.
    fn statuses(b: &XInputBackend, mask: u8) -> Vec<SlotUse> {
        (0..SLOTS)
            .map(|slot| b.inspect(slot, mask, &[VENDOR_ID_GAMESIR], &[]).0)
            .collect()
    }

    #[test]
    fn exclusion_layer_two_against_xinput_identity() {
        // 1. Player index 0 in XInput slot 0 (the report is right): NEXUS's
        //    virtual controller is skipped, the GameSir beside it is read.
        let api = Arc::new(ScriptedXInput::new());
        api.plug(0, 0x045E, 0x028E);
        api.plug(1, VENDOR_ID_GAMESIR, PID_WIRED);
        let b = backend(api.clone(), 0b0001);
        let found = b.enumerate(&[VENDOR_ID_GAMESIR]).unwrap();
        assert_eq!(paths(&found), ["xinput:slot1"]);
        assert_eq!(statuses(&b, 0b0001)[0], SlotUse::NexusVirtual);
        assert!(b.open(&found[0]).is_ok());

        // 2. Player index 0 for a virtual controller that Windows put in
        //    XInput slot 1 (seen on Windows 11 ARM64): slot 0 is the
        //    GameSir. It is still found and opened; the virtual controller
        //    is still left alone by its identity.
        let api = Arc::new(ScriptedXInput::new());
        api.plug(0, VENDOR_ID_GAMESIR, PID_WIRED);
        api.plug(1, 0x045E, 0x028E);
        let b = backend(api.clone(), 0b0001);
        let found = b.enumerate(&[VENDOR_ID_GAMESIR]).unwrap();
        assert_eq!(paths(&found), ["xinput:slot0"]);
        let st = statuses(&b, 0b0001);
        assert!(matches!(st[0], SlotUse::Used { .. }), "{st:?}");
        assert!(
            matches!(
                st[1],
                SlotUse::NotSupported {
                    vendor_id: 0x045E,
                    ..
                }
            ),
            "{st:?}"
        );
        assert!(
            b.open(&found[0]).is_ok(),
            "a wrong report never blocks a GameSir"
        );

        // 3. Several controllers, with a report naming each slot in turn:
        //    both GameSirs are always found, the virtual pad never.
        let api = Arc::new(ScriptedXInput::new());
        api.plug(0, VENDOR_ID_GAMESIR, PID_WIRED);
        api.plug(1, 0x045E, 0x028E);
        api.plug(2, VENDOR_ID_GAMESIR, PID_RECEIVER);
        api.plug(3, 0x045E, 0x028E); // another program's virtual pad
        for mask in 0..16u8 {
            let found = backend(api.clone(), mask)
                .enumerate(&[VENDOR_ID_GAMESIR])
                .unwrap();
            assert_eq!(
                paths(&found),
                ["xinput:slot0", "xinput:slot2"],
                "mask {mask:04b}"
            );
        }

        // 4. No report at all (ViGEmBus gave no index): identity alone.
        let found = backend(api.clone(), 0)
            .enumerate(&[VENDOR_ID_GAMESIR])
            .unwrap();
        assert_eq!(paths(&found), ["xinput:slot0", "xinput:slot2"]);

        // 5. A flagged slot whose identity Windows does not report is
        //    skipped as NEXUS's own (fail safe), and never opened.
        let api = Arc::new(ScriptedXInput::new());
        api.plug(2, VENDOR_ID_GAMESIR, PID_WIRED);
        api.set(2, |s| s.identity = None);
        let b = backend(api.clone(), 0b0100);
        assert!(b.enumerate(&[VENDOR_ID_GAMESIR]).unwrap().is_empty());
        assert_eq!(statuses(&b, 0b0100)[2], SlotUse::NexusVirtual);
        let mut info = found[0].clone();
        info.path = slot_path(2);
        assert!(matches!(b.open(&info), Err(HidError::NotFound)));

        // 6. Disconnect and reconnect of the GameSir under a wrong report:
        //    gone while unplugged, found again when back.
        let api = Arc::new(ScriptedXInput::new());
        api.plug(0, VENDOR_ID_GAMESIR, PID_WIRED);
        api.plug(1, 0x045E, 0x028E);
        let b = backend(api.clone(), 0b0001);
        api.unplug(0);
        assert!(b.enumerate(&[VENDOR_ID_GAMESIR]).unwrap().is_empty());
        api.plug(0, VENDOR_ID_GAMESIR, PID_WIRED);
        let found = b.enumerate(&[VENDOR_ID_GAMESIR]).unwrap();
        assert_eq!(paths(&found), ["xinput:slot0"]);
        assert!(b.open(&found[0]).is_ok());
    }

    #[test]
    fn a_reported_slot_is_shown_as_what_xinput_identifies_there() {
        let api = Arc::new(ScriptedXInput::new());
        api.plug(0, 0x045E, 0x0B12); // an Xbox Series pad
        api.plug(1, 0x045E, 0x028E); // could be NEXUS's
        api.plug(2, VENDOR_ID_GAMESIR, PID_WIRED);
        api.plug(3, VENDOR_ID_GAMESIR, PID_WIRED);
        api.set(3, |s| s.identity = None); // identity not reported
        let b = backend(api, 0b1111);
        let st = statuses(&b, 0b1111);
        assert_eq!(
            st[0],
            SlotUse::NotSupported {
                vendor_id: 0x045E,
                product_id: 0x0B12
            },
            "not NEXUS's (wrong ID), and not read"
        );
        assert_eq!(st[1], SlotUse::NexusVirtual);
        assert!(matches!(st[2], SlotUse::Used { .. }), "{st:?}");
        assert_eq!(st[3], SlotUse::NexusVirtual, "unknown identity: fail safe");
        let found = b.enumerate(&[VENDOR_ID_GAMESIR]).unwrap();
        assert_eq!(paths(&found), ["xinput:slot2"]);
        let id = |vendor_id, product_id| SlotIdentity {
            vendor_id,
            product_id,
            revision: 0,
        };
        assert!(exclusion::could_be_nexus_virtual(None));
        assert!(exclusion::could_be_nexus_virtual(Some(&id(0x045E, 0x028E))));
        assert!(!exclusion::could_be_nexus_virtual(Some(&id(
            0x045E, 0x0B12
        ))));
        assert!(!exclusion::could_be_nexus_virtual(Some(&id(
            VENDOR_ID_GAMESIR,
            PID_WIRED
        ))));
    }

    #[test]
    fn the_flag_applies_to_every_identity_except_a_supported_one() {
        let id = |vendor_id, product_id| SlotIdentity {
            vendor_id,
            product_id,
            revision: 0x0100,
        };
        assert!(exclusion::flag_applies(None));
        assert!(exclusion::flag_applies(Some(&id(0x045E, 0x028E))));
        assert!(exclusion::flag_applies(Some(&id(0x045E, 0x0B12))));
        assert!(!exclusion::flag_applies(Some(&id(
            VENDOR_ID_GAMESIR,
            PID_WIRED
        ))));
        assert!(!exclusion::flag_applies(Some(&id(
            VENDOR_ID_GAMESIR,
            0xFFFF
        ))));
    }

    #[test]
    fn two_physical_controllers_are_two_devices() {
        let api = Arc::new(ScriptedXInput::new());
        api.plug(0, VENDOR_ID_GAMESIR, PID_WIRED);
        api.plug(3, VENDOR_ID_GAMESIR, PID_RECEIVER);
        let found = backend(api, 0).enumerate(&[VENDOR_ID_GAMESIR]).unwrap();
        let paths: Vec<_> = found.iter().map(|d| d.path.clone()).collect();
        assert_eq!(paths, ["xinput:slot0", "xinput:slot3"]);
    }

    #[test]
    fn two_identical_controllers_are_not_given_a_guessed_usb_device() {
        let api = Arc::new(ScriptedXInput::new());
        api.plug(0, VENDOR_ID_GAMESIR, PID_WIRED);
        api.plug(1, VENDOR_ID_GAMESIR, PID_WIRED);
        api.add_usb(VENDOR_ID_GAMESIR, PID_WIRED, "GameSir-G7 Pro 8K");
        api.add_usb(VENDOR_ID_GAMESIR, PID_WIRED, "GameSir-G7 Pro 8K");
        let found = backend(api, 0).enumerate(&[VENDOR_ID_GAMESIR]).unwrap();
        assert_eq!(found.len(), 2);
        for d in &found {
            assert_eq!(
                d.instance_id, None,
                "XInput can't say which one: none named"
            );
            assert!(d.ancestor_instance_ids.is_empty());
            assert_eq!(d.product.as_deref(), Some("GameSir-G7 Pro 8K"));
        }
    }

    #[test]
    fn nothing_is_queried_unless_a_driver_asked_for_gamesir() {
        let api = Arc::new(ScriptedXInput::new());
        api.plug(0, VENDOR_ID_GAMESIR, PID_WIRED);
        let b = backend(api.clone(), 0);
        assert!(b.enumerate(&[0x054C]).unwrap().is_empty());
        assert_eq!(
            api.state_calls.load(std::sync::atomic::Ordering::Relaxed),
            0
        );
    }

    #[test]
    fn open_rechecks_the_slot() {
        let api = Arc::new(ScriptedXInput::new());
        api.plug(2, VENDOR_ID_GAMESIR, PID_WIRED);
        let b = backend(api.clone(), 0);
        let info = b.enumerate(&[VENDOR_ID_GAMESIR]).unwrap().remove(0);
        assert!(b.open(&info).is_ok());
        api.plug(2, 0x045E, 0x028E);
        assert!(
            matches!(b.open(&info), Err(HidError::NotFound)),
            "slot changed hands"
        );
        api.unplug(2);
        assert!(matches!(b.open(&info), Err(HidError::NotFound)));
        let mut bogus = info.clone();
        bogus.path = r"\\?\hid#vid_3537&pid_1100#x".into();
        assert!(
            matches!(b.open(&bogus), Err(HidError::NotFound)),
            "not an XInput path"
        );
    }

    #[test]
    fn a_new_usb_controller_without_a_slot_yet_asks_for_a_quick_rescan() {
        let api = Arc::new(ScriptedXInput::new());
        let b = backend(api.clone(), 0);
        b.enumerate(&[VENDOR_ID_GAMESIR]).unwrap();
        assert!(!b.rescan_soon(), "nothing plugged in");
        api.add_usb(VENDOR_ID_GAMESIR, PID_WIRED, "GameSir-G7 Pro 8K");
        b.enumerate(&[VENDOR_ID_GAMESIR]).unwrap();
        assert!(b.rescan_soon(), "USB device present, XInput slot not yet");
        api.plug(0, VENDOR_ID_GAMESIR, PID_WIRED);
        assert_eq!(b.enumerate(&[VENDOR_ID_GAMESIR]).unwrap().len(), 1);
        assert!(!b.rescan_soon(), "found");
    }

    #[test]
    fn only_xinput_paths_are_handled() {
        let b = backend(Arc::new(ScriptedXInput::new()), 0);
        let mut d = HidDeviceInfo {
            path: slot_path(2),
            ..Default::default()
        };
        assert!(b.handles(&d));
        d.path = r"\\?\hid#vid_054c&pid_0ce6#1".into();
        assert!(!b.handles(&d));
    }

    #[test]
    fn an_unavailable_xinput_says_so() {
        let b = XInputBackend::new(
            Arc::new(UnavailableXInput),
            Arc::new(|| Box::new(crate::connection::SleepPacer) as Box<dyn Pacer>),
            VirtualSlots::new(),
        );
        assert!(!b.is_available());
        assert!(matches!(
            b.enumerate(&[VENDOR_ID_GAMESIR]),
            Err(HidError::Unsupported(m)) if m.contains("only available on Windows")
        ));
    }
}
