//! A profile per controller type: "use this profile when a DualShock 4 is
//! connected". Stored as app settings (no schema change), like the start-up
//! profile; a choice that points at a deleted profile is ignored.
//!
//! Types, not individual controllers: Windows gives no identifier that is
//! stable for every controller across ports and reconnects (USB serial
//! numbers are often missing), so a per-device choice could silently stop
//! matching. The type (DualSense family, DualShock 4 or GameSir) is always
//! known.

use crate::{ProfileError, ProfileStore};
use nexus_controller_core::ControllerModel;
use serde::{Deserialize, Serialize};

/// Controller types a profile can be chosen for. The DualSense Edge counts
/// as a DualSense: same buttons, same settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ControllerFamily {
    DualSense,
    DualShock4,
    /// GameSir controllers read through XInput (the G7 Pro 8K).
    GameSir,
}

impl ControllerFamily {
    pub const ALL: [ControllerFamily; 3] = [
        ControllerFamily::DualSense,
        ControllerFamily::DualShock4,
        ControllerFamily::GameSir,
    ];

    pub fn of(model: ControllerModel) -> Self {
        match model {
            ControllerModel::DualSense | ControllerModel::DualSenseEdge => {
                ControllerFamily::DualSense
            }
            ControllerModel::DualShock4 => ControllerFamily::DualShock4,
            ControllerModel::GameSirG7Pro8K => ControllerFamily::GameSir,
        }
    }

    fn key(self) -> &'static str {
        match self {
            ControllerFamily::DualSense => "controller_profile.dualSense",
            ControllerFamily::DualShock4 => "controller_profile.dualShock4",
            ControllerFamily::GameSir => "controller_profile.gameSir",
        }
    }
}

/// The profile chosen for each controller type, if any.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControllerProfiles {
    pub dual_sense: Option<i64>,
    pub dual_shock4: Option<i64>,
    pub game_sir: Option<i64>,
}

impl ProfileStore {
    /// The profile chosen for `family`; `None` if unset or if that profile
    /// no longer exists.
    pub fn controller_profile(
        &self,
        family: ControllerFamily,
    ) -> Result<Option<i64>, ProfileError> {
        let Some(v) = self.get_setting(family.key())? else {
            return Ok(None);
        };
        let Ok(id) = v.parse::<i64>() else {
            return Ok(None);
        };
        Ok(self
            .list_profiles()?
            .iter()
            .any(|p| p.id == id)
            .then_some(id))
    }

    /// Chooses (or with `None`, clears) the profile for `family`. The
    /// profile must exist.
    pub fn set_controller_profile(
        &mut self,
        family: ControllerFamily,
        id: Option<i64>,
    ) -> Result<Option<i64>, ProfileError> {
        match id {
            Some(id) => {
                self.get_profile(id)?;
                self.set_setting(family.key(), &id.to_string())?;
            }
            None => {
                self.conn
                    .execute("DELETE FROM app_settings WHERE key = ?1", [family.key()])?;
            }
        }
        self.controller_profile(family)
    }

    pub fn controller_profiles(&self) -> Result<ControllerProfiles, ProfileError> {
        Ok(ControllerProfiles {
            dual_sense: self.controller_profile(ControllerFamily::DualSense)?,
            dual_shock4: self.controller_profile(ControllerFamily::DualShock4)?,
            game_sir: self.controller_profile(ControllerFamily::GameSir)?,
        })
    }
}

/// Which profile to switch to when the set of connected controllers changes.
///
/// - A game's profile, while it is in effect, always wins (`None`).
/// - Every connected controller must be of the same type; with mixed types
///   the right choice is ambiguous, so nothing changes.
/// - No controller, no choice for that type, or the chosen profile is
///   already active: nothing changes.
pub fn profile_for_controllers(
    connected: &[ControllerModel],
    chosen: impl Fn(ControllerFamily) -> Option<i64>,
    active: i64,
    game_profile_in_effect: bool,
) -> Option<i64> {
    if game_profile_in_effect {
        return None;
    }
    let mut families = connected.iter().map(|m| ControllerFamily::of(*m));
    let first = families.next()?;
    if families.any(|f| f != first) {
        return None;
    }
    chosen(first).filter(|id| *id != active)
}

/// The controller part of automatic switching, checked on every poll: it
/// remembers which controllers were connected, so a profile is chosen only
/// when that changes (plugging in, unplugging, swapping), never repeatedly.
#[derive(Debug, Default)]
pub struct ControllerSwitch {
    seen: Vec<ControllerModel>,
}

impl ControllerSwitch {
    /// The profile to switch to now, if any (see [`profile_for_controllers`]).
    pub fn update(
        &mut self,
        connected: &[ControllerModel],
        chosen: impl Fn(ControllerFamily) -> Option<i64>,
        active: i64,
        game_profile_in_effect: bool,
    ) -> Option<i64> {
        if connected == self.seen.as_slice() {
            return None;
        }
        self.seen = connected.to_vec();
        profile_for_controllers(connected, chosen, active, game_profile_in_effect)
    }

    /// Automatic switching was turned off: when it is turned on again, the
    /// controllers connected then are judged afresh.
    pub fn reset(&mut self) {
        self.seen.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ControllerModel::{DualSense, DualSenseEdge, DualShock4};

    fn store_with_two() -> (ProfileStore, i64, i64) {
        let mut s = ProfileStore::open_in_memory().unwrap();
        let a = s.create_profile("Shooter").unwrap().id;
        let b = s.create_profile("Racing").unwrap().id;
        (s, a, b)
    }

    #[test]
    fn choices_are_stored_per_type_and_cleared() {
        let (mut s, a, b) = store_with_two();
        assert_eq!(
            s.controller_profiles().unwrap(),
            ControllerProfiles::default()
        );
        assert_eq!(
            s.set_controller_profile(ControllerFamily::DualShock4, Some(a))
                .unwrap(),
            Some(a)
        );
        assert_eq!(
            s.set_controller_profile(ControllerFamily::DualSense, Some(b))
                .unwrap(),
            Some(b)
        );
        assert_eq!(
            s.controller_profiles().unwrap(),
            ControllerProfiles {
                dual_sense: Some(b),
                dual_shock4: Some(a),
                game_sir: None,
            }
        );
        assert_eq!(
            s.set_controller_profile(ControllerFamily::DualSense, None)
                .unwrap(),
            None
        );
        assert_eq!(
            s.controller_profile(ControllerFamily::DualShock4).unwrap(),
            Some(a),
            "the other type keeps its choice"
        );
    }

    #[test]
    fn a_missing_profile_is_refused_and_a_deleted_one_ignored() {
        let (mut s, a, _) = store_with_two();
        assert!(s
            .set_controller_profile(ControllerFamily::DualShock4, Some(9_999))
            .is_err());
        assert_eq!(
            s.controller_profile(ControllerFamily::DualShock4).unwrap(),
            None
        );
        s.set_controller_profile(ControllerFamily::DualShock4, Some(a))
            .unwrap();
        s.delete_profile(a).unwrap();
        assert_eq!(
            s.controller_profile(ControllerFamily::DualShock4).unwrap(),
            None,
            "stale choice ignored"
        );
        // A garbled stored value is ignored too.
        s.set_setting("controller_profile.dualSense", "not a number")
            .unwrap();
        assert_eq!(
            s.controller_profile(ControllerFamily::DualSense).unwrap(),
            None
        );
    }

    #[test]
    fn choices_survive_reopening_and_need_no_migration() {
        let dir = std::env::temp_dir().join(format!("nexus-cp-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("profiles.db");
        let _ = std::fs::remove_file(&path);
        let id = {
            let mut s = ProfileStore::open(&path).unwrap();
            let id = s.create_profile("Pad").unwrap().id;
            s.set_controller_profile(ControllerFamily::DualShock4, Some(id))
                .unwrap();
            id
        };
        let s = ProfileStore::open(&path).unwrap();
        assert_eq!(
            s.controller_profile(ControllerFamily::DualShock4).unwrap(),
            Some(id)
        );
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn switching_rules() {
        let chosen = |f: ControllerFamily| match f {
            ControllerFamily::DualSense => Some(1),
            ControllerFamily::DualShock4 => Some(2),
            ControllerFamily::GameSir => Some(3),
        };
        let none = |_: ControllerFamily| None;
        // One type connected: its profile.
        assert_eq!(
            profile_for_controllers(&[DualShock4], chosen, 1, false),
            Some(2)
        );
        assert_eq!(
            profile_for_controllers(&[DualSense], chosen, 2, false),
            Some(1)
        );
        assert_eq!(
            profile_for_controllers(&[DualSenseEdge], chosen, 2, false),
            Some(1),
            "Edge counts as DualSense"
        );
        assert_eq!(
            profile_for_controllers(&[DualShock4, DualShock4], chosen, 1, false),
            Some(2),
            "two of the same type"
        );
        // Nothing to do.
        assert_eq!(
            profile_for_controllers(&[DualShock4], chosen, 2, false),
            None,
            "already active"
        );
        assert_eq!(
            profile_for_controllers(&[], chosen, 1, false),
            None,
            "no controller"
        );
        assert_eq!(
            profile_for_controllers(&[DualShock4], none, 1, false),
            None,
            "no choice for this type"
        );
        assert_eq!(
            profile_for_controllers(&[DualSense, DualShock4], chosen, 3, false),
            None,
            "mixed types: ambiguous"
        );
        assert_eq!(
            profile_for_controllers(&[DualShock4], chosen, 1, true),
            None,
            "a game's profile wins"
        );
    }

    #[test]
    fn switching_happens_once_per_change_in_the_connected_controllers() {
        let chosen = |f: ControllerFamily| match f {
            ControllerFamily::DualSense => Some(1),
            ControllerFamily::DualShock4 => Some(2),
            ControllerFamily::GameSir => Some(3),
        };
        let mut sw = ControllerSwitch::default();
        let mut active = 9; // the profile in use before any controller
        let mut poll = |sw: &mut ControllerSwitch, connected: &[ControllerModel], game: bool| {
            let to = sw.update(connected, chosen, active, game);
            if let Some(id) = to {
                active = id;
            }
            (to, active)
        };
        assert_eq!(
            poll(&mut sw, &[], false),
            (None, 9),
            "no controller: nothing"
        );
        assert_eq!(
            poll(&mut sw, &[DualShock4], false),
            (Some(2), 2),
            "DS4 plugged in"
        );
        assert_eq!(
            poll(&mut sw, &[DualShock4], false),
            (None, 2),
            "no repeat while unchanged"
        );
        assert_eq!(
            poll(&mut sw, &[], false),
            (None, 2),
            "unplugged: profile kept"
        );
        assert_eq!(
            poll(&mut sw, &[DualSense], false),
            (Some(1), 1),
            "swapped for a DualSense"
        );
        assert_eq!(
            poll(&mut sw, &[DualSense, DualShock4], false),
            (None, 1),
            "mixed: no change"
        );
        assert_eq!(
            poll(&mut sw, &[DualShock4], false),
            (Some(2), 2),
            "DualSense removed"
        );
        // Rapid unplug / replug between polls of the same type: one result.
        for _ in 0..20 {
            assert_eq!(poll(&mut sw, &[], false).0, None);
            assert_eq!(
                poll(&mut sw, &[DualShock4], false).0,
                None,
                "already its profile"
            );
        }
        // During a game: no switch, and the change is not applied later by itself.
        assert_eq!(poll(&mut sw, &[DualSense], true), (None, 2));
        assert_eq!(
            poll(&mut sw, &[DualSense], false),
            (None, 2),
            "applied at the next change, not when the game ends"
        );
        // Automatic switching turned off and on again: judged afresh.
        sw.reset();
        assert_eq!(poll(&mut sw, &[DualSense], false), (Some(1), 1));
    }

    #[test]
    fn a_gamesir_controller_has_its_own_profile_choice() {
        use ControllerModel::GameSirG7Pro8K;
        let (mut s, a, b) = store_with_two();
        s.set_controller_profile(ControllerFamily::GameSir, Some(a))
            .unwrap();
        s.set_controller_profile(ControllerFamily::DualSense, Some(b))
            .unwrap();
        assert_eq!(s.controller_profiles().unwrap().game_sir, Some(a));
        assert_eq!(
            ControllerFamily::of(GameSirG7Pro8K),
            ControllerFamily::GameSir
        );
        let chosen = |f| s.controller_profile(f).ok().flatten();
        assert_eq!(
            profile_for_controllers(&[GameSirG7Pro8K], chosen, b, false),
            Some(a)
        );
        assert_eq!(
            profile_for_controllers(&[GameSirG7Pro8K, DualSense], chosen, b, false),
            None,
            "mixed types: ambiguous, nothing changes"
        );
        assert_eq!(
            serde_json::to_string(&ControllerFamily::GameSir).unwrap(),
            r#""gameSir""#
        );
        assert!(serde_json::to_string(&s.controller_profiles().unwrap())
            .unwrap()
            .contains(r#""gameSir":"#));
    }

    #[test]
    fn store_errors_shown_to_users_are_sentences() {
        let msgs = [
            ProfileError::NotFound(12).to_string(),
            ProfileError::MacroNotFound("m-1".into()).to_string(),
            ProfileError::SchemaTooNew {
                found: 9,
                supported: 4,
            }
            .to_string(),
            ProfileError::Database(rusqlite::Error::InvalidQuery).to_string(),
        ];
        assert_eq!(
            msgs[0],
            "That profile no longer exists. Reopen Profiles and try again."
        );
        assert!(!msgs[1].contains("m-1"), "no internal id: {}", msgs[1]);
        assert!(
            msgs[2].contains("newer version of NEXUS")
                && msgs[2].contains("9")
                && msgs[2].contains("4")
        );
        assert!(
            msgs[3].starts_with("Your profiles and macros couldn't be read or saved."),
            "{}",
            msgs[3]
        );
        for m in &msgs {
            assert!(m.chars().next().is_some_and(char::is_uppercase), "{m}");
            assert!(!m.starts_with("database"), "{m}");
        }
    }
}
