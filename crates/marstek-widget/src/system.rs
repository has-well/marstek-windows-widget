//! Small services of Windows.

use std::{ffi::c_void, path::Path};

use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, POINT, RECT},
        Graphics::Gdi::{
            GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromPoint,
            MonitorFromRect,
        },
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::CF_UNICODETEXT,
            Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
        },
        UI::{
            Shell::ShellExecuteW,
            WindowsAndMessaging::{
                GetCursorPos, SPI_GETCLIENTAREAANIMATION, SW_SHOWNORMAL, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
                SystemParametersInfoW,
            },
        },
    },
    core::{BOOL, HSTRING, PCWSTR, Result, w},
};
use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "MarstekWidget";

/// Whether animations are turned on in the settings of Windows.
pub fn uses_animations() -> bool {
    let mut is_on = BOOL(1);
    // SAFETY: the setting is written to a variable of the right type.
    let result = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut is_on).cast::<c_void>()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    result.is_err() || is_on.as_bool()
}

/// Whether the computer is plugged in. `None` if Windows does not know.
pub fn has_external_power() -> Option<bool> {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: the structure lives until the call returns.
    unsafe { GetSystemPowerStatus(&raw mut status) }.ok()?;
    match status.ACLineStatus {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// Version of Windows for the report.
pub fn windows_version() -> String {
    let read = || {
        let key = LOCAL_MACHINE.open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")?;
        let release = key.get_string("DisplayVersion").unwrap_or_default();
        Result::Ok(format!(
            "{release} (build {}.{})",
            key.get_string("CurrentBuild")?,
            key.get_u32("UBR")?
        ))
    };
    read().unwrap_or_else(|_| "unknown".to_owned())
}

/// Opens a file with its usual program.
pub fn open(path: &Path) {
    // SAFETY: all strings live until the call returns.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as usize <= 32 {
        log::warn!("The file {} was not opened: code {}", path.display(), result.0 as usize);
    }
}

/// Puts a text on the clipboard.
pub fn copy(window: HWND, text: &str) -> Result<()> {
    let characters: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the memory is as large as the text. After `SetClipboardData` it belongs to Windows.
    unsafe {
        OpenClipboard(Some(window))?;
        let copied = EmptyClipboard().and_then(|()| {
            let memory = GlobalAlloc(GMEM_MOVEABLE, characters.len() * size_of::<u16>())?;
            let target = GlobalLock(memory).cast::<u16>();
            target.copy_from_nonoverlapping(characters.as_ptr(), characters.len());
            let _ = GlobalUnlock(memory);
            SetClipboardData(CF_UNICODETEXT.0.into(), Some(HANDLE(memory.0)))
        });
        CloseClipboard()?;
        copied.map(|_| ())
    }
}

/// Position of the mouse on the screen.
pub fn cursor() -> POINT {
    let mut point = POINT::default();
    // SAFETY: the structure lives until the call returns. On an error it stays at zero.
    let _ = unsafe { GetCursorPos(&raw mut point) };
    point
}

/// Work area of the screen with this point.
pub fn work_area(point: POINT) -> RECT {
    // SAFETY: no pointers are passed.
    monitor_area(unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) })
}

/// Whether a part of the rectangle is on any screen.
pub fn is_on_screen(area: &RECT) -> bool {
    // SAFETY: the rectangle lives until the call returns.
    !unsafe { MonitorFromRect(area, MONITOR_DEFAULTTONULL) }.is_invalid()
}

fn monitor_area(monitor: HMONITOR) -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure lives until the call returns. On an error it stays empty.
    let _ = unsafe { GetMonitorInfoW(monitor, &raw mut info) };
    info.rcWork
}

/// Whether the widget starts together with Windows.
pub fn starts_with_windows() -> bool {
    CURRENT_USER
        .open(RUN_KEY)
        .is_ok_and(|key| key.get_string(RUN_VALUE).is_ok())
}

/// Starts the program together with Windows. `None` turns this off.
pub fn set_start_with_windows(executable: Option<&Path>) -> Result<()> {
    let key = CURRENT_USER.create(RUN_KEY)?;
    match executable {
        Some(path) => key.set_string(RUN_VALUE, format!("\"{}\"", path.display())),
        None if starts_with_windows() => key.remove_value(RUN_VALUE),
        None => Ok(()),
    }
}
