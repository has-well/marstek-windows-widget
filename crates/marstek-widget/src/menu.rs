//! Menu of the widget.

use marstek_core::{
    battery::Mode,
    fleet::Fleet,
    format::percent,
    monitor::Monitor,
    protocol::Command,
    settings::WindowLayer,
    texts::{Language, Texts, fill},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, WPARAM},
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        UI::WindowsAndMessaging::{
            AppendMenuW, CreatePopupMenu, DestroyMenu, HMENU, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING,
            PostMessageW, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_NULL,
        },
    },
    core::{HSTRING, PCSTR, PCWSTR, Result, w},
};

use crate::{paths::Paths, system};

const DISCHARGE_DEPTHS: [u8; 5] = [50, 60, 70, 80, 88];
const RESERVES: [u8; 5] = [12, 20, 30, 40, 50];
const INTERVALS_MINUTES: [u32; 4] = [1, 2, 5, 10];
const OPACITIES: [u8; 3] = [100, 85, 70];

/// What the user has chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    Refresh,
    Copy,
    OpenHistory,
    OpenEvents,
    OpenErrors,
    CreateReport,
    /// A command for the battery with the question to ask before.
    Send(Command, String),
    Reserve(u8),
    /// Seconds.
    Interval(u32),
    Pause,
    /// Show the details of a battery.
    Select(u32),
    AddBattery,
    Rename,
    Remove,
    Address,
    Notifications,
    Card,
    Layer(WindowLayer),
    Solar,
    Compact,
    Animations,
    Opacity(u8),
    Language(Language),
    StartWithWindows,
    Exit,
}

struct Builder {
    choices: Vec<Choice>,
}

/// A menu that is destroyed together with its submenus.
struct Menu(HMENU);

impl Drop for Menu {
    fn drop(&mut self) {
        // SAFETY: the menu was created by this module and is closed.
        let _ = unsafe { DestroyMenu(self.0) };
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    Plain,
    Checked,
    Disabled,
}

impl Look {
    fn checked(is_checked: bool) -> Self {
        if is_checked { Self::Checked } else { Self::Plain }
    }

    fn enabled(is_enabled: bool) -> Self {
        if is_enabled { Self::Plain } else { Self::Disabled }
    }
}

impl Builder {
    fn item(&mut self, menu: HMENU, text: &str, choice: Choice, look: Look) -> Result<()> {
        self.choices.push(choice);
        let flags = match look {
            Look::Plain => MF_STRING,
            Look::Checked => MF_STRING | MF_CHECKED,
            Look::Disabled => MF_STRING | MF_GRAYED,
        };
        // SAFETY: the text lives until the call returns.
        unsafe { AppendMenuW(menu, flags, self.choices.len(), &HSTRING::from(text)) }
    }

    fn empty_submenu(menu: HMENU, text: &str) -> Result<HMENU> {
        // SAFETY: the submenu belongs to the menu after the call and is destroyed with it.
        unsafe {
            let submenu = CreatePopupMenu()?;
            AppendMenuW(menu, MF_POPUP, submenu.0 as usize, &HSTRING::from(text))?;
            Ok(submenu)
        }
    }

    fn submenu(
        &mut self,
        menu: HMENU,
        text: &str,
        items: impl IntoIterator<Item = (String, Choice, Look)>,
    ) -> Result<()> {
        let submenu = Self::empty_submenu(menu, text)?;
        items
            .into_iter()
            .try_for_each(|(text, choice, look)| self.item(submenu, &text, choice, look))
    }
}

/// Shows the menu at a point of the screen and waits for the choice.
///
/// Nothing may be borrowed meanwhile: the window continues to receive messages.
pub fn choose(window: HWND, position: POINT, menu: PreparedMenu) -> Option<Choice> {
    // SAFETY: the menu lives until the calls return. The empty message is needed for the menu to close properly.
    let index = unsafe {
        let flags = (TPM_RETURNCMD | TPM_RIGHTBUTTON).0;
        let index = TrackPopupMenuEx(menu.menu.0, flags, position.x, position.y, window, None);
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        index.0
    };
    let index = usize::try_from(index).ok()?.checked_sub(1)?;
    menu.choices.into_iter().nth(index)
}

/// A menu that is ready to be shown.
pub struct PreparedMenu {
    menu: Menu,
    choices: Vec<Choice>,
}

/// Creates the menu for the current state.
pub fn prepare(fleet: &Fleet, paths: &Paths, uses_animations: bool) -> Result<PreparedMenu> {
    let settings = fleet.settings();
    let texts = settings.language.texts();
    let monitor = fleet.selected();
    let state = monitor.state();
    // SAFETY: the wrapper destroys the menu.
    let menu = Menu(unsafe { CreatePopupMenu()? });
    let top = menu.0;
    let mut builder = Builder { choices: Vec::new() };
    let is_ready = Look::enabled(!state.is_busy);

    builder.item(top, texts.menu_refresh, Choice::Refresh, is_ready)?;
    builder.item(
        top,
        texts.menu_copy,
        Choice::Copy,
        Look::enabled(state.reading.is_some()),
    )?;
    builder.item(
        top,
        texts.menu_history,
        Choice::OpenHistory,
        Look::enabled(paths.history(monitor.station()).exists()),
    )?;
    let logs = [
        (
            texts.menu_event_log.to_owned(),
            Choice::OpenEvents,
            Look::enabled(paths.events.exists()),
        ),
        (
            texts.menu_error_log.to_owned(),
            Choice::OpenErrors,
            Look::enabled(paths.errors.exists()),
        ),
        (texts.menu_report.to_owned(), Choice::CreateReport, Look::Plain),
    ];
    builder.submenu(top, texts.menu_diagnostics, logs)?;
    separate(top)?;
    add_batteries(&mut builder, top, fleet, texts)?;
    add_battery(&mut builder, top, monitor, texts)?;
    separate(top)?;

    let minutes = |minutes: u32| fill(texts.minutes, &[&minutes.to_string()]);
    let current = monitor.normal_interval().as_secs();
    let intervals = INTERVALS_MINUTES.map(|value| {
        let is_current = !state.is_paused && current == i64::from(value * 60);
        (minutes(value), Choice::Interval(value * 60), Look::checked(is_current))
    });
    let pause = (
        texts.menu_pause.to_owned(),
        Choice::Pause,
        Look::checked(state.is_paused),
    );
    builder.submenu(top, texts.menu_interval, intervals.into_iter().chain([pause]))?;
    let is_on = Look::checked;
    builder.item(
        top,
        texts.menu_notifications,
        Choice::Notifications,
        is_on(settings.show_notifications),
    )?;
    builder.item(top, texts.menu_card, Choice::Card, is_on(settings.show_card))?;
    let layers = [
        (texts.menu_layer_desktop, WindowLayer::Desktop),
        (texts.menu_layer_normal, WindowLayer::Normal),
        (texts.menu_layer_top, WindowLayer::Top),
    ];
    let layers = layers.map(|(text, layer)| (text.to_owned(), Choice::Layer(layer), is_on(settings.layer == layer)));
    builder.submenu(top, texts.menu_layer, layers)?;
    builder.item(top, texts.menu_solar, Choice::Solar, is_on(monitor.shows_solar()))?;
    builder.item(top, texts.menu_compact, Choice::Compact, is_on(settings.is_compact))?;
    builder.item(top, texts.menu_animations, Choice::Animations, is_on(uses_animations))?;
    let opacities = OPACITIES.map(|value| {
        let text = if value == 100 {
            texts.menu_transparency_none.to_owned()
        } else {
            percent(f64::from(100 - value))
        };
        let is_current = (settings.opacity * 100.0 - f64::from(value)).abs() < 1.0;
        (text, Choice::Opacity(value), is_on(is_current))
    });
    builder.submenu(top, texts.menu_transparency, opacities)?;
    let languages = [("English", Language::English), ("Українська", Language::Ukrainian)].map(|(text, value)| {
        (
            text.to_owned(),
            Choice::Language(value),
            is_on(settings.language == value),
        )
    });
    builder.submenu(top, texts.menu_language, languages)?;
    builder.item(
        top,
        texts.menu_auto_start,
        Choice::StartWithWindows,
        is_on(system::starts_with_windows()),
    )?;
    separate(top)?;
    builder.item(top, texts.menu_exit, Choice::Exit, Look::Plain)?;
    Ok(PreparedMenu {
        menu,
        choices: builder.choices,
    })
}

fn separate(menu: HMENU) -> Result<()> {
    // SAFETY: a separator has no text.
    unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) }
}

/// The list of batteries. With several of them, the items below belong to the selected one.
fn add_batteries(builder: &mut Builder, menu: HMENU, fleet: &Fleet, texts: &Texts) -> Result<()> {
    let selected = fleet.selected().station().id;
    let is_ready = Look::enabled(!fleet.selected().state().is_busy);
    let submenu = Builder::empty_submenu(menu, texts.menu_batteries)?;
    for monitor in fleet.monitors() {
        let id = monitor.station().id;
        let name = escape(&fleet.name(monitor));
        builder.item(submenu, &name, Choice::Select(id), Look::checked(id == selected))?;
    }
    separate(submenu)?;
    builder.item(submenu, texts.menu_add, Choice::AddBattery, Look::Plain)?;
    builder.item(submenu, texts.menu_rename, Choice::Rename, Look::Plain)?;
    builder.item(submenu, texts.menu_address, Choice::Address, is_ready)?;
    let can_remove = Look::enabled(fleet.is_group());
    builder.item(submenu, texts.menu_remove, Choice::Remove, can_remove)?;
    if fleet.is_group() {
        builder.item(
            menu,
            &escape(&fleet.name(fleet.selected())),
            Choice::Refresh,
            Look::Disabled,
        )?;
    }
    Ok(())
}

/// In a menu, `&` underlines the next character.
fn escape(text: &str) -> String {
    text.replace('&', "&&")
}

fn add_battery(builder: &mut Builder, menu: HMENU, monitor: &Monitor, texts: &Texts) -> Result<()> {
    let state = monitor.state();
    let model = monitor.model();
    let can_control = monitor.can_control();
    if can_control {
        let available = [Mode::Ups, Mode::Auto, Mode::Ai]
            .into_iter()
            .filter(|mode| *mode != Mode::Ups || model.supports_ups());
        let items = available.map(|mode| {
            let question = fill(texts.menu_mode_confirm, &[mode.as_str()]);
            let look = Look::checked(state.mode.as_ref() == Some(&mode));
            (
                mode.as_str().to_owned(),
                Choice::Send(Command::SetMode(mode), question),
                look,
            )
        });
        builder.submenu(menu, texts.menu_mode, items)?;
    } else {
        let text = fill(texts.menu_needs_firmware, &[&model.control_since().to_string()]);
        builder.item(menu, &text, Choice::Refresh, Look::Disabled)?;
    }

    if let Some(current) = state.discharge_depth.filter(|_| can_control) {
        let depths = DISCHARGE_DEPTHS.map(|depth| {
            let numbers = [depth.to_string(), (100 - depth).to_string()];
            let numbers = numbers.each_ref().map(String::as_str);
            let question = fill(texts.menu_discharge_depth_confirm, &numbers);
            let choice = Choice::Send(Command::SetDischargeDepth(depth), question);
            (
                fill(texts.menu_discharge_depth_item, &numbers),
                choice,
                Look::checked(depth == current),
            )
        });
        builder.submenu(menu, texts.menu_discharge_depth, depths)?;
    } else if state.discharge_depth.is_none() {
        let current = monitor.station().reserve_percent;
        let reserves = RESERVES.map(|value| {
            (
                percent(value.into()),
                Choice::Reserve(value),
                Look::checked(value == current),
            )
        });
        builder.submenu(menu, texts.menu_reserve, reserves)?;
    }

    if let Some(is_on) = state.is_led_on.filter(|_| can_control) {
        let question = if is_on {
            texts.menu_led_off_confirm
        } else {
            texts.menu_led_on_confirm
        };
        let choice = Choice::Send(Command::SetLed(!is_on), question.to_owned());
        builder.item(menu, texts.menu_led, choice, Look::checked(is_on))?;
    }
    Ok(())
}

/// Makes menus of this program dark like the widget itself.
///
/// Windows has no documented way to do this. If a future version drops these functions, menus are light.
pub fn use_dark_menus() {
    const SET_PREFERRED_APP_MODE: usize = 135;
    const FORCE_DARK: i32 = 2;
    type SetPreferredAppMode = unsafe extern "system" fn(i32) -> i32;
    // SAFETY: this function has had the same signature under this number since Windows 10 1903.
    unsafe {
        let Ok(library) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else {
            return;
        };
        if let Some(function) = GetProcAddress(library, PCSTR(SET_PREFERRED_APP_MODE as *const u8)) {
            let set_mode: SetPreferredAppMode = std::mem::transmute(function);
            set_mode(FORCE_DARK);
        }
    }
}
