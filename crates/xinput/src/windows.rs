//! Windows implementation: xinput1_4.dll, the USB device tree and the
//! high-resolution waitable timer.
//!
//! xinput1_4.dll ships with Windows 8 and later. It is loaded from System32
//! at run time and every function is looked up individually, so a missing
//! optional function only disables what needs it:
//!
//! - `XInputGetState` (documented): required.
//! - `XInputGetStateEx`, ordinal 100 (undocumented): the same call plus the
//!   Guide button (bit `0x0400`). Used by SDL, Chromium and others. Without
//!   it, the Guide button is reported as released.
//! - `XInputGetCapabilitiesEx`, ordinal 108 (undocumented): the USB vendor
//!   and product ID of a slot, as SDL reads them. Without it, NEXUS cannot
//!   tell a GameSir controller from any other XInput device (including its
//!   own virtual controller), so it uses no XInput controller at all.
//! - `XInputGetBatteryInformation` (documented): diagnostics only.

use crate::api::{
    ApiError, BatteryInfo, BatteryKind, BatteryLevel, Gamepad, Sample, SlotIdentity, UsbDevice,
    XInputApi,
};
use crate::connection::Pacer;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_PropertyW, CM_Get_Device_IDW, SetupDiDestroyDeviceInfoList,
    SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, CR_SUCCESS, DIGCF_ALLCLASSES, DIGCF_PRESENT,
    SP_DEVINFO_DATA,
};
use windows_sys::Win32::Devices::Properties::{
    DEVPKEY_Device_BusReportedDeviceDesc, DEVPROPTYPE, DEVPROP_TYPE_STRING,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, FILETIME, HANDLE, HMODULE, INVALID_HANDLE_VALUE, WAIT_FAILED,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows_sys::Win32::System::Threading::{
    CreateWaitableTimerExW, GetCurrentThread, GetThreadTimes, SetWaitableTimer,
    WaitForSingleObject, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS,
};

const ERROR_SUCCESS: u32 = 0;
const ERROR_DEVICE_NOT_CONNECTED: u32 = 1167;
const BATTERY_DEVTYPE_GAMEPAD: u8 = 0;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XInputGamepad {
    buttons: u16,
    left_trigger: u8,
    right_trigger: u8,
    thumb_lx: i16,
    thumb_ly: i16,
    thumb_rx: i16,
    thumb_ry: i16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XInputState {
    packet: u32,
    gamepad: XInputGamepad,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XInputVibration {
    left: u16,
    right: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XInputCapabilities {
    kind: u8,
    sub_type: u8,
    flags: u16,
    gamepad: XInputGamepad,
    vibration: XInputVibration,
}

/// `XINPUT_CAPABILITIES_EX` as SDL declares it
/// (`SDL_XINPUT_CAPABILITIES_EX` in `SDL_xinput.h`).
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XInputCapabilitiesEx {
    capabilities: XInputCapabilities,
    vendor_id: u16,
    product_id: u16,
    product_version: u16,
    unknown1: u16,
    unknown2: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XInputBatteryInformation {
    kind: u8,
    level: u8,
}

type GetStateFn = unsafe extern "system" fn(u32, *mut XInputState) -> u32;
type GetCapabilitiesExFn =
    unsafe extern "system" fn(u32, u32, u32, *mut XInputCapabilitiesEx) -> u32;
type GetBatteryFn = unsafe extern "system" fn(u32, u8, *mut XInputBatteryInformation) -> u32;

pub struct WindowsXInput {
    get_state: Option<GetStateFn>,
    /// `XInputGetStateEx` if present, else `None` (then `get_state` is used).
    get_state_ex: Option<GetStateFn>,
    get_capabilities_ex: Option<GetCapabilitiesExFn>,
    get_battery: Option<GetBatteryFn>,
    /// Why XInput can't be used, if it can't.
    unavailable: Option<String>,
}

// SAFETY: the struct holds plain function pointers into a DLL that is never
// unloaded; XInput functions may be called from any thread.
unsafe impl Send for WindowsXInput {}
unsafe impl Sync for WindowsXInput {}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Looks up an export by name (NUL-terminated) or by ordinal.
fn proc(module: HMODULE, name: Result<&[u8], u16>) -> Option<unsafe extern "system" fn() -> isize> {
    let ptr = match name {
        Ok(n) => n.as_ptr(),
        // MAKEINTRESOURCE: an ordinal is passed as a pointer value below 64K.
        Err(ordinal) => ordinal as usize as *const u8,
    };
    // SAFETY: `module` is a loaded module; `ptr` is a NUL-terminated name or
    // an ordinal, as GetProcAddress accepts.
    unsafe { GetProcAddress(module, ptr) }
}

impl WindowsXInput {
    /// Loads xinput1_4.dll from System32. Never fails: an unusable XInput
    /// is reported through [`XInputApi::check`].
    pub fn load() -> Self {
        let name = wide("xinput1_4.dll");
        // SAFETY: NUL-terminated name; System32 only, so no DLL planted in
        // the application folder or the current directory is loaded. The
        // module is never freed (the function pointers stay valid).
        let module =
            unsafe { LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            return Self {
                get_state: None,
                get_state_ex: None,
                get_capabilities_ex: None,
                get_battery: None,
                unavailable: Some(
                    "xinput1_4.dll could not be loaded, so XInput controllers can't be read".into(),
                ),
            };
        }
        // SAFETY (all transmutes): each export has exactly the signature
        // named, per Microsoft's documentation for the documented ones and
        // SDL's declarations for ordinals 100 and 108.
        let get_state = proc(module, Ok(b"XInputGetState\0"))
            .map(|f| unsafe { std::mem::transmute::<_, GetStateFn>(f) });
        let get_state_ex =
            proc(module, Err(100)).map(|f| unsafe { std::mem::transmute::<_, GetStateFn>(f) });
        let get_capabilities_ex = proc(module, Err(108))
            .map(|f| unsafe { std::mem::transmute::<_, GetCapabilitiesExFn>(f) });
        let get_battery = proc(module, Ok(b"XInputGetBatteryInformation\0"))
            .map(|f| unsafe { std::mem::transmute::<_, GetBatteryFn>(f) });
        let unavailable = get_state
            .is_none()
            .then(|| "xinput1_4.dll has no XInputGetState".to_owned());
        Self {
            get_state,
            get_state_ex,
            get_capabilities_ex,
            get_battery,
            unavailable,
        }
    }
}

impl XInputApi for WindowsXInput {
    fn check(&self) -> Result<(), String> {
        match &self.unavailable {
            Some(why) => Err(why.clone()),
            None => Ok(()),
        }
    }

    fn state(&self, slot: u8) -> Result<Sample, ApiError> {
        let Some(f) = self.get_state_ex.or(self.get_state) else {
            return Err(ApiError::NotConnected);
        };
        let mut s = XInputState::default();
        // SAFETY: `s` is a valid, writable XINPUT_STATE for the call.
        match unsafe { f(slot as u32, &mut s) } {
            ERROR_SUCCESS => Ok(Sample {
                packet: s.packet,
                pad: Gamepad {
                    buttons: s.gamepad.buttons,
                    left_trigger: s.gamepad.left_trigger,
                    right_trigger: s.gamepad.right_trigger,
                    thumb_lx: s.gamepad.thumb_lx,
                    thumb_ly: s.gamepad.thumb_ly,
                    thumb_rx: s.gamepad.thumb_rx,
                    thumb_ry: s.gamepad.thumb_ry,
                },
            }),
            ERROR_DEVICE_NOT_CONNECTED => Err(ApiError::NotConnected),
            other => Err(ApiError::Failed(other)),
        }
    }

    fn guide_supported(&self) -> bool {
        self.get_state_ex.is_some()
    }

    fn identity(&self, slot: u8) -> Option<SlotIdentity> {
        let f = self.get_capabilities_ex?;
        let mut caps = XInputCapabilitiesEx::default();
        // SAFETY: `caps` is a valid, writable XINPUT_CAPABILITIES_EX. The
        // first argument must be 1 (as SDL passes it); flags 0 = all types.
        let r = unsafe { f(1, slot as u32, 0, &mut caps) };
        (r == ERROR_SUCCESS && (caps.vendor_id != 0 || caps.product_id != 0)).then_some(
            SlotIdentity {
                vendor_id: caps.vendor_id,
                product_id: caps.product_id,
                revision: caps.product_version,
            },
        )
    }

    fn battery(&self, slot: u8) -> Option<BatteryInfo> {
        let f = self.get_battery?;
        let mut b = XInputBatteryInformation::default();
        // SAFETY: `b` is a valid, writable XINPUT_BATTERY_INFORMATION.
        if unsafe { f(slot as u32, BATTERY_DEVTYPE_GAMEPAD, &mut b) } != ERROR_SUCCESS {
            return None;
        }
        let kind = match b.kind {
            0x00 => BatteryKind::Disconnected,
            0x01 => BatteryKind::Wired,
            0x02 => BatteryKind::Alkaline,
            0x03 => BatteryKind::Nimh,
            _ => BatteryKind::Unknown,
        };
        let level = match b.level {
            0 => BatteryLevel::Empty,
            1 => BatteryLevel::Low,
            2 => BatteryLevel::Medium,
            _ => BatteryLevel::Full,
        };
        Some(BatteryInfo { kind, level })
    }

    fn usb_devices(&self, vendor_id: u16) -> Vec<UsbDevice> {
        usb_devices(vendor_id)
    }
}

/// `USB\VID_xxxx&PID_yyyy\...` → (vid, pid), skipping composite functions
/// (`&MI_xx`), which are interfaces of a device, not the device.
fn parse_usb_instance(id: &str) -> Option<(u16, u16)> {
    let upper = id.to_ascii_uppercase();
    let rest = upper.strip_prefix("USB\\VID_")?;
    let hw = rest.split('\\').next()?;
    if hw.contains("&MI_") {
        return None;
    }
    let vid = u16::from_str_radix(hw.get(0..4)?, 16).ok()?;
    let pid = u16::from_str_radix(hw.get(4..)?.strip_prefix("&PID_")?.get(0..4)?, 16).ok()?;
    Some((vid, pid))
}

fn bus_reported_description(devinst: u32) -> Option<String> {
    let mut buf = [0u16; 256];
    let mut size = (buf.len() * 2) as u32;
    let mut kind: DEVPROPTYPE = 0;
    // SAFETY: buffer size in bytes; out-pointers to locals.
    let cr = unsafe {
        CM_Get_DevNode_PropertyW(
            devinst,
            &DEVPKEY_Device_BusReportedDeviceDesc,
            &mut kind,
            buf.as_mut_ptr().cast(),
            &mut size,
            0,
        )
    };
    if cr != CR_SUCCESS || kind != DEVPROP_TYPE_STRING {
        return None;
    }
    let s = from_wide(&buf).trim().to_owned();
    (!s.is_empty()).then_some(s)
}

/// Present USB device nodes of `vendor_id`, read-only, nothing opened.
fn usb_devices(vendor_id: u16) -> Vec<UsbDevice> {
    let enumerator = wide("USB");
    // SAFETY: standard call; the set is destroyed below.
    let set = unsafe {
        SetupDiGetClassDevsW(
            null(),
            enumerator.as_ptr(),
            null_mut(),
            DIGCF_PRESENT | DIGCF_ALLCLASSES,
        )
    };
    if set == INVALID_HANDLE_VALUE as isize {
        return Vec::new();
    }
    let mut out = Vec::new();
    for index in 0.. {
        // SAFETY: zeroed POD with cbSize set.
        let mut info: SP_DEVINFO_DATA = unsafe { zeroed() };
        info.cbSize = size_of::<SP_DEVINFO_DATA>() as u32;
        // SAFETY: valid set and out-struct.
        if unsafe { SetupDiEnumDeviceInfo(set, index, &mut info) } == 0 {
            break; // ERROR_NO_MORE_ITEMS
        }
        let mut id = [0u16; 512];
        // SAFETY: buffer length in characters.
        if unsafe { CM_Get_Device_IDW(info.DevInst, id.as_mut_ptr(), id.len() as u32, 0) }
            != CR_SUCCESS
        {
            continue;
        }
        let instance_id = from_wide(&id);
        let Some((vid, pid)) = parse_usb_instance(&instance_id) else {
            continue;
        };
        if vid != vendor_id {
            continue;
        }
        out.push(UsbDevice {
            instance_id,
            vendor_id: vid,
            product_id: pid,
            description: bus_reported_description(info.DevInst),
        });
    }
    // SAFETY: destroying the set created above.
    unsafe { SetupDiDestroyDeviceInfoList(set) };
    out
}

/// Waits on a high-resolution waitable timer (Windows 10 1803 and later),
/// falling back to a normal waitable timer, then to `sleep`. It never spins
/// and never changes the system-wide timer resolution.
pub struct TimerPacer {
    timer: HANDLE,
}

// SAFETY: the timer handle is owned by this value and used by one thread
// at a time (the reader thread that owns the connection).
unsafe impl Send for TimerPacer {}

impl TimerPacer {
    pub fn new() -> Self {
        // SAFETY: unnamed timer without attributes; null on failure.
        let mut timer = unsafe {
            CreateWaitableTimerExW(
                null(),
                null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            )
        };
        if timer.is_null() {
            // SAFETY: as above, without the high-resolution flag.
            timer = unsafe { CreateWaitableTimerExW(null(), null(), 0, TIMER_ALL_ACCESS) };
        }
        Self { timer }
    }
}

impl Default for TimerPacer {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for TimerPacer {
    fn drop(&mut self) {
        if !self.timer.is_null() {
            // SAFETY: closing the handle this value owns.
            unsafe { CloseHandle(self.timer) };
        }
    }
}

fn filetime(f: FILETIME) -> Duration {
    let ticks = ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64;
    Duration::from_nanos(ticks.saturating_mul(100))
}

impl Pacer for TimerPacer {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn wait(&mut self, d: Duration) {
        if !self.timer.is_null() {
            // Relative due time in 100 ns units (negative means relative).
            let due = -((d.as_nanos() / 100).max(1) as i64);
            // SAFETY: valid timer handle; no completion routine.
            if unsafe { SetWaitableTimer(self.timer, &due, 0, None, null(), 0) } != 0 {
                // The cap only matters if the timer never fires.
                let cap = (d.as_millis() as u32).saturating_add(50);
                // SAFETY: valid handle.
                let r = unsafe { WaitForSingleObject(self.timer, cap) };
                // Signalled, or the cap (longer than `d`) passed: waited
                // enough either way. Only a failed wait falls back to sleep.
                if r != WAIT_FAILED {
                    return;
                }
            }
        }
        std::thread::sleep(d);
    }

    fn thread_cpu(&self) -> Option<Duration> {
        // SAFETY: zeroed POD out-params; pseudo-handle of this thread.
        let (mut c, mut e, mut k, mut u): (FILETIME, FILETIME, FILETIME, FILETIME) =
            unsafe { (zeroed(), zeroed(), zeroed(), zeroed()) };
        // SAFETY: valid pseudo-handle and out-pointers.
        let ok = unsafe { GetThreadTimes(GetCurrentThread(), &mut c, &mut e, &mut k, &mut u) };
        (ok != 0).then(|| filetime(k) + filetime(u))
    }
}

// The structs must match Windows' layouts exactly: XINPUT_STATE is 16 bytes,
// XINPUT_CAPABILITIES 20, the Ex variant 32, XINPUT_BATTERY_INFORMATION 2.
const _: () = assert!(size_of::<XInputState>() == 16);
const _: () = assert!(size_of::<XInputCapabilities>() == 20);
const _: () = assert!(size_of::<XInputCapabilitiesEx>() == 32);
const _: () = assert!(size_of::<XInputBatteryInformation>() == 2);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usb_instance_ids_are_parsed_and_interfaces_skipped() {
        assert_eq!(
            parse_usb_instance(r"USB\VID_3537&PID_1022\6&1A2B&0&1"),
            Some((0x3537, 0x1022))
        );
        assert_eq!(
            parse_usb_instance(r"usb\vid_3537&pid_10ab\x"),
            Some((0x3537, 0x10AB))
        );
        assert_eq!(parse_usb_instance(r"USB\VID_3537&PID_1022&MI_00\7&1"), None);
        assert_eq!(parse_usb_instance(r"HID\VID_3537&PID_1022\1"), None);
        assert_eq!(parse_usb_instance(r"USB\ROOT_HUB30\4&1"), None);
    }

    /// Real XInput on this PC: lists the four slots. No controller needed.
    /// `cargo test -p nexus-xinput --lib windows::tests::xinput_slots -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn xinput_slots() {
        let x = WindowsXInput::load();
        println!(
            "check: {:?}; GetStateEx: {}; GetCapabilitiesEx: {}",
            x.check(),
            x.get_state_ex.is_some(),
            x.get_capabilities_ex.is_some()
        );
        for slot in 0..4 {
            println!(
                "slot {slot}: state {:?}; identity {:?}; battery {:?}",
                x.state(slot),
                x.identity(slot),
                x.battery(slot)
            );
        }
        for d in usb_devices(crate::VENDOR_ID_GAMESIR) {
            println!("USB: {d:?}");
        }
    }
}
