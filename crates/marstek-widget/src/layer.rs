//! Keeps the window on the desktop: under all other windows, but visible after Win+D.

use std::{
    cell::Cell,
    sync::atomic::{AtomicIsize, Ordering},
    time::{Duration, Instant},
};

use marstek_core::settings::WindowLayer;
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
        WindowsAndMessaging::{
            EVENT_SYSTEM_FOREGROUND, GW_HWNDPREV, GWL_EXSTYLE, GetClassNameW, GetForegroundWindow, GetWindow,
            GetWindowLongPtrW, GetWindowThreadProcessId, HWND_BOTTOM, HWND_NOTOPMOST, HWND_TOPMOST, IsWindowVisible,
            KillTimer, PostMessageW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow,
            SetTimer, SetWindowLongPtrW, SetWindowPos, WINDOWPOS, WINEVENT_OUTOFCONTEXT, WS_EX_NOACTIVATE,
        },
    },
};

const CHECKS_AFTER_CHANGE: u32 = 8;
const CHECK_INTERVAL_MS: u32 = 150;
const MINIMUM_RAISED_TIME: Duration = Duration::from_secs(3);

/// Window that is told about changes of the active window.
static LISTENER: AtomicIsize = AtomicIsize::new(0);
static MESSAGE: AtomicIsize = AtomicIsize::new(0);

/// Place of the window among the others.
///
/// All fields are cells, because Windows calls the window back while its place is being changed.
#[derive(Debug)]
pub struct Layer {
    window: HWND,
    timer: usize,
    hook: HWINEVENTHOOK,
    is_on_desktop: Cell<bool>,
    is_above_desktop: Cell<bool>,
    raised_at: Cell<Option<Instant>>,
    is_own_change: Cell<bool>,
    checks_left: Cell<u32>,
}

impl Layer {
    /// Starts to follow the active window. `message` is posted to the window after every change.
    pub fn new(window: HWND, message: u32, timer: usize) -> Self {
        LISTENER.store(window.0 as isize, Ordering::Relaxed);
        MESSAGE.store(message as isize, Ordering::Relaxed);
        // SAFETY: the callback is a function of this program and needs no other data.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(on_foreground_change),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        Self {
            window,
            timer,
            hook,
            is_on_desktop: Cell::new(false),
            is_above_desktop: Cell::new(false),
            raised_at: Cell::new(None),
            is_own_change: Cell::new(false),
            checks_left: Cell::new(0),
        }
    }

    /// Moves the window to a layer.
    pub fn set(&self, layer: WindowLayer) {
        let is_on_desktop = layer == WindowLayer::Desktop;
        self.is_on_desktop.set(is_on_desktop);
        self.raised_at.set(None);
        self.is_above_desktop.set(false);
        self.set_can_activate(!is_on_desktop);
        self.place(if layer == WindowLayer::Top {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        });
        if is_on_desktop {
            self.place(HWND_BOTTOM);
        }
    }

    /// Brings the window to the front until another window is used.
    pub fn raise(&self) {
        if self.is_on_desktop.get() {
            self.raised_at.set(Some(Instant::now()));
            self.is_above_desktop.set(false);
            self.set_can_activate(true);
            self.place(HWND_TOPMOST);
        }
        self.activate();
    }

    /// Lets the window become active while its menu or a question is open.
    pub fn begin_modal(&self) {
        if self.is_on_desktop.get() && self.raised_at.get().is_none() {
            self.set_can_activate(true);
        }
        self.activate();
    }

    /// Follows [`Self::begin_modal`].
    pub fn end_modal(&self) {
        if self.is_on_desktop.get() && self.raised_at.get().is_none() {
            self.set_can_activate(false);
        }
    }

    /// Another window became active.
    pub fn on_deactivated(&self) {
        if self.is_on_desktop.get() && self.raised_at.get().is_some() {
            self.lower();
        }
    }

    /// The active window has changed: the desktop may need a moment to show up.
    pub fn on_foreground_change(&self) {
        if self.is_on_desktop.get() {
            self.checks_left.set(CHECKS_AFTER_CHANGE);
            // SAFETY: the window belongs to this thread.
            unsafe { SetTimer(Some(self.window), self.timer, CHECK_INTERVAL_MS, None) };
        }
    }

    /// The timer has ticked.
    pub fn check(&self) {
        let left = self.checks_left.get().saturating_sub(1);
        self.checks_left.set(left);
        if left == 0 {
            // SAFETY: the window belongs to this thread. The timer may be stopped already.
            let _ = unsafe { KillTimer(Some(self.window), self.timer) };
            let is_forgotten = self
                .raised_at
                .get()
                .is_some_and(|raised| raised.elapsed() > MINIMUM_RAISED_TIME);
            if self.is_on_desktop.get() && is_forgotten && !is_own_window_active() {
                self.lower();
            }
        }
        if self.is_on_desktop.get() && self.raised_at.get().is_none() {
            self.update_order();
        }
    }

    /// Windows is about to change the order of windows: the widget stays at the bottom.
    pub fn on_position_changing(&self, position: &mut WINDOWPOS) {
        let is_kept = self.is_on_desktop.get()
            && self.raised_at.get().is_none()
            && !self.is_above_desktop.get()
            && !self.is_own_change.get();
        if is_kept {
            position.hwndInsertAfter = HWND_BOTTOM;
            position.flags &= !SWP_NOZORDER;
        }
    }

    fn lower(&self) {
        self.raised_at.set(None);
        self.set_can_activate(false);
        self.place(HWND_NOTOPMOST);
        self.place(HWND_BOTTOM);
    }

    fn update_order(&self) {
        if is_desktop(foreground()) {
            if !self.is_above_desktop.get() && self.is_covered_by_desktop() {
                self.is_above_desktop.set(true);
                self.place(HWND_TOPMOST);
            }
            return;
        }
        if self.is_above_desktop.replace(false) {
            self.place(HWND_NOTOPMOST);
        }
        if [0, CHECKS_AFTER_CHANGE - 1].contains(&self.checks_left.get()) {
            self.place(HWND_BOTTOM);
        }
    }

    fn is_covered_by_desktop(&self) -> bool {
        // SAFETY: a window that has been closed meanwhile only ends the search.
        let above = |window: &HWND| unsafe { GetWindow(*window, GW_HWNDPREV) }.ok();
        std::iter::successors(above(&self.window), above)
            // SAFETY: as above.
            .any(|window| is_desktop(window) && unsafe { IsWindowVisible(window) }.as_bool())
    }

    fn activate(&self) {
        // SAFETY: the window belongs to this thread. Windows may refuse, then it only blinks in the taskbar.
        let _ = unsafe { SetForegroundWindow(self.window) };
    }

    fn place(&self, after: HWND) {
        self.is_own_change.set(true);
        // SAFETY: the window belongs to this thread.
        let result = unsafe {
            SetWindowPos(
                self.window,
                Some(after),
                0,
                0,
                0,
                0,
                SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
            )
        };
        self.is_own_change.set(false);
        if let Err(error) = result {
            log::info!("The window was not moved to another layer: {error}");
        }
    }

    fn set_can_activate(&self, can_activate: bool) {
        // SAFETY: the window belongs to this thread, and the style is a plain number.
        unsafe {
            let style = GetWindowLongPtrW(self.window, GWL_EXSTYLE);
            let flag = WS_EX_NOACTIVATE.0 as isize;
            SetWindowLongPtrW(
                self.window,
                GWL_EXSTYLE,
                if can_activate { style & !flag } else { style | flag },
            );
        }
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        LISTENER.store(0, Ordering::Relaxed);
        // SAFETY: the hook was created in `new`.
        let _ = unsafe { UnhookWinEvent(self.hook) };
    }
}

unsafe extern "system" fn on_foreground_change(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    let window = HWND(LISTENER.load(Ordering::Relaxed) as *mut _);
    if !window.is_invalid() {
        let message = MESSAGE.load(Ordering::Relaxed) as u32;
        // SAFETY: a message to a window that is already closed only returns an error.
        let _ = unsafe { PostMessageW(Some(window), message, WPARAM(0), LPARAM(0)) };
    }
}

fn foreground() -> HWND {
    // SAFETY: no arguments.
    unsafe { GetForegroundWindow() }
}

fn is_own_window_active() -> bool {
    let mut process = 0;
    // SAFETY: the variable lives until the call returns.
    unsafe { GetWindowThreadProcessId(foreground(), Some(&raw mut process)) };
    process == std::process::id()
}

fn is_desktop(window: HWND) -> bool {
    let mut name = [0; 32];
    // SAFETY: the length of the buffer is passed together with it.
    let length = unsafe { GetClassNameW(window, &mut name) };
    let name = String::from_utf16_lossy(&name[..usize::try_from(length).unwrap_or_default()]);
    name == "Progman" || name == "WorkerW"
}
