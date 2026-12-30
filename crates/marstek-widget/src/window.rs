//! Transparent windows: the widget itself and its tooltips.

use std::cell::{Cell, RefCell};

use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::GetDpiForWindow,
            WindowsAndMessaging::{
                CS_DBLCLKS, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW,
                GetWindowRect, IDC_ARROW, LoadCursorW, LoadIconW, RegisterClassExW, SW_HIDE, SW_SHOWNOACTIVATE,
                SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW, SetWindowPos, ShowWindow, ULW_ALPHA,
                UpdateLayeredWindow, WINDOW_EX_STYLE, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
                WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP, WindowFromPoint,
            },
        },
    },
    core::{HSTRING, PCWSTR, Result, w},
};

use crate::{
    app::App,
    canvas::{Canvas, Surface},
    system,
    view::TipView,
};

const ICON: usize = 1;

/// Creates the invisible main window. Messages are ignored until [`connect`].
pub fn create(class: &str) -> Result<HWND> {
    create_layered(class, w!("Marstek Widget"), WS_EX_TOOLWINDOW, None)
}

/// Sends all messages of the window to the program.
///
/// # Safety
///
/// `app` has to stay valid until [`disconnect`].
pub unsafe fn connect(window: HWND, app: *const App) {
    // SAFETY: the window belongs to this thread.
    unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, app as isize) };
}

/// Destroys the window.
pub fn disconnect(window: HWND) {
    // SAFETY: the window belongs to this thread.
    unsafe {
        SetWindowLongPtrW(window, GWLP_USERDATA, 0);
        let _ = DestroyWindow(window);
    }
}

fn create_layered(class: &str, title: PCWSTR, style: WINDOW_EX_STYLE, owner: Option<HWND>) -> Result<HWND> {
    let class = HSTRING::from(class);
    // SAFETY: the texts live until the calls return, and the function has the right signature.
    unsafe {
        let module: HINSTANCE = GetModuleHandleW(None)?.into();
        let description = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(on_message),
            hInstance: module,
            hIcon: LoadIconW(Some(module), PCWSTR(ICON as *const u16)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        RegisterClassExW(&raw const description); // fails if the class already exists, which is fine
        CreateWindowExW(
            style | WS_EX_LAYERED,
            &class,
            title,
            WS_POPUP,
            0,
            0,
            0,
            0,
            owner,
            None,
            Some(module),
            None,
        )
    }
}

unsafe extern "system" fn on_message(window: HWND, message: u32, wide: WPARAM, long: LPARAM) -> LRESULT {
    // SAFETY: the pointer is either zero or a valid `App`, see `connect`. It is used only on this thread.
    let app = unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *const App).as_ref() };
    app.and_then(|app| app.on_message(message, wide, long))
        // SAFETY: the arguments come from Windows.
        .unwrap_or_else(|| unsafe { DefWindowProcW(window, message, wide, long) })
}

/// Shows a finished drawing in a window.
pub fn present(window: HWND, surface: &Surface, opacity: f32) -> Result<()> {
    let size = SIZE {
        cx: surface.width,
        cy: surface.height,
    };
    let origin = POINT::default();
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        SourceConstantAlpha: (opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
        AlphaFormat: AC_SRC_ALPHA as u8,
        ..Default::default()
    };
    // SAFETY: all structures live until the call returns.
    unsafe {
        UpdateLayeredWindow(
            window,
            None,
            None,
            Some(&raw const size),
            Some(surface.context),
            Some(&raw const origin),
            COLORREF(0),
            Some(&raw const blend),
            ULW_ALPHA,
        )
    }
}

/// Pixels per unit of 1/96 inch on the screen of the window.
pub fn scale(window: HWND) -> f32 {
    // SAFETY: the window belongs to this thread.
    let dpi = unsafe { GetDpiForWindow(window) };
    if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
}

/// Place of the window on the screen.
pub fn area(window: HWND) -> RECT {
    let mut area = RECT::default();
    // SAFETY: the structure lives until the call returns. On an error it stays empty.
    let _ = unsafe { GetWindowRect(window, &raw mut area) };
    area
}

/// Whether other windows hide the whole window. Checks a grid of points, which is enough for ordinary windows.
pub fn is_covered(window: HWND) -> bool {
    const STEPS: i32 = 6;
    let area = area(window);
    let point = |column: i32, row: i32| POINT {
        x: area.left + (area.right - area.left) * column / STEPS,
        y: area.top + (area.bottom - area.top) * row / STEPS,
    };
    (1..STEPS)
        .flat_map(|row| (1..STEPS).map(move |column| point(column, row)))
        // SAFETY: the call has no requirements.
        .all(|point| unsafe { WindowFromPoint(point) } != window)
}

/// Moves the window without changing its size.
pub fn move_to(window: HWND, x: i32, y: i32) {
    // SAFETY: the window belongs to this thread.
    let result = unsafe { SetWindowPos(window, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
    if let Err(error) = result {
        log::info!("The window was not moved: {error}");
    }
}

/// Shows or hides the window.
pub fn set_visible(window: HWND, is_visible: bool) {
    // SAFETY: the window belongs to this thread.
    let _ = unsafe { ShowWindow(window, if is_visible { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
}

/// A window with an explanation next to the mouse.
#[derive(Debug)]
pub struct Tooltip {
    window: HWND,
    surface: RefCell<Option<Surface>>,
    is_visible: Cell<bool>,
}

impl Tooltip {
    /// Creates an invisible window.
    pub fn new(owner: HWND) -> Result<Self> {
        let style = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
        let window = create_layered("MarstekWidget.Tip", PCWSTR::null(), style, Some(owner))?;
        Ok(Self {
            window,
            surface: RefCell::default(),
            is_visible: Cell::new(false),
        })
    }

    /// Shows a text under the mouse.
    pub fn show(&self, canvas: &Canvas, text: &str, scale: f32) -> Result<()> {
        let view = TipView::new(canvas, text)?;
        let (width, height) = view.size();
        let (width, height) = ((width * scale).ceil() as i32, (height * scale).ceil() as i32);
        let surface = Surface::new(width, height)?;
        canvas.draw(&surface, scale, |painter| view.paint(painter))?;

        let mouse = system::cursor();
        let screen = system::work_area(mouse);
        let below = mouse.y + (20.0 * scale) as i32;
        let y = if below + height > screen.bottom {
            mouse.y - height - (8.0 * scale) as i32
        } else {
            below
        };
        move_to(
            self.window,
            mouse.x.min(screen.right - width).max(screen.left),
            y.max(screen.top),
        );
        present(self.window, &surface, 1.0)?;
        *self.surface.borrow_mut() = Some(surface);
        set_visible(self.window, true);
        self.is_visible.set(true);
        Ok(())
    }

    /// Hides the window.
    pub fn hide(&self) {
        if self.is_visible.replace(false) {
            set_visible(self.window, false);
        }
    }
}
