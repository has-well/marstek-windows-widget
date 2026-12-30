//! Marstek Widget: charge and load of a Marstek home battery on the Windows desktop.
//!
//! One file is both the program and its installer, see [`options::parse`].

#![windows_subsystem = "windows"]
#![allow(missing_docs, reason = "nobody uses this crate as a library")]

#[cfg(not(windows))]
compile_error!("The widget runs only on Windows. Build it for a Windows target, see README.md.");

mod app;
mod canvas;
mod card;
mod chart;
mod dialogs;
mod layer;
mod logs;
mod menu;
mod motion;
mod options;
mod paths;
mod picture;
mod setup;
mod system;
mod theme;
mod tray;
mod view;
mod window;
mod worker;

use std::{env, fs};

use marstek_core::settings::{Settings, SettingsStore, Station};
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, LPARAM, WPARAM},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
            Threading::CreateMutexW,
        },
        UI::WindowsAndMessaging::{
            ASFW_ANY, AllowSetForegroundWindow, DispatchMessageW, FindWindowW, GetMessageW, MSG, PostMessageW,
            TranslateMessage,
        },
    },
    core::{HSTRING, PCWSTR, Result, w},
};

use crate::{
    app::{App, MESSAGE_OPEN},
    options::{Action, RunOptions},
    paths::Paths,
};

const WINDOW_CLASS: &str = "MarstekWidget.Window";

fn main() {
    let arguments: Vec<String> = env::args_os()
        .skip(1)
        .map(|value| value.to_string_lossy().into_owned())
        .collect();
    let action = options::parse(&arguments, &env::current_exe().unwrap_or_default());
    let data = if let Action::Run(options) = &action {
        options.data.as_deref()
    } else {
        None
    };
    let paths = Paths::new(data);
    let _ = fs::create_dir_all(&paths.folder); // if it fails, the widget works without files
    logs::start(&paths.errors);

    // SAFETY: the first call on this thread. Shortcuts, pictures and notifications need it.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let settings = SettingsStore::load(paths.settings.clone()).current().clone();
    match &action {
        Action::Run(options) => {
            if let Err(error) = run(options, paths, settings) {
                log::error!("The widget has stopped: {error}");
                dialogs::error(&error.to_string());
            }
        }
        Action::Setup | Action::Install | Action::Uninstall => setup::run(&action, settings.language.texts()),
    }
}

fn run(options: &RunOptions, paths: Paths, mut settings: Settings) -> Result<()> {
    let instance = if paths.is_test { None } else { Some(Instance::new()?) };
    if instance.as_ref().is_some_and(|instance| instance.is_second) {
        open_first_instance();
        return Ok(());
    }
    if let Some(host) = &options.host {
        settings.stations = vec![Station {
            host: host.clone(),
            port: options.port.unwrap_or(Station::DEFAULT_PORT),
            ..Station::default()
        }];
    }

    menu::use_dark_menus();
    let class = if paths.is_test {
        format!("{WINDOW_CLASS}.Test")
    } else {
        WINDOW_CLASS.to_owned()
    };
    let window = window::create(&class)?;
    let app = Box::new(App::new(window, paths, settings, options)?);
    // SAFETY: the app is dropped after `disconnect`.
    unsafe { window::connect(window, &raw const *app) };
    app.start(options.is_updated);
    process_messages();
    app.stop();
    window::disconnect(window);
    Ok(())
}

fn process_messages() {
    let mut message = MSG::default();
    // SAFETY: the structure lives as long as the loop. Zero means the end, a negative number an error.
    unsafe {
        while GetMessageW(&raw mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&raw const message);
            DispatchMessageW(&raw const message);
        }
    }
}

/// Makes sure that the widget runs only once.
struct Instance {
    mutex: HANDLE,
    is_second: bool,
}

impl Instance {
    fn new() -> Result<Self> {
        // SAFETY: the handle is closed in `drop`. The error code belongs to the call before.
        unsafe {
            let mutex = CreateMutexW(None, true, w!("MarstekWidget.Single"))?;
            Ok(Self {
                mutex,
                is_second: GetLastError() == ERROR_ALREADY_EXISTS,
            })
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: the handle was opened in `new`.
        let _ = unsafe { CloseHandle(self.mutex) };
    }
}

fn open_first_instance() {
    // SAFETY: the text lives until the call returns. The window may have been closed meanwhile.
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let window = FindWindowW(&HSTRING::from(WINDOW_CLASS), PCWSTR::null());
        let result = window.and_then(|window| PostMessageW(Some(window), MESSAGE_OPEN, WPARAM(0), LPARAM(0)));
        if let Err(error) = result {
            log::info!("The running widget did not respond: {error}");
        }
    }
}
