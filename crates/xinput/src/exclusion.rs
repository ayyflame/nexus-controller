//! Keeping NEXUS from reading its own virtual Xbox 360 controller.
//!
//! The virtual controller NEXUS creates through ViGEmBus is an XInput
//! controller too. Reading it back as input would feed every frame NEXUS
//! sends straight back into NEXUS: a feedback loop. Three layers prevent
//! that:
//!
//! 1. **Identity.** A slot is only used when XInput reports a supported
//!    vendor's USB ID for it (GameSir, `0x3537`). ViGEmBus's virtual pad
//!    reports Microsoft's Xbox 360 ID (`045E:028E`), as do real Xbox 360
//!    pads, so such slots are never used. A slot whose identity Windows
//!    does not report is never used either (fail safe). This layer alone
//!    keeps NEXUS's own controller out.
//! 2. **Reported virtual slots, checked against XInput.** The engine
//!    passes on the slot ViGEmBus reports for each virtual controller it
//!    created ([`VirtualSlots`]). A flagged slot is skipped, and a
//!    connection reading one re-checks the slot's identity at once instead
//!    of at the next periodic re-check, **unless XInput identifies a
//!    supported controller there** ([`flag_applies`]): then the report is
//!    wrong, and the controller is read as normal.
//! 3. **Re-check while reading.** A connection re-reads its slot's identity
//!    every [`crate::connection::IDENTITY_RECHECK`] and stops if another
//!    device took the slot.
//!
//! Why layer 2 yields to layer 1: ViGEmBus's "user index" is not a slot
//! number Windows hands out. ViGEmBus derives it from the player LED that
//! Windows' Xbox driver last lit on the virtual pad (the `01 03 02..05` LED
//! command; see `XusbPdo.cpp` in ViGEmBus), so it is only right where that
//! driver lights LED *n* for slot *n*. On GitHub's Windows 11 ARM64 test
//! machine it was not: a virtual pad in XInput slot 1 reported user index
//! 0, the slot of the controller beside it. Trusting the report over XInput
//! would have blocked that controller (a real GameSir, on a PC like that).
//! NEXUS's own virtual controllers always report `045E:028E`, so a slot
//! XInput identifies as a GameSir cannot be one of them.

use crate::api::SlotIdentity;
use crate::backend::is_supported;
use serde::Serialize;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

/// The XInput slots held by NEXUS's own virtual controllers (bit `n` is
/// slot `n`). Shared between the engine, which knows its virtual
/// controllers, and the XInput backend and connections, which must skip
/// them. Each engine has its own set.
#[derive(Clone, Debug, Default)]
pub struct VirtualSlots(Arc<AtomicU8>);

impl VirtualSlots {
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the whole set.
    pub fn set(&self, mask: u8) {
        self.0.store(mask & 0x0F, Ordering::Release);
    }

    pub fn mask(&self) -> u8 {
        self.0.load(Ordering::Acquire)
    }

    pub fn contains(&self, slot: u8) -> bool {
        slot < 4 && self.mask() & (1 << slot) != 0
    }
}

/// The USB ID every NEXUS virtual Xbox 360 controller reports through
/// XInput (ViGEmBus's Xbox 360 target, Microsoft's wired Xbox 360 pad).
pub const NEXUS_VIRTUAL_ID: (u16, u16) = (0x045E, 0x028E);

/// Whether a slot with this XInput identity could hold one of NEXUS's own
/// virtual controllers: it reports [`NEXUS_VIRTUAL_ID`], or Windows doesn't
/// say (unknown counts as "could", fail safe).
pub fn could_be_nexus_virtual(identity: Option<&SlotIdentity>) -> bool {
    identity.is_none_or(|i| (i.vendor_id, i.product_id) == NEXUS_VIRTUAL_ID)
}

/// Whether a slot flagged as one of NEXUS's own virtual controllers should
/// be treated as one, given the identity XInput reports for it now: yes,
/// unless XInput identifies a supported controller (GameSir) there, which
/// NEXUS's virtual controllers (always `045E:028E`) never are. A slot with
/// no reported identity counts as flagged (fail safe).
pub fn flag_applies(identity: Option<&SlotIdentity>) -> bool {
    !identity.is_some_and(is_supported)
}

/// Mask for a list of slots (values above 3 are ignored).
pub fn mask_of(slots: impl IntoIterator<Item = u8>) -> u8 {
    slots
        .into_iter()
        .filter(|s| *s < 4)
        .fold(0, |m, s| m | (1 << s))
}

/// What NEXUS found in one XInput slot at the last scan. Shown in
/// diagnostics so a controller that is not used says why.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SlotUse {
    #[default]
    Empty,
    /// One of NEXUS's own virtual controllers: reported by the engine, and
    /// XInput reports 045E:028E (or no identity) for it. A reported slot
    /// holding anything else is shown as what XInput identifies.
    NexusVirtual,
    /// Connected, but Windows did not report its USB identity: not used.
    Unidentified,
    /// Another vendor's controller (including any Xbox 360-compatible
    /// virtual controller): not used.
    NotSupported { vendor_id: u16, product_id: u16 },
    /// Read by NEXUS. If this slot is also in the engine's virtual-slot
    /// report, that report is wrong here (see the module notes) and is
    /// ignored; the engine shows it as an index conflict.
    Used {
        vendor_id: u16,
        product_id: u16,
        description: Option<String>,
        /// Seen in Windows' USB device tree (a physical device).
        physical: bool,
    },
    /// XInputGetState failed with another error.
    Error { code: u32 },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlotOverview {
    pub slot: u8,
    pub status: SlotUse,
}

static OVERVIEW: Mutex<Vec<SlotOverview>> = Mutex::new(Vec::new());

pub(crate) fn publish_overview(slots: Vec<SlotOverview>) {
    *OVERVIEW.lock().unwrap_or_else(|e| e.into_inner()) = slots;
}

/// The four XInput slots as of the last scan (empty before the first scan
/// or where XInput is unavailable).
pub fn slot_overview() -> Vec<SlotOverview> {
    OVERVIEW.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_slot_sets_are_shared_by_clones_and_independent_otherwise() {
        let a = VirtualSlots::new();
        let a2 = a.clone();
        let b = VirtualSlots::new();
        a.set(0b0110);
        assert!(a2.contains(1) && a2.contains(2) && !a2.contains(0));
        assert_eq!(b.mask(), 0);
        a.set(0xFF);
        assert_eq!(a.mask(), 0x0F, "only four slots");
        assert!(!a.contains(4));
    }

    #[test]
    fn masks_cover_only_the_four_xinput_slots() {
        assert_eq!(mask_of([0, 2]), 0b0101);
        assert_eq!(mask_of([3, 4, 200]), 0b1000);
        assert_eq!(mask_of([]), 0);
    }

    #[test]
    fn slot_use_serializes_for_the_frontend() {
        let s = SlotUse::Used {
            vendor_id: 0x3537,
            product_id: 0x1022,
            description: None,
            physical: true,
        };
        assert_eq!(
            serde_json::to_string(&s).unwrap(),
            r#"{"kind":"used","vendorId":13623,"productId":4130,"description":null,"physical":true}"#
        );
        assert_eq!(
            serde_json::to_string(&SlotUse::NexusVirtual).unwrap(),
            r#"{"kind":"nexusVirtual"}"#
        );
    }
}
