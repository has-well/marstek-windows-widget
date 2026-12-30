//! Icon in the notification area.

use std::cell::{Cell, RefCell};

use marstek_core::display::{Notification, TrayDisplay};
use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::Gdi::{CreateBitmap, DeleteObject},
        UI::{
            Shell::{
                NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIM_MODIFY,
                NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{CreateIconIndirect, DestroyIcon, HICON, ICONINFO},
        },
    },
    core::Result,
};

use crate::{
    canvas::{Canvas, Surface, TextStyle},
    view::severity_of_tray,
};

const SIZE: i32 = 32;
const ICON_ID: u32 = 1;

/// The icon.
#[derive(Debug)]
pub struct Tray {
    window: HWND,
    message: u32,
    is_added: Cell<bool>,
    icon: Cell<HICON>,
    shown: RefCell<Option<TrayDisplay>>,
}

impl Tray {
    /// An icon that sends `message` to the window. It appears with the first [`Self::show`].
    pub fn new(window: HWND, message: u32) -> Self {
        Self {
            window,
            message,
            is_added: Cell::new(false),
            icon: Cell::default(),
            shown: RefCell::default(),
        }
    }

    /// Shows the state. Does nothing if it has not changed.
    pub fn show(&self, canvas: &Canvas, display: &TrayDisplay) {
        let mut shown = self.shown.borrow_mut();
        if self.is_added.get() && shown.as_ref() == Some(display) {
            return;
        }
        if shown
            .as_ref()
            .is_none_or(|old| (&old.text, old.color) != (&display.text, display.color))
        {
            match draw(canvas, display) {
                Ok(icon) => destroy(self.icon.replace(icon)),
                Err(error) => log::warn!("The icon was not drawn: {error}"),
            }
        }
        let mut data = self.data();
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = self.message;
        data.hIcon = self.icon.get();
        write(&mut data.szTip, &display.tip);
        let command = if self.is_added.get() { NIM_MODIFY } else { NIM_ADD };
        // SAFETY: the structure lives until the call returns.
        self.is_added
            .set(unsafe { Shell_NotifyIconW(command, &raw const data) }.as_bool());
        *shown = Some(display.clone());
    }

    /// The taskbar was started again and has lost all icons.
    pub fn on_taskbar_created(&self, canvas: &Canvas) {
        self.is_added.set(false);
        let display = self.shown.borrow().clone();
        if let Some(display) = display {
            self.show(canvas, &display);
        }
    }

    /// Shows a notification.
    pub fn notify(&self, notification: &Notification) {
        let mut data = self.data();
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = if notification.is_warning {
            NIIF_WARNING
        } else {
            NIIF_INFO
        };
        write(&mut data.szInfoTitle, &notification.title);
        // Windows does not show a notification without a text.
        write(
            &mut data.szInfo,
            if notification.text.is_empty() {
                " "
            } else {
                &notification.text
            },
        );
        // SAFETY: the structure lives until the call returns.
        if !unsafe { Shell_NotifyIconW(NIM_MODIFY, &raw const data) }.as_bool() {
            log::warn!("A notification was not shown: {}", notification.title);
        }
    }

    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: ICON_ID,
            ..Default::default()
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: the structure lives until the call returns.
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &self.data()) };
        destroy(self.icon.get());
    }
}

fn destroy(icon: HICON) {
    if !icon.is_invalid() {
        // SAFETY: the icon was created by `draw` and is not used any more.
        let _ = unsafe { DestroyIcon(icon) };
    }
}

fn draw(canvas: &Canvas, display: &TrayDisplay) -> Result<HICON> {
    const STYLE: TextStyle = TextStyle {
        size: 21.0,
        is_bold: true,
        is_icon: false,
        is_wrapped: false,
    };
    let surface = Surface::new(SIZE, SIZE)?;
    let (background, ink) = severity_of_tray(display.color);
    let size = SIZE as f32;
    canvas.draw(&surface, 1.0, |painter| {
        painter.fill_rounded(crate::canvas::Rect::new(0.0, 0.0, size, size), 5.0, background)?;
        let text = canvas.text(&display.text, STYLE, f32::MAX)?;
        painter.text(&text, ((size - text.width) / 2.0, (size - text.height) / 2.0), ink)
    })?;
    // SAFETY: Windows copies both bitmaps into the icon.
    unsafe {
        let mask = CreateBitmap(SIZE, SIZE, 1, 1, None);
        let info = ICONINFO {
            fIcon: true.into(),
            hbmMask: mask,
            hbmColor: surface.bitmap,
            ..Default::default()
        };
        let icon = CreateIconIndirect(&raw const info);
        let _ = DeleteObject(mask.into());
        icon
    }
}

/// Copies a text, cut to the size of the buffer with a zero at the end.
fn write(buffer: &mut [u16], text: &str) {
    let room = buffer.len() - 1;
    for (target, character) in buffer[..room].iter_mut().zip(text.encode_utf16()) {
        *target = character;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_is_cut() {
        let mut buffer = [0; 4];
        write(&mut buffer, "abcdef");
        assert_eq!(buffer, [97, 98, 99, 0]);
    }
}
