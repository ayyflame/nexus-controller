//! Typed commands invoked from the UI. The TypeScript mirror lives in
//! `apps/desktop/src/types/engine.ts` and `apps/desktop/src/lib/engine.ts`.

use crate::AppState;
use nexus_controller_core::VirtualOutputKind;
use nexus_engine::{EngineStatus, HidDiagnostic, PollingMode};
use nexus_input_processing::ProcessingConfig;
use nexus_macro_engine::{Macro, RecordingResult, ValidationIssue};
use nexus_profile_manager::{MacroMeta, Profile, ProfileError, ProfileMeta, ProfileStore};
use nexus_telemetry::{LogEntry, RawReport};
use serde::Serialize;
use tauri::State;

#[derive(Debug, Serialize)]
pub struct CommandError {
    pub message: String,
    /// Field-level problems for forms (macro validation).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issues: Option<Vec<ValidationIssue>>,
}

impl<E: std::fmt::Display> From<E> for CommandError {
    fn from(e: E) -> Self {
        Self {
            message: e.to_string(),
            issues: None,
        }
    }
}

fn profile_error(e: ProfileError) -> CommandError {
    match e {
        ProfileError::InvalidMacro(issues) => CommandError {
            message: issues
                .first()
                .map(|i| i.message.clone())
                .unwrap_or_else(|| "The macro is not valid.".to_owned()),
            issues: Some(issues),
        },
        other => other.into(),
    }
}

type CmdResult<T> = Result<T, CommandError>;

const MAX_LIMIT: usize = 1000;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: &'static str,
    /// Short source commit this program was built from (set by CI builds).
    /// Distinguishes builds that share a version number in diagnostics.
    pub build: Option<&'static str>,
    pub os: &'static str,
    pub arch: &'static str,
    pub data_dir: Option<String>,
    pub storage_warning: Option<String>,
    /// Full path of the running NEXUS program, for HidHide's applications
    /// list. Shown only in the UI (it contains the Windows user name), never
    /// put in diagnostics reports.
    pub exe_path: Option<String>,
}

/// First seven characters of a commit hash; `None` for local builds or
/// anything that is not a hash.
fn build_commit(sha: Option<&'static str>) -> Option<&'static str> {
    let sha = sha?;
    (sha.len() >= 7 && sha.bytes().all(|b| b.is_ascii_hexdigit())).then(|| &sha[..7])
}

#[tauri::command]
pub fn get_app_info(state: State<'_, AppState>) -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        build: build_commit(option_env!("GITHUB_SHA")),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        data_dir: state.data_dir.as_ref().map(|p| p.display().to_string()),
        storage_warning: state.storage_warning.clone(),
        exe_path: std::env::current_exe()
            .ok()
            .map(|p| p.display().to_string()),
    }
}

#[tauri::command]
pub fn get_status(state: State<'_, AppState>) -> EngineStatus {
    state.engine.status()
}

/// Reads the virtual Xbox 360 controller back through XInput and compares it
/// with what NEXUS sent (Live Viewer › Output Check). Read-only.
#[tauri::command]
pub fn check_virtual_output(state: State<'_, AppState>) -> nexus_engine::output_check::OutputCheck {
    nexus_engine::output_check::check_output(
        &state.engine.status(),
        nexus_virtual_controller::xinput::read_slot,
    )
}

#[tauri::command]
pub fn get_event_log(state: State<'_, AppState>, limit: Option<usize>) -> Vec<LogEntry> {
    state.engine.recent_log(limit.unwrap_or(200).min(MAX_LIMIT))
}

#[tauri::command]
pub fn get_raw_reports(state: State<'_, AppState>, limit: Option<usize>) -> Vec<RawReport> {
    state
        .engine
        .recent_raw_reports(limit.unwrap_or(32).min(MAX_LIMIT))
}

#[tauri::command]
pub fn get_hid_diagnostics(state: State<'_, AppState>) -> Vec<HidDiagnostic> {
    state.engine.hid_diagnostics()
}

#[tauri::command]
pub fn refresh_drivers(
    state: State<'_, AppState>,
) -> nexus_virtual_controller::drivers::DriverStatus {
    state.engine.refresh_drivers()
}

#[tauri::command]
pub fn rescan_devices(state: State<'_, AppState>) {
    state.engine.rescan();
}

#[tauri::command]
pub fn list_profiles(state: State<'_, AppState>) -> CmdResult<Vec<Profile>> {
    Ok(state
        .store
        .lock()
        .map_err(|_| "profile store poisoned")?
        .list_profiles()?)
}

#[tauri::command]
pub fn get_active_profile(state: State<'_, AppState>) -> CmdResult<Profile> {
    Ok(state
        .store
        .lock()
        .map_err(|_| "profile store poisoned")?
        .active_profile()?)
}

/// Makes the engine match `profile` completely: output mode, processing
/// settings and the macros switched on in that profile. Running macros stop.
/// Key in `app_settings`: the user turned on experimental virtual output
/// (ViGEmBus). Stored as an app setting, so no schema change is needed.
pub(crate) const KEY_OUTPUT_CONSENT: &str = "virtual_output.experimental_consent";

pub(crate) fn output_consent(store: &ProfileStore) -> bool {
    store
        .get_setting(KEY_OUTPUT_CONSENT)
        .ok()
        .flatten()
        .is_some_and(|v| v == "true")
}

/// The output the engine should use: the profile's choice, but only after
/// the user has turned on experimental virtual output.
pub(crate) fn effective_output(
    store: &ProfileStore,
    wanted: VirtualOutputKind,
) -> VirtualOutputKind {
    if output_consent(store) {
        wanted
    } else {
        VirtualOutputKind::Disabled
    }
}

pub(crate) fn apply_profile(
    state: &AppState,
    store: &ProfileStore,
    profile: &Profile,
) -> CmdResult<()> {
    // Read everything first, so a store error leaves the engine untouched.
    let macros = store.list_macros_for(profile.id).map_err(profile_error)?;
    state
        .engine
        .set_output_mode(effective_output(store, profile.virtual_output));
    // Settings and macros as one change: no report is processed with half of
    // the switch. Toggles start off; held buttons carry over.
    state
        .engine
        .switch_profile(profile.processing.clone(), macros);
    Ok(())
}

#[tauri::command]
pub fn set_active_profile(state: State<'_, AppState>, id: i64) -> CmdResult<Profile> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    let profile = store.set_active_profile(id).map_err(profile_error)?;
    apply_profile(&state, &store, &profile)?;
    Ok(profile)
}

/// The profile NEXUS starts with (`None`: whichever was used last).
#[tauri::command]
pub fn get_default_profile(state: State<'_, AppState>) -> CmdResult<Option<i64>> {
    let store = state.store.lock().map_err(|_| "profile store poisoned")?;
    store.default_profile().map_err(profile_error)
}

/// The profile chosen for each controller type (DualSense, DualShock 4).
#[tauri::command]
pub fn get_controller_profiles(
    state: State<'_, AppState>,
) -> CmdResult<nexus_profile_manager::ControllerProfiles> {
    let store = state.store.lock().map_err(|_| "profile store poisoned")?;
    store.controller_profiles().map_err(profile_error)
}

/// Chooses (or with `None`, clears) the profile used when a controller of
/// `family` is connected. Applied by the automatic switcher.
#[tauri::command]
pub fn set_controller_profile(
    state: State<'_, AppState>,
    family: nexus_profile_manager::ControllerFamily,
    id: Option<i64>,
) -> CmdResult<nexus_profile_manager::ControllerProfiles> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    store
        .set_controller_profile(family, id)
        .map_err(profile_error)?;
    store.controller_profiles().map_err(profile_error)
}

#[tauri::command]
pub fn set_default_profile(state: State<'_, AppState>, id: Option<i64>) -> CmdResult<Option<i64>> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    store.set_default_profile(id).map_err(profile_error)
}

// ---- Windows integration ----------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowsIntegration {
    pub behaviour: crate::background::WindowBehaviour,
    pub start_with_windows: crate::startup::StartupStatus,
}

fn startup_status() -> crate::startup::StartupStatus {
    #[cfg(windows)]
    {
        crate::startup::status(&crate::startup::Registry::nexus())
    }
    #[cfg(not(windows))]
    {
        crate::startup::StartupStatus::default()
    }
}

fn integration(state: &AppState) -> WindowsIntegration {
    WindowsIntegration {
        behaviour: *state.behaviour.lock().unwrap_or_else(|e| e.into_inner()),
        start_with_windows: startup_status(),
    }
}

#[tauri::command]
pub fn get_windows_integration(state: State<'_, AppState>) -> WindowsIntegration {
    integration(&state)
}

#[tauri::command]
pub fn set_window_behaviour(
    state: State<'_, AppState>,
    behaviour: crate::background::WindowBehaviour,
) -> CmdResult<WindowsIntegration> {
    {
        let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
        store
            .set_setting(crate::background::SETTINGS_KEY, &behaviour.to_saved())
            .map_err(profile_error)?;
    }
    *state.behaviour.lock().unwrap_or_else(|e| e.into_inner()) = behaviour;
    Ok(integration(&state))
}

#[tauri::command]
pub fn set_start_with_windows(
    state: State<'_, AppState>,
    enabled: bool,
) -> CmdResult<WindowsIntegration> {
    #[cfg(windows)]
    {
        let exe = std::env::current_exe()
            .map_err(|e| format!("Could not find the NEXUS program file: {e}"))?;
        crate::startup::set_enabled(&mut crate::startup::Registry::nexus(), &exe, enabled)?;
        // Kept with the profiles, so a reinstall that removed the entry puts it back.
        let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
        store
            .set_setting(
                crate::startup::PREFERENCE_KEY,
                if enabled { "true" } else { "false" },
            )
            .map_err(profile_error)?;
        drop(store);
        Ok(integration(&state))
    }
    #[cfg(not(windows))]
    {
        let _ = (enabled, state);
        Err("Start with Windows is only available on Windows.".into())
    }
}

/// Creates a profile: blank (default settings), or a full copy of
/// `copy_from` (settings, virtual output, macro choices; not its games).
#[tauri::command]
pub fn create_profile(
    state: State<'_, AppState>,
    name: String,
    copy_from: Option<i64>,
) -> CmdResult<Profile> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    match copy_from {
        Some(id) => store.duplicate_profile_named(id, Some(&name)),
        None => store.create_profile(&name),
    }
    .map_err(profile_error)
}

/// Pinned profiles, last-used times, the start-up and the protected profile.
#[tauri::command]
pub fn get_profile_meta(state: State<'_, AppState>) -> CmdResult<ProfileMeta> {
    let store = state.store.lock().map_err(|_| "profile store poisoned")?;
    store.profile_meta().map_err(profile_error)
}

#[tauri::command]
pub fn set_profile_pinned(
    state: State<'_, AppState>,
    id: i64,
    pinned: bool,
) -> CmdResult<ProfileMeta> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    store.set_profile_pinned(id, pinned).map_err(profile_error)
}

#[tauri::command]
pub fn rename_profile(state: State<'_, AppState>, id: i64, name: String) -> CmdResult<Profile> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    store.rename_profile(id, &name).map_err(profile_error)
}

#[tauri::command]
pub fn duplicate_profile(state: State<'_, AppState>, id: i64) -> CmdResult<Profile> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    store.duplicate_profile(id).map_err(profile_error)
}

/// Deletes a profile and returns the (possibly new) active profile.
#[tauri::command]
pub fn delete_profile(state: State<'_, AppState>, id: i64) -> CmdResult<Profile> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    let active = store.delete_profile(id).map_err(profile_error)?;
    apply_profile(&state, &store, &active)?;
    Ok(active)
}

/// Saves stick/trigger/remap settings to the active profile and applies them.
#[tauri::command]
pub fn set_processing(
    state: State<'_, AppState>,
    config: ProcessingConfig,
    profile_id: Option<i64>,
) -> CmdResult<Profile> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    let active = store.active_profile().map_err(profile_error)?;
    // Saved to the profile the edit was made in. If the active profile changed
    // meanwhile (a game was focused, or the user switched), the edit must not
    // overwrite the new profile's settings, and the engine keeps the new ones.
    let target = profile_id.unwrap_or(active.id);
    let profile = store
        .set_processing(target, &config)
        .map_err(profile_error)?;
    if target == active.id {
        state.engine.set_processing(profile.processing.clone());
    }
    Ok(profile)
}

/// Saves the virtual output choice to the active profile and requests it
/// from the engine. Whether a virtual device actually exists is reported
/// separately in `EngineStatus` (it needs the user-installed ViGEmBus driver).
#[tauri::command]
pub fn set_virtual_output(
    state: State<'_, AppState>,
    mode: VirtualOutputKind,
) -> CmdResult<Profile> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    check_output_request(
        mode,
        state.engine.supports_output(mode),
        output_consent(&store),
    )?;
    let active = store.active_profile()?;
    let profile = store.set_virtual_output(active.id, mode)?;
    state.engine.set_output_mode(mode);
    Ok(profile)
}

/// Whether `mode` may be saved and requested: this build must be able to
/// create it, and anything but Off needs the experimental-output consent.
fn check_output_request(
    mode: VirtualOutputKind,
    supported: bool,
    consent: bool,
) -> Result<(), String> {
    if !supported {
        return Err(match mode {
            VirtualOutputKind::DualShock4 => {
                "This version of NEXUS can't create a DualShock 4 controller. Use Xbox 360."
            }
            _ => "This version of NEXUS can't create a virtual controller.",
        }
        .into());
    }
    if mode != VirtualOutputKind::Disabled && !consent {
        return Err(
            "Turn on “Experimental virtual controller” first (Controller › Virtual Output).".into(),
        );
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputConsent {
    pub enabled: bool,
}

#[tauri::command]
pub fn get_output_consent(state: State<'_, AppState>) -> CmdResult<OutputConsent> {
    let store = state.store.lock().map_err(|_| "profile store poisoned")?;
    Ok(OutputConsent {
        enabled: output_consent(&store),
    })
}

/// Turns experimental virtual output on or off. Off removes the virtual
/// controller at once (after a neutral report); the profile's choice is kept.
#[tauri::command]
pub fn set_output_consent(state: State<'_, AppState>, enabled: bool) -> CmdResult<OutputConsent> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    store.set_setting(KEY_OUTPUT_CONSENT, if enabled { "true" } else { "false" })?;
    let wanted = store.active_profile()?.virtual_output;
    state
        .engine
        .set_output_mode(effective_output(&store, wanted));
    Ok(OutputConsent { enabled })
}

// ---- Macro Studio -----------------------------------------------------------

/// Hands the stored library to the engine after every change.
fn sync_engine(state: &AppState, store: &ProfileStore) -> CmdResult<Vec<Macro>> {
    let macros = store.list_macros().map_err(profile_error)?;
    state.engine.set_macros(macros.clone());
    Ok(macros)
}

#[tauri::command]
pub fn list_macros(state: State<'_, AppState>) -> CmdResult<Vec<Macro>> {
    let store = state.store.lock().map_err(|_| "profile store poisoned")?;
    store.list_macros().map_err(profile_error)
}

/// Creates (empty `id`) or updates a macro. Rejected with field-level
/// `issues` if invalid or conflicting.
#[tauri::command]
pub fn save_macro(state: State<'_, AppState>, definition: Macro) -> CmdResult<Macro> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    let saved = store.save_macro(definition).map_err(profile_error)?;
    sync_engine(&state, &store)?;
    Ok(saved)
}

#[tauri::command]
pub fn delete_macro(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    store.delete_macro(&id).map_err(profile_error)?;
    sync_engine(&state, &store)?;
    Ok(())
}

#[tauri::command]
pub fn duplicate_macro(state: State<'_, AppState>, id: String) -> CmdResult<Macro> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    let copy = store.duplicate_macro(&id).map_err(profile_error)?;
    sync_engine(&state, &store)?;
    Ok(copy)
}

#[tauri::command]
pub fn set_macro_enabled(
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> CmdResult<Macro> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    let m = store
        .set_macro_enabled(&id, enabled)
        .map_err(profile_error)?;
    sync_engine(&state, &store)?;
    Ok(m)
}

#[tauri::command]
pub fn start_macro_recording(state: State<'_, AppState>) -> CmdResult<()> {
    state.engine.start_recording().map_err(Into::into)
}

#[tauri::command]
pub fn stop_macro_recording(state: State<'_, AppState>) -> CmdResult<RecordingResult> {
    state.engine.stop_recording().map_err(Into::into)
}

#[tauri::command]
pub fn stop_all_macros(state: State<'_, AppState>) {
    state.engine.stop_all_macros();
}

#[tauri::command]
pub fn cancel_macro_recording(state: State<'_, AppState>) {
    state.engine.cancel_recording();
}

// ---- Milestone 3: feedback, gyro calibration, conflicts ---------------------

/// Vibrates the connected DualSense briefly (0–1 strength).
#[tauri::command]
pub fn test_vibration(
    state: State<'_, AppState>,
    strength: f32,
    duration_ms: u32,
) -> CmdResult<()> {
    state
        .engine
        .test_vibration(strength, duration_ms)
        .map_err(Into::into)
}

#[tauri::command]
pub fn start_gyro_calibration(state: State<'_, AppState>) -> CmdResult<()> {
    state.engine.start_gyro_calibration().map_err(Into::into)
}

#[tauri::command]
pub fn finish_gyro_calibration(
    state: State<'_, AppState>,
) -> CmdResult<nexus_engine::GyroCalibration> {
    state.engine.finish_gyro_calibration().map_err(Into::into)
}

/// Mapping conflicts in `config`, including with the active profile's macros.
#[tauri::command]
pub fn find_conflicts(
    state: State<'_, AppState>,
    config: ProcessingConfig,
) -> CmdResult<Vec<nexus_input_processing::ConfigConflict>> {
    let store = state.store.lock().map_err(|_| "profile store poisoned")?;
    let triggers: Vec<_> = store
        .list_macros()
        .map_err(profile_error)?
        .into_iter()
        .filter(|m| m.enabled)
        .filter_map(|m| m.trigger)
        .collect();
    Ok(nexus_input_processing::find_conflicts(&config, &triggers))
}

// ---- Smart profiles and portability ---------------------------------------

use nexus_profile_manager::{ImportMode, ImportPreview, ImportReport, ProfileTemplate, TEMPLATES};
use std::sync::atomic::Ordering;
use tauri::Manager;

#[tauri::command]
pub fn set_profile_games(
    state: State<'_, AppState>,
    id: i64,
    games: Vec<String>,
) -> CmdResult<Profile> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    store.set_profile_games(id, &games).map_err(profile_error)
}

/// Programs recently in the foreground (newest first), to link a game to a
/// profile by picking it. Empty where game detection isn't supported.
#[tauri::command]
pub fn recent_programs(state: State<'_, AppState>) -> Vec<String> {
    state
        .game_watch
        .get()
        .map(|w| w.recent())
        .unwrap_or_default()
}

#[tauri::command]
pub fn get_auto_switch(state: State<'_, AppState>) -> bool {
    state.auto_switch.load(Ordering::Acquire)
}

#[tauri::command]
pub fn set_auto_switch(state: State<'_, AppState>, enabled: bool) -> CmdResult<()> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    store
        .set_auto_switch_enabled(enabled)
        .map_err(profile_error)?;
    state.auto_switch.store(enabled, Ordering::Release);
    Ok(())
}

/// Settings key of the XInput polling mode (`PollingMode::as_str`).
pub const KEY_XINPUT_POLLING: &str = "xinput_polling_mode";

/// The saved XInput polling mode; Automatic when none is saved or the value
/// is unknown.
pub fn saved_xinput_polling(store: &ProfileStore) -> PollingMode {
    store
        .get_setting(KEY_XINPUT_POLLING)
        .ok()
        .flatten()
        .and_then(|v| PollingMode::parse(&v))
        .unwrap_or_default()
}

#[tauri::command]
pub fn get_xinput_polling(state: State<'_, AppState>) -> PollingMode {
    state.engine.xinput_polling_mode()
}

/// Sets how often XInput (GameSir) controllers are polled: applies at once,
/// to connected controllers too, and is remembered.
#[tauri::command]
pub fn set_xinput_polling(state: State<'_, AppState>, mode: PollingMode) -> CmdResult<PollingMode> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    store
        .set_setting(KEY_XINPUT_POLLING, mode.as_str())
        .map_err(profile_error)?;
    state.engine.set_xinput_polling_mode(mode);
    Ok(mode)
}

#[tauri::command]
pub fn list_templates() -> &'static [ProfileTemplate] {
    TEMPLATES
}

#[tauri::command]
pub fn create_profile_from_template(
    state: State<'_, AppState>,
    name: String,
    template: String,
) -> CmdResult<Profile> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    store
        .create_profile_from_template(&name, &template)
        .map_err(profile_error)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    pub path: Option<String>,
    pub json: String,
}

/// "2026-11-16_14-05-09" in UTC, for file names.
pub(crate) fn stamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}_{:02}-{:02}-{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

fn write_file(dir: Option<std::path::PathBuf>, name: &str, json: &str) -> Option<String> {
    let dir = dir?;
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(name);
    std::fs::write(&path, json).ok()?;
    Some(path.display().to_string())
}

fn exports_dir(app: &tauri::AppHandle, sub: &str) -> Option<std::path::PathBuf> {
    app.path()
        .document_dir()
        .ok()
        .map(|d| d.join("NEXUS").join(sub))
}

/// Exports profiles (all if `profile_ids` is empty) to Documents\NEXUS.
#[tauri::command]
pub fn export_config(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    profile_ids: Vec<i64>,
    include_all_macros: bool,
) -> CmdResult<ExportResult> {
    let store = state.store.lock().map_err(|_| "profile store poisoned")?;
    let ids = (!profile_ids.is_empty()).then_some(profile_ids.as_slice());
    let bundle = store
        .export_bundle(ids, include_all_macros, env!("CARGO_PKG_VERSION"))
        .map_err(profile_error)?;
    let json = serde_json::to_string_pretty(&bundle)?;
    let label = match bundle.profiles.as_slice() {
        [one] => one
            .name
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == ' ')
            .collect::<String>(),
        _ => "all-profiles".into(),
    };
    let path = write_file(
        exports_dir(&app, "Exports"),
        &format!("{} {}.nexus.json", label.trim(), stamp()),
        &json,
    );
    Ok(ExportResult { path, json })
}

#[tauri::command]
pub fn preview_import(
    state: State<'_, AppState>,
    json: String,
    mode: ImportMode,
) -> CmdResult<ImportPreview> {
    let store = state.store.lock().map_err(|_| "profile store poisoned")?;
    store.preview_import(&json, mode).map_err(profile_error)
}

/// Imports a file. `Replace` first saves an automatic backup of the current
/// configuration in the app data folder; if that fails nothing is replaced.
#[tauri::command]
pub fn import_config(
    state: State<'_, AppState>,
    json: String,
    mode: ImportMode,
) -> CmdResult<ImportReport> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    if mode == ImportMode::Replace {
        let backup = store
            .export_bundle(None, true, env!("CARGO_PKG_VERSION"))
            .map_err(profile_error)?;
        let text = serde_json::to_string_pretty(&backup)?;
        let dir = state.data_dir.as_ref().map(|d| d.join("backups"));
        if write_file(dir, &format!("pre-restore {}.nexus.json", stamp()), &text).is_none() {
            return Err("Couldn't save a safety backup first, so nothing was replaced.".into());
        }
    }
    let report = store.import_bundle(&json, mode).map_err(profile_error)?;
    let active = store.active_profile().map_err(profile_error)?;
    apply_profile(&state, &store, &active)?;
    Ok(report)
}

/// Saves a full backup (all profiles and macros) to Documents\NEXUS\Backups.
#[tauri::command]
pub fn create_backup(app: tauri::AppHandle, state: State<'_, AppState>) -> CmdResult<ExportResult> {
    let store = state.store.lock().map_err(|_| "profile store poisoned")?;
    let bundle = store
        .export_bundle(None, true, env!("CARGO_PKG_VERSION"))
        .map_err(profile_error)?;
    let json = serde_json::to_string_pretty(&bundle)?;
    let path = write_file(
        exports_dir(&app, "Backups"),
        &format!("nexus-backup {}.nexus.json", stamp()),
        &json,
    );
    if path.is_none() {
        return Err("Couldn't write the backup file to Documents\\NEXUS\\Backups.".into());
    }
    Ok(ExportResult { path, json })
}

/// Where restore points live: NEXUS's own copies, then manual backups.
fn restore_dirs(app: &tauri::AppHandle, state: &AppState) -> Vec<std::path::PathBuf> {
    let mut dirs = Vec::new();
    if let Some(d) = state.data_dir.as_ref() {
        dirs.push(d.join("backups"));
    }
    if let Some(d) = exports_dir(app, "Backups") {
        dirs.push(d);
    }
    dirs
}

/// Every backup NEXUS made (daily, before a restore, before an update, and
/// manual ones), newest first.
#[tauri::command]
pub fn list_restore_points(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Vec<crate::restore::RestorePoint> {
    crate::restore::list(&restore_dirs(&app, &state))
}

/// A restore point as a configuration file, for the normal preview and
/// replace flow (which saves a safety copy first).
#[tauri::command]
pub fn read_restore_point(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<String> {
    Ok(crate::restore::read(
        &restore_dirs(&app, &state),
        &id,
        env!("CARGO_PKG_VERSION"),
    )?)
}

/// Exports the chosen macros (no profiles) to Documents\\NEXUS\\Exports.
#[tauri::command]
pub fn export_macro(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    ids: Vec<String>,
) -> CmdResult<ExportResult> {
    let store = state.store.lock().map_err(|_| "profile store poisoned")?;
    let bundle = store
        .export_macros_bundle(&ids, env!("CARGO_PKG_VERSION"))
        .map_err(profile_error)?;
    let json = serde_json::to_string_pretty(&bundle)?;
    let label = match bundle.macros.as_slice() {
        [one] => one
            .name
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == ' ')
            .collect::<String>(),
        _ => "macros".into(),
    };
    let path = write_file(
        exports_dir(&app, "Exports"),
        &format!("{} {}.nexus.json", label.trim(), stamp()),
        &json,
    );
    Ok(ExportResult { path, json })
}

/// Pinned macros and the profiles each macro is on in.
#[tauri::command]
pub fn get_macro_meta(state: State<'_, AppState>) -> CmdResult<MacroMeta> {
    let store = state.store.lock().map_err(|_| "profile store poisoned")?;
    store.macro_meta().map_err(profile_error)
}

#[tauri::command]
pub fn set_macro_pinned(
    state: State<'_, AppState>,
    id: String,
    pinned: bool,
) -> CmdResult<MacroMeta> {
    let mut store = state.store.lock().map_err(|_| "profile store poisoned")?;
    store.set_macro_pinned(&id, pinned).map_err(profile_error)
}

/// Exports the whole macro library (no profiles) to Documents\\NEXUS\\Exports.
#[tauri::command]
pub fn export_macros(app: tauri::AppHandle, state: State<'_, AppState>) -> CmdResult<ExportResult> {
    let store = state.store.lock().map_err(|_| "profile store poisoned")?;
    let bundle = store
        .export_bundle(Some(&[]), true, env!("CARGO_PKG_VERSION"))
        .map_err(profile_error)?;
    let json = serde_json::to_string_pretty(&bundle)?;
    let path = write_file(
        exports_dir(&app, "Exports"),
        &format!("macros {}.nexus.json", stamp()),
        &json,
    );
    Ok(ExportResult { path, json })
}

// ---- Updates ----------------------------------------------------------------

use crate::updates::{self, UpdateService, UpdateStatus};

#[tauri::command]
pub fn get_update_status(svc: State<'_, UpdateService>) -> UpdateStatus {
    svc.status()
}

/// "Check for updates". The result is in the returned state.
#[tauri::command]
pub async fn check_for_updates(app: tauri::AppHandle) -> UpdateStatus {
    updates::check(&app, true).await;
    app.state::<UpdateService>().status()
}

/// "Update now": downloads and verifies the package. Progress arrives as
/// `nexus://update` events.
#[tauri::command]
pub async fn download_update(app: tauri::AppHandle) -> UpdateStatus {
    updates::download(&app).await;
    app.state::<UpdateService>().status()
}

/// "Restart and install". On success NEXUS exits and the installer reopens it.
#[tauri::command]
pub async fn install_update(app: tauri::AppHandle) -> UpdateStatus {
    updates::install(&app).await;
    app.state::<UpdateService>().status()
}

/// "Later": hides the banner for this version.
#[tauri::command]
pub fn postpone_update(app: tauri::AppHandle) -> UpdateStatus {
    updates::postpone(&app);
    app.state::<UpdateService>().status()
}

#[tauri::command]
pub fn set_auto_update_check(app: tauri::AppHandle, enabled: bool) -> UpdateStatus {
    updates::set_auto_check(&app, enabled);
    app.state::<UpdateService>().status()
}

#[tauri::command]
pub fn dismiss_update_outcome(app: tauri::AppHandle) -> UpdateStatus {
    updates::dismiss_outcome(&app);
    app.state::<UpdateService>().status()
}

// ---- Report Inspector (diagnostics) -------------------------------------------

use nexus_controller_core::HidInterfaceDetails;
use nexus_engine::inspector::InspectorView;

const MIN_CAPTURE_MS: u32 = 500;
const MAX_CAPTURE_MS: u32 = 10_000;

/// Records raw reports for `duration_ms`. `baseline = true` records the
/// hands-off reference; otherwise the capture is analysed against it under
/// `label`. Runs off the UI thread and never touches the input path.
#[tauri::command]
pub async fn inspector_record(
    app: tauri::AppHandle,
    baseline: bool,
    label: Option<String>,
    duration_ms: u32,
    device_id: Option<String>,
) -> CmdResult<InspectorView> {
    let duration = std::time::Duration::from_millis(u64::from(
        duration_ms.clamp(MIN_CAPTURE_MS, MAX_CAPTURE_MS),
    ));
    let handle = app.clone();
    let capture = tauri::async_runtime::spawn_blocking(move || {
        let state = handle.state::<AppState>();
        state.engine.capture_reports(device_id.as_deref(), duration)
    })
    .await
    .map_err(|e| e.to_string())??;
    let state = app.state::<AppState>();
    let mut session = state.inspector.lock().map_err(|_| "inspector poisoned")?;
    if baseline {
        session.set_baseline(capture);
    } else {
        session.add_action(label.as_deref().unwrap_or(""), capture)?;
    }
    Ok(session.view())
}

#[tauri::command]
pub fn inspector_view(state: State<'_, AppState>) -> CmdResult<InspectorView> {
    Ok(state
        .inspector
        .lock()
        .map_err(|_| "inspector poisoned")?
        .view())
}

#[tauri::command]
pub fn inspector_clear(state: State<'_, AppState>) -> CmdResult<InspectorView> {
    let mut s = state.inspector.lock().map_err(|_| "inspector poisoned")?;
    s.clear();
    Ok(s.view())
}

/// Every HID interface of the controller's USB device (read-only query).
#[tauri::command]
pub async fn inspector_interfaces(
    app: tauri::AppHandle,
    device_id: Option<String>,
) -> CmdResult<Vec<HidInterfaceDetails>> {
    let handle = app.clone();
    Ok(tauri::async_runtime::spawn_blocking(move || {
        handle
            .state::<AppState>()
            .engine
            .related_interfaces(device_id.as_deref())
    })
    .await
    .map_err(|e| e.to_string())??)
}

/// Saves all captures (raw reports as hex, analyses, interfaces, controller
/// identity without serial numbers) to Documents\NEXUS\Captures.
#[tauri::command]
pub async fn inspector_export(app: tauri::AppHandle) -> CmdResult<ExportResult> {
    let handle = app.clone();
    let device_id = app
        .state::<AppState>()
        .inspector
        .lock()
        .map_err(|_| "inspector poisoned")?
        .view()
        .device_id;
    let interfaces = tauri::async_runtime::spawn_blocking(move || {
        handle
            .state::<AppState>()
            .engine
            .related_interfaces(device_id.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?;
    let state = app.state::<AppState>();
    let status = state.engine.status();
    let session = state.inspector.lock().map_err(|_| "inspector poisoned")?;
    let view = session.view();
    if view.baseline.is_none() {
        return Err("Record a baseline and at least one input first.".into());
    }
    let device = status
        .devices
        .iter()
        .find(|d| Some(&d.device.id.0) == view.device_id.as_ref())
        .map(|d| {
            serde_json::json!({
                "model": d.device.model,
                "connection": d.device.connection,
                "vendorId": d.device.vendor_id,
                "productId": d.device.product_id,
                "productName": d.device.product_name,
                "reportRateHz": d.report_rate_hz,
                "reportIntervals": d.report_intervals,
            })
        });
    let doc = serde_json::json!({
        "format": "nexus-report-capture",
        "version": 1,
        "appVersion": env!("CARGO_PKG_VERSION"),
        "createdAt": stamp(),
        "note": "Raw controller USB input reports (DualSense or DualShock 4) recorded by the NEXUS Report Inspector. Serial numbers are not included.",
        "device": device,
        "interfaces": interfaces.unwrap_or_default(),
        "data": session.export(),
    });
    let json = serde_json::to_string_pretty(&doc)?;
    let path = write_file(
        exports_dir(&app, "Captures"),
        &format!("report-capture {}.json", stamp()),
        &json,
    );
    Ok(ExportResult { path, json })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_commit_is_a_short_hash_or_nothing() {
        assert_eq!(
            build_commit(Some("832de00f5a1b2c3d4e5f60718293a4b5c6d7e8f9")),
            Some("832de00")
        );
        assert_eq!(build_commit(None), None, "local build");
        assert_eq!(build_commit(Some("")), None);
        assert_eq!(
            build_commit(Some("C:\\Users\\someone")),
            None,
            "never a path"
        );
    }

    #[test]
    fn output_requests_need_support_and_consent() {
        use VirtualOutputKind::{Disabled, DualShock4, Xbox360};
        assert!(
            check_output_request(Disabled, true, false).is_ok(),
            "Off is always allowed"
        );
        assert!(check_output_request(Xbox360, true, true).is_ok());
        assert!(check_output_request(DualShock4, true, true).is_ok());
        let no_consent = check_output_request(DualShock4, true, false).unwrap_err();
        assert!(no_consent.contains("Experimental virtual controller"));
        let unsupported = check_output_request(DualShock4, false, true).unwrap_err();
        assert!(
            unsupported.contains("can't create a DualShock 4"),
            "{unsupported}"
        );
        assert!(check_output_request(Xbox360, false, true).is_err());
    }

    #[test]
    fn virtual_output_stays_off_without_consent() {
        let mut store = ProfileStore::open_in_memory().unwrap();
        assert!(!output_consent(&store), "off by default");
        assert_eq!(
            effective_output(&store, VirtualOutputKind::Xbox360),
            VirtualOutputKind::Disabled
        );
        store.set_setting(KEY_OUTPUT_CONSENT, "true").unwrap();
        assert_eq!(
            effective_output(&store, VirtualOutputKind::Xbox360),
            VirtualOutputKind::Xbox360
        );
        assert_eq!(
            effective_output(&store, VirtualOutputKind::Disabled),
            VirtualOutputKind::Disabled
        );
        store.set_setting(KEY_OUTPUT_CONSENT, "false").unwrap();
        assert_eq!(
            effective_output(&store, VirtualOutputKind::Xbox360),
            VirtualOutputKind::Disabled
        );
    }

    #[test]
    fn the_xinput_polling_mode_is_remembered_and_defaults_to_automatic() {
        let mut store = ProfileStore::open_in_memory().unwrap();
        assert_eq!(saved_xinput_polling(&store), PollingMode::Automatic);
        store
            .set_setting(KEY_XINPUT_POLLING, PollingMode::HighPerformance.as_str())
            .unwrap();
        assert_eq!(saved_xinput_polling(&store), PollingMode::HighPerformance);
        store.set_setting(KEY_XINPUT_POLLING, "warp").unwrap();
        assert_eq!(
            saved_xinput_polling(&store),
            PollingMode::Automatic,
            "an unknown value falls back"
        );
    }
}
