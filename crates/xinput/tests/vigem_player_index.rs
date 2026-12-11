//! Real-driver record of ViGEmBus's "player index" against the XInput slot
//! Windows actually gave each virtual controller, in several plug orders,
//! with a disconnect and reconnect.
//!
//! ViGEmBus's index is the player LED that Windows' Xbox driver last lit on
//! the virtual pad (ViGEmBus `XusbPdo.cpp`: LED commands `01 03 02..05` map
//! to 0..3), not a slot Windows hands out. This test prints both for every
//! pad so a machine's behaviour is on record. The pads have distinct USB
//! IDs, so XInput's identity call tells which pad is in which slot with no
//! guessing from plug order.
//!
//! Asserted: each pad is in exactly one XInput slot; and, in every
//! arrangement, NEXUS still lists the GameSir stand-in when the engine
//! passes on ViGEmBus's index for the 045E:028E pad (what NEXUS's own
//! virtual controller reports), right or wrong. Not asserted: that the
//! index matches the slot.
//!
//! Needs Windows with ViGEmBus, so it is `#[ignore]`d. Run it only on a
//! throwaway machine or one that already has ViGEmBus:
//!
//! ```text
//! cargo test --release -p nexus-xinput --test vigem_player_index -- --ignored --nocapture --test-threads=1
//! ```
#![cfg(windows)]

use nexus_device_manager::HidBackend;
use nexus_xinput::exclusion::{slot_overview, SlotUse};
use nexus_xinput::{platform_backend, VirtualSlots, VENDOR_ID_GAMESIR};
use std::time::{Duration, Instant};
use vigem_client::{Client, TargetId, Xbox360Wired};

/// (name, vendor, product). The 045E:028E pad stands for NEXUS's own
/// virtual controller, the 3537 pad for a GameSir.
const NEXUS: (&str, u16, u16) = ("nexus-like 045E:028E", 0x045E, 0x028E);
const GAMESIR: (&str, u16, u16) = ("gamesir-like 3537:1022", VENDOR_ID_GAMESIR, 0x1022);
const OTHER_A: (&str, u16, u16) = ("other 1234:0002", 0x1234, 0x0002);
const OTHER_B: (&str, u16, u16) = ("other 1234:0003", 0x1234, 0x0003);

struct Pad<'a> {
    name: &'static str,
    vid: u16,
    pid: u16,
    target: Xbox360Wired<&'a Client>,
}

fn plug<'a>(client: &'a Client, (name, vid, pid): (&'static str, u16, u16)) -> Pad<'a> {
    let mut target = Xbox360Wired::new(
        client,
        TargetId {
            vendor: vid,
            product: pid,
        },
    );
    target
        .plugin()
        .expect("ViGEmBus refused the virtual controller");
    target
        .wait_ready()
        .expect("virtual controller never became ready");
    Pad {
        name,
        vid,
        pid,
        target,
    }
}

/// Scans (which publishes the slot overview) and returns each slot's
/// identity.
fn identities(backend: &dyn HidBackend) -> [Option<(u16, u16)>; 4] {
    backend.enumerate(&[VENDOR_ID_GAMESIR]).unwrap();
    let mut out = [None; 4];
    for s in slot_overview() {
        out[s.slot as usize] = match s.status {
            SlotUse::Used {
                vendor_id,
                product_id,
                ..
            }
            | SlotUse::NotSupported {
                vendor_id,
                product_id,
            } => Some((vendor_id, product_id)),
            _ => None,
        };
    }
    out
}

fn slot_of(ids: &[Option<(u16, u16)>; 4], pad: &Pad) -> Vec<u8> {
    (0..4u8)
        .filter(|s| ids[*s as usize] == Some((pad.vid, pad.pid)))
        .collect()
}

/// Waits until every pad is in exactly one slot.
fn settled(backend: &dyn HidBackend, pads: &[Pad]) -> [Option<(u16, u16)>; 4] {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let ids = identities(backend);
        if pads.iter().all(|p| slot_of(&ids, p).len() == 1) {
            return ids;
        }
        assert!(
            Instant::now() < deadline,
            "pads never each got one XInput slot: {ids:04X?}"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[derive(Default)]
struct Tally {
    rows: u32,
    agree: u32,
}

/// Prints every pad's XInput slot and ViGEmBus index now, after 0.5 s and
/// after 2 s, and checks that NEXUS lists the GameSir stand-in under the
/// virtual-slot report the engine would publish.
fn record(
    label: &str,
    backend: &dyn HidBackend,
    slots: &VirtualSlots,
    pads: &mut [Pad],
    t: &mut Tally,
) {
    let start = Instant::now();
    for at in [
        Duration::ZERO,
        Duration::from_millis(500),
        Duration::from_secs(2),
    ] {
        std::thread::sleep(at.saturating_sub(start.elapsed()));
        let ids = settled(backend, pads);
        for p in pads.iter_mut() {
            let slot = slot_of(&ids, p)[0];
            let index = p.target.get_user_index().ok();
            let agree = index == Some(u32::from(slot));
            t.rows += 1;
            t.agree += u32::from(agree);
            println!(
                "PLAYER-INDEX {label:<34} t+{:>4} ms  {:<24} XInput slot {slot}  ViGEm index {index:?}  {}",
                start.elapsed().as_millis(),
                p.name,
                if agree { "agree" } else { "DIFFER" }
            );
        }
        // What the engine would publish for its own (045E:028E) pad.
        let nexus_index = pads
            .iter_mut()
            .find(|p| (p.vid, p.pid) == (NEXUS.1, NEXUS.2))
            .and_then(|p| p.target.get_user_index().ok())
            .filter(|i| *i < 4);
        slots.set(nexus_index.map_or(0, |i| 1 << i));
        if pads.iter().any(|p| p.vid == VENDOR_ID_GAMESIR) {
            let gamesir_slot = (0..4u8)
                .find(|s| ids[*s as usize].is_some_and(|(v, _)| v == VENDOR_ID_GAMESIR))
                .unwrap();
            let listed = backend.enumerate(&[VENDOR_ID_GAMESIR]).unwrap();
            assert_eq!(
                listed.iter().map(|d| d.path.clone()).collect::<Vec<_>>(),
                vec![format!("xinput:slot{gamesir_slot}")],
                "{label}: NEXUS lists exactly the stand-in (virtual slots {:04b})",
                slots.mask()
            );
        }
        slots.set(0);
    }
}

/// Which Windows driver serves the virtual pads (best effort, printed only).
fn print_drivers() {
    let script = "Get-PnpDevice -PresentOnly | Where-Object { $_.InstanceId -match 'VID_(045E&PID_028E|3537|1234)' } | \
                  ForEach-Object { '{0} | {1} | service={2}' -f $_.InstanceId, $_.FriendlyName, $_.Service }";
    match std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", script])
        .output()
    {
        Ok(o) => {
            for line in String::from_utf8_lossy(&o.stdout).lines() {
                println!("DRIVER {line}");
            }
        }
        Err(e) => println!("DRIVER (could not run PowerShell: {e})"),
    }
}

#[test]
#[ignore = "needs Windows with ViGEmBus"]
fn vigem_player_index_against_the_xinput_slot() {
    let client = Client::connect().expect("ViGEmBus is not installed");
    let slots = VirtualSlots::new();
    let backend = platform_backend(slots.clone());
    let mut t = Tally::default();

    // 1. A GameSir first, then NEXUS's virtual controller (the usual order:
    //    the controller is plugged in, then NEXUS creates its output).
    {
        let mut pads = vec![plug(&client, GAMESIR)];
        record("1 gamesir alone", &*backend, &slots, &mut pads, &mut t);
        pads.push(plug(&client, NEXUS));
        record("1 gamesir then nexus", &*backend, &slots, &mut pads, &mut t);
    }
    std::thread::sleep(Duration::from_millis(500));

    // 2. NEXUS's virtual controller first, then the GameSir.
    {
        let mut pads = vec![plug(&client, NEXUS)];
        record("2 nexus alone", &*backend, &slots, &mut pads, &mut t);
        pads.push(plug(&client, GAMESIR));
        record("2 nexus then gamesir", &*backend, &slots, &mut pads, &mut t);
    }
    std::thread::sleep(Duration::from_millis(500));

    // 3. Four pads, then the GameSir unplugged and plugged back in.
    {
        let mut pads = vec![
            plug(&client, OTHER_A),
            plug(&client, NEXUS),
            plug(&client, GAMESIR),
            plug(&client, OTHER_B),
        ];
        record("3 four pads", &*backend, &slots, &mut pads, &mut t);
        print_drivers();
        let g = pads
            .iter()
            .position(|p| p.vid == VENDOR_ID_GAMESIR)
            .unwrap();
        drop(pads.remove(g));
        std::thread::sleep(Duration::from_millis(500));
        record("3 gamesir unplugged", &*backend, &slots, &mut pads, &mut t);
        pads.push(plug(&client, GAMESIR));
        record(
            "3 gamesir plugged back in",
            &*backend,
            &slots,
            &mut pads,
            &mut t,
        );
    }

    println!(
        "PLAYER-INDEX SUMMARY ViGEm index matched the XInput slot in {} of {} readings",
        t.agree, t.rows
    );
}
