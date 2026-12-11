//! Sleep and wake-up notifications.
//!
//! On Windows, NEXUS registers with `PowerRegisterSuspendResumeNotification`
//! so it can remove its virtual controllers before the PC sleeps and create
//! them again after it wakes up. Measured on Windows 11 with ViGEmBus
//! 1.21.442.0: a virtual Xbox 360 controller that exists while the PC sleeps
//! refuses every report after wake-up (Windows error 5) and is never removed,
//! not even when NEXUS exits, so games see a phantom controller until Windows
//! restarts. On other platforms, registration reports `Unsupported`.

use std::sync::Arc;

/// What the system is about to do or has just done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerEvent {
    /// The PC is about to sleep or hibernate. The callback may block briefly
    /// (Windows allows about two seconds) to finish what must happen first.
    Suspend,
    /// The PC has woken up (sent for every wake-up, with or without the user).
    Resume,
}

/// Called (from an OS thread) for every sleep and wake-up.
pub type PowerCallback = Arc<dyn Fn(PowerEvent) + Send + Sync>;

/// Keeps the registration alive; dropping it unregisters.
pub struct PowerGuard {
    #[cfg(windows)]
    _inner: crate::windows::PowerNotificationHandle,
}

/// Starts watching for sleep and wake-up.
pub fn watch_sleep(callback: PowerCallback) -> Result<PowerGuard, String> {
    #[cfg(windows)]
    {
        crate::windows::PowerNotificationHandle::register(callback)
            .map(|h| PowerGuard { _inner: h })
    }
    #[cfg(not(windows))]
    {
        let _ = callback;
        Err(format!(
            "sleep notifications are not supported on {}",
            std::env::consts::OS
        ))
    }
}
