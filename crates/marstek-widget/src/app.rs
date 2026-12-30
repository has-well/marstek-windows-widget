//! The widget: connects the monitor, the window, the icon and the card.
//!
//! Everything here runs on one thread. Windows may call [`App::on_message`] again while another message is still
//! being handled, for example during a menu. So the cells are borrowed only for short steps and never while
//! something is shown that has its own message loop.

use std::{
    cell::{Cell, RefCell},
    fs,
    path::PathBuf,
    rc::Rc,
    time::Instant,
};

use jiff::{SignedDuration, civil::DateTime};
use marstek_core::{
    clock::Now,
    diagnostics::{Diagnostics, Environment},
    display::Notification,
    fleet::Fleet,
    monitor::Monitor,
    overview::FleetPresenter,
    power_events::Event,
    protocol::{BatteryError, Command, FoundBattery},
    settings::{Settings, SettingsStore, WindowLayer},
    texts::{Texts, fill},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        UI::{
            Controls::WM_MOUSELEAVE,
            HiDpi::GetDpiForSystem,
            Input::KeyboardAndMouse::{
                ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE, VK_F5,
            },
            WindowsAndMessaging::{
                GetSystemMetrics, KillTimer, PBT_APMPOWERSTATUSCHANGE, PBT_APMRESUMEAUTOMATIC, PostQuitMessage,
                RegisterWindowMessageW, SM_CMONITORS, SetTimer, SetWindowTextW, WA_INACTIVE, WINDOWPOS, WM_ACTIVATE,
                WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ENDSESSION, WM_KEYDOWN,
                WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_POWERBROADCAST, WM_RBUTTONUP,
                WM_SETTINGCHANGE, WM_TIMER, WM_WINDOWPOSCHANGING,
            },
        },
    },
    core::{HSTRING, Result, w},
};

use crate::{
    canvas::{Canvas, Surface},
    card::Card,
    dialogs::{self, Question},
    layer::Layer,
    logs,
    menu::{self, Choice},
    options::RunOptions,
    paths::Paths,
    picture,
    setup::VERSION,
    system,
    tray::Tray,
    view::{SHADOW, Target, View, WIDTH},
    window::{self, Tooltip},
    worker::{Outcome, Task, Workers},
};

const MESSAGE_WORKER: u32 = WM_APP + 1;
const MESSAGE_TRAY: u32 = WM_APP + 2;
const MESSAGE_FOREGROUND: u32 = WM_APP + 3;
/// Posted by a second copy of the program: show the window.
pub const MESSAGE_OPEN: u32 = WM_APP + 4;

const TIMER_POLL: usize = 1;
const TIMER_REDRAW: usize = 2;
const TIMER_FRAME: usize = 3;
const TIMER_LAYER: usize = 4;
const TIMER_TIP: usize = 5;

const REDRAW_INTERVAL_MS: u32 = 20_000;
const FRAME_INTERVAL_MS: u32 = 25;
const TIP_DELAY_MS: u32 = 500;
const WAKE_UP_DELAY: SignedDuration = SignedDuration::from_secs(12);
const MINIMUM_OPACITY: f64 = 0.4;
const SHOT_SCALE: f32 = 2.0;
const EVENTS_IN_REPORT: usize = 40;
const ERRORS_IN_REPORT: usize = 80;

#[derive(Debug, Clone, Copy)]
struct Drag {
    mouse: POINT,
    window: RECT,
}

/// The running widget.
#[derive(Debug)]
pub struct App {
    window: HWND,
    paths: Paths,
    shot: Option<PathBuf>,
    started: DateTime,
    message_taskbar: u32,
    fleet: RefCell<Fleet>,
    diagnostics: RefCell<Diagnostics>,
    /// Not a part of the view, because Windows may call the program back while the tray icon is being changed.
    canvas: Rc<Canvas>,
    view: RefCell<View>,
    surface: RefCell<Option<Surface>>,
    card: RefCell<Card>,
    tray: Tray,
    tooltip: Tooltip,
    layer: Layer,
    workers: RefCell<Workers>,
    drag: Cell<Option<Drag>>,
    is_visible: Cell<bool>,
    is_hiding: Cell<bool>,
    is_modal: Cell<bool>,
    is_tracking_mouse: Cell<bool>,
}

impl App {
    /// Prepares everything. Nothing is visible yet.
    pub fn new(window: HWND, paths: Paths, settings: Settings, options: &RunOptions) -> Result<Self> {
        let now = Now::current();
        let mut store = SettingsStore::load(paths.settings.clone());
        if options.shot.is_some() || options.host.is_some() {
            store.detach();
        }
        store.update(|current| *current = settings);
        let fleet = Fleet::load(store, &paths.folder, now);
        let mut diagnostics = Diagnostics::default();
        if let Some(is_on) = system::has_external_power() {
            diagnostics.external_power_changed(is_on, now.local);
        }

        let uses_animations = options.shot.is_none() && uses_animations(fleet.settings());
        let texts = fleet.settings().language.texts();
        let display = FleetPresenter::new(&fleet, now).window();
        let canvas = Rc::new(Canvas::new()?);
        let view = View::new(Rc::clone(&canvas), display, texts, uses_animations, Instant::now())?;
        Ok(Self {
            window,
            shot: options.shot.clone(),
            started: now.local,
            // SAFETY: the text is a constant.
            message_taskbar: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
            fleet: fleet.into(),
            diagnostics: diagnostics.into(),
            canvas,
            view: view.into(),
            surface: RefCell::default(),
            card: Card::new(&paths).into(),
            tray: Tray::new(window, MESSAGE_TRAY),
            tooltip: Tooltip::new(window)?,
            layer: Layer::new(window, MESSAGE_FOREGROUND, TIMER_LAYER),
            workers: Workers::new(window, MESSAGE_WORKER).into(),
            drag: Cell::default(),
            is_visible: Cell::new(false),
            is_hiding: Cell::new(false),
            is_modal: Cell::new(false),
            is_tracking_mouse: Cell::new(false),
            paths,
        })
    }

    /// Shows the window and starts polling.
    pub fn start(&self, is_updated: bool) {
        if self.shot.is_none() {
            log::info!("Marstek Widget {VERSION} has started");
            self.restore_position();
            self.update();
            self.layer.set(self.fleet.borrow().settings().layer);
            self.show();
            self.start_timer(TIMER_REDRAW, REDRAW_INTERVAL_MS);
            if is_updated {
                let texts = self.texts();
                self.tray.notify(&Notification::info(
                    texts.update_done,
                    fill(texts.update_done_text, &[VERSION]),
                ));
            }
        }
        self.schedule();
    }

    /// Removes what would stay on the screen after the program has ended.
    pub fn stop(&self) {
        if self.shot.is_none() && self.fleet.borrow().settings().show_card {
            self.with_card(Card::remove);
        }
    }

    /// Handles a message of the window. `None` means that Windows has to handle it.
    pub fn on_message(&self, message: u32, wide: WPARAM, long: LPARAM) -> Option<LRESULT> {
        match message {
            MESSAGE_WORKER => self.on_worker(),
            MESSAGE_TRAY => self.on_tray(long.0 as u32),
            MESSAGE_FOREGROUND => self.layer.on_foreground_change(),
            MESSAGE_OPEN => self.open(),
            WM_TIMER => self.on_timer(wide.0),
            WM_WINDOWPOSCHANGING => {
                // SAFETY: Windows passes a valid structure with this message.
                self.layer
                    .on_position_changing(unsafe { &mut *(long.0 as *mut WINDOWPOS) });
            }
            WM_ACTIVATE if (wide.0 & 0xFFFF) as u32 == WA_INACTIVE => {
                self.layer.on_deactivated();
                return None;
            }
            WM_MOUSEMOVE => self.on_mouse_move(long),
            WM_MOUSELEAVE => self.on_mouse_leave(),
            WM_LBUTTONDOWN => self.on_press(),
            WM_LBUTTONUP => self.on_release(),
            WM_LBUTTONDBLCLK => self.on_double_click(),
            WM_CONTEXTMENU => self.open_menu(),
            WM_KEYDOWN if wide.0 == usize::from(VK_F5.0) => self.refresh(),
            WM_KEYDOWN if wide.0 == usize::from(VK_ESCAPE.0) => self.hide(),
            WM_POWERBROADCAST => {
                self.on_power(wide.0 as u32);
                return Some(LRESULT(1));
            }
            WM_DPICHANGED | WM_DISPLAYCHANGE => {
                self.render();
                self.keep_inside();
            }
            WM_SETTINGCHANGE => {
                self.apply_animations();
                return None;
            }
            WM_CLOSE => self.hide(),
            WM_ENDSESSION if wide.0 != 0 => self.stop(),
            _ if message == self.message_taskbar => self.tray.on_taskbar_created(&self.canvas),
            _ => return None,
        }
        Some(LRESULT(0))
    }

    fn on_timer(&self, timer: usize) {
        match timer {
            TIMER_POLL => self.poll(),
            TIMER_REDRAW => self.update(),
            TIMER_FRAME => self.render(),
            TIMER_LAYER => self.layer.check(),
            TIMER_TIP => self.show_tip(),
            _ => {}
        }
    }

    // --- Battery ---

    fn poll(&self) {
        self.stop_timer(TIMER_POLL);
        let jobs = self.fleet.borrow_mut().begin_polls(Now::current());
        let has_started = !jobs.is_empty();
        for (id, job) in jobs {
            self.workers.borrow_mut().send(id, Task::Poll(Box::new(job)));
        }
        self.schedule();
        if has_started {
            self.update();
        }
    }

    fn schedule(&self) {
        let wait = self.fleet.borrow().time_to_next_poll(Now::current());
        match wait {
            Some(wait) => self.start_timer(TIMER_POLL, u32::try_from(wait.as_millis()).unwrap_or(u32::MAX).max(10)),
            None => self.stop_timer(TIMER_POLL),
        }
    }

    fn on_worker(&self) {
        loop {
            let Some(outcome) = self.workers.borrow().next() else {
                return;
            };
            match outcome {
                Outcome::Poll(id, report) => {
                    let events = self.fleet.borrow_mut().finish_poll(id, *report, Now::current());
                    if let Some(path) = &self.shot {
                        // Batteries found by the first poll are polled as well.
                        self.poll();
                        if !self.is_any_busy() {
                            self.save_shot(path);
                            return;
                        }
                        continue;
                    }
                    self.schedule();
                    self.update();
                    self.update_card();
                    for event in &events {
                        self.report(id, event);
                    }
                }
                Outcome::Command(id, command, result) => self.finish_command(id, &command, &result),
                Outcome::Found(batteries) => self.finish_search(&batteries),
            }
        }
    }

    fn finish_command(&self, id: u32, command: &Command, result: &std::result::Result<(), BatteryError>) {
        let now = Now::current();
        self.change(id, |monitor| monitor.finish_command(command, result, now));
        self.schedule();
        self.update();
        let Err(error) = result else {
            log::info!("The battery has accepted a command: {command:?}");
            return;
        };
        log::warn!("A command has failed: {command:?}, {error}");
        let text = if *error == BatteryError::NoReply {
            self.texts().error_command_no_reply.to_owned()
        } else {
            let fleet = self.fleet.borrow();
            FleetPresenter::new(&fleet, now)
                .presenter(fleet.selected())
                .describe_error(error)
        };
        self.modal(|| dialogs::warn(self.window, &text));
    }

    /// Whether the selected battery is being polled.
    fn is_busy(&self) -> bool {
        self.fleet.borrow().selected().state().is_busy
    }

    fn is_any_busy(&self) -> bool {
        self.fleet
            .borrow()
            .monitors()
            .iter()
            .any(|monitor| monitor.state().is_busy)
    }

    fn selected(&self) -> u32 {
        self.fleet.borrow().selected().station().id
    }

    fn change<T>(&self, id: u32, change: impl FnOnce(&mut Monitor) -> T) -> Option<T> {
        self.fleet.borrow_mut().change(id, change)
    }

    fn send(&self, command: Command, question: &str) {
        let id = self.selected();
        if self.is_busy() {
            self.modal(|| dialogs::warn(self.window, self.texts().error_busy));
            return;
        }
        if self.modal(|| dialogs::confirm(Some(self.window), question, false)) != Some(true) {
            return;
        }
        let job = self.change(id, |monitor| monitor.begin_command(command)).flatten();
        match job {
            Some(job) => {
                self.workers.borrow_mut().send(id, Task::Command(job));
                self.schedule();
                self.update();
            }
            None => _ = self.modal(|| dialogs::warn(self.window, self.texts().error_busy)),
        }
    }

    fn refresh(&self) {
        let now = Now::current();
        self.fleet.borrow_mut().change_all(|monitor| monitor.refresh(now));
        self.view.borrow_mut().spin(Instant::now());
        self.schedule();
        self.render();
    }

    fn on_power(&self, event: u32) {
        match event {
            PBT_APMRESUMEAUTOMATIC => {
                log::info!("The computer has woken up");
                let now = Now::current();
                let mut fleet = self.fleet.borrow_mut();
                fleet.change_all(|monitor| monitor.resume_after(WAKE_UP_DELAY, now));
                drop(fleet);
                self.schedule();
            }
            PBT_APMPOWERSTATUSCHANGE => {
                let Some(is_on) = system::has_external_power() else {
                    return;
                };
                let event = self
                    .diagnostics
                    .borrow_mut()
                    .external_power_changed(is_on, Now::current().local);
                // Only for the log: unplugging a laptop is not worth a notification.
                if let Some(event) = event {
                    logs::write_event(&self.paths.events, &self.describe(self.selected(), &event));
                }
            }
            _ => {}
        }
    }

    fn report(&self, id: u32, event: &Event) {
        let notification = self.describe(id, event);
        logs::write_event(&self.paths.events, &notification);
        if self.fleet.borrow().settings().show_notifications {
            self.tray.notify(&notification);
        }
    }

    fn describe(&self, id: u32, event: &Event) -> Notification {
        FleetPresenter::new(&self.fleet.borrow(), Now::current()).describe(id, event)
    }

    // --- Pictures ---

    fn texts(&self) -> &'static Texts {
        self.fleet.borrow().settings().language.texts()
    }

    /// Shows the current state everywhere except for the card.
    fn update(&self) {
        let now = Now::current();
        let (display, tray, summary) = {
            let fleet = self.fleet.borrow();
            let presenter = FleetPresenter::new(&fleet, now);
            (presenter.window(), presenter.tray(), presenter.summary())
        };
        self.tray.show(&self.canvas, &tray);
        if let Some(summary) = summary {
            // Read aloud by screen readers.
            // SAFETY: the text lives until the call returns.
            let _ = unsafe { SetWindowTextW(self.window, &HSTRING::from(summary)) };
        }
        let shown = self.view.borrow_mut().show(display, self.texts(), Instant::now());
        if let Err(error) = shown {
            log::warn!("The new values were not prepared: {error}");
        }
        if window::is_covered(self.window) {
            self.view.borrow_mut().finish_animations();
        }
        self.render();
    }

    fn update_card(&self) {
        // While several batteries are being polled, only the last reply updates the card.
        if !self.fleet.borrow().settings().show_card || self.is_any_busy() {
            return;
        }
        let display = FleetPresenter::new(&self.fleet.borrow(), Now::current()).card();
        if let Some(display) = display {
            self.with_card(|card| card.show(&display, self.texts()));
        }
    }

    /// Windows may handle other messages while it changes the card. The card is left alone then.
    fn with_card(&self, change: impl FnOnce(&mut Card)) {
        if let Ok(mut card) = self.card.try_borrow_mut() {
            change(&mut card);
        }
    }

    /// Draws the window. While something is moving, the next picture follows soon.
    fn render(&self) {
        if !self.is_visible.get() {
            self.stop_timer(TIMER_FRAME);
            return;
        }
        let now = Instant::now();
        let result = self.draw(window::scale(self.window), now).and_then(|has_new_size| {
            let settings = self.fleet.borrow().settings().opacity.clamp(MINIMUM_OPACITY, 1.0) as f32;
            let opacity = settings * self.view.borrow().opacity(now);
            if let Some(surface) = &*self.surface.borrow() {
                window::present(self.window, surface, opacity)?;
            }
            Ok(has_new_size)
        });
        match result {
            Ok(true) => self.keep_inside(),
            Ok(false) => {}
            Err(error) => log::warn!("The window was not drawn: {error}"),
        }
        if self.view.borrow().is_moving(now) {
            self.start_timer(TIMER_FRAME, FRAME_INTERVAL_MS);
        } else {
            self.stop_timer(TIMER_FRAME);
            if self.is_hiding.replace(false) {
                self.is_visible.set(false);
                window::set_visible(self.window, false);
            }
        }
    }

    /// Draws into memory. Returns whether the size has changed.
    fn draw(&self, scale: f32, now: Instant) -> Result<bool> {
        let view = self.view.borrow();
        let (width, height) = ((WIDTH * scale).ceil() as i32, (view.height() * scale).ceil() as i32);
        let mut surface = self.surface.borrow_mut();
        let is_same = surface
            .as_ref()
            .is_some_and(|surface| (surface.width, surface.height) == (width, height));
        if !is_same {
            *surface = Some(Surface::new(width, height)?);
        }
        if let Some(surface) = &*surface {
            self.canvas
                .draw(surface, scale, |painter| view.paint(painter, now, Now::current().local))?;
        }
        Ok(!is_same)
    }

    fn save_shot(&self, path: &std::path::Path) {
        let now = Now::current();
        let display = FleetPresenter::new(&self.fleet.borrow(), now).window();
        let shown = self.view.borrow_mut().show(display, self.texts(), Instant::now());
        let result = shown
            .and_then(|()| self.draw(SHOT_SCALE, Instant::now()))
            .and_then(|_| {
                let surface = self.surface.borrow();
                surface.as_ref().map_or(Ok(()), |surface| picture::save(surface, path))
            });
        if let Err(error) = result {
            log::error!("The picture was not saved: {error}");
        }
        quit();
    }

    fn apply_animations(&self) {
        let is_on = uses_animations(self.fleet.borrow().settings());
        self.view.borrow_mut().set_animations(is_on);
    }

    // --- Window ---

    fn show(&self) {
        self.is_hiding.set(false);
        self.view.borrow_mut().appear(Instant::now());
        let was_visible = self.is_visible.replace(true);
        self.render();
        if !was_visible {
            window::set_visible(self.window, true);
        }
    }

    fn hide(&self) {
        self.tooltip.hide();
        self.is_hiding.set(true);
        self.view.borrow_mut().disappear(Instant::now());
        self.render();
    }

    fn open(&self) {
        if !self.is_visible.get() || self.is_hiding.get() {
            self.show();
        }
        self.layer.raise();
        self.update_card();
    }

    fn restore_position(&self) {
        // Positions are saved in units of 1/96 inch, as in the first versions of the widget.
        // SAFETY: no arguments.
        let scale = f64::from(unsafe { GetDpiForSystem() }) / 96.0;
        let (left, top) = {
            let fleet = self.fleet.borrow();
            let settings = fleet.settings();
            (
                (settings.left * scale).round() as i32,
                (settings.top * scale).round() as i32,
            )
        };
        let is_saved = left >= 0 || top >= 0; // a new installation has -1
        let (width, height) = self.size();
        let visible = RECT {
            left: left + 50,
            top: top + 20,
            right: left + width - 50,
            bottom: top + 60,
        };
        let (x, y) = if is_saved && system::is_on_screen(&visible) {
            (left, top)
        } else {
            let screen = system::work_area(POINT::default());
            (screen.right - width, screen.bottom - height)
        };
        window::move_to(self.window, x, y);
    }

    fn save_position(&self) {
        // SAFETY: no arguments.
        let scale = f64::from(unsafe { GetDpiForSystem() }) / 96.0;
        let area = window::area(self.window);
        self.fleet.borrow_mut().update(|settings| {
            settings.left = f64::from(area.left) / scale;
            settings.top = f64::from(area.top) / scale;
        });
    }

    fn size(&self) -> (i32, i32) {
        let scale = window::scale(self.window);
        (
            (WIDTH * scale).ceil() as i32,
            (self.view.borrow().height() * scale).ceil() as i32,
        )
    }

    /// Moves the card back onto the screen after it has grown. With several screens it may stay between them.
    fn keep_inside(&self) {
        // SAFETY: the argument is a constant.
        if unsafe { GetSystemMetrics(SM_CMONITORS) } > 1 || self.drag.get().is_some() {
            return;
        }
        let area = window::area(self.window);
        let (width, height) = self.size();
        let screen = system::work_area(POINT {
            x: area.left,
            y: area.top,
        });
        let [left, top, right, bottom] = SHADOW.map(|margin| (margin * window::scale(self.window)) as i32);
        let x = area.left.min(screen.right - width + right).max(screen.left - left);
        let y = area.top.min(screen.bottom - height + bottom).max(screen.top - top);
        if (x, y) != (area.left, area.top) {
            window::move_to(self.window, x, y);
        }
    }

    // --- Mouse ---

    fn on_mouse_move(&self, long: LPARAM) {
        if let Some(drag) = self.drag.get() {
            let mouse = system::cursor();
            let (x, y) = (
                drag.window.left + mouse.x - drag.mouse.x,
                drag.window.top + mouse.y - drag.mouse.y,
            );
            window::move_to(self.window, x, y);
            return;
        }
        if !self.is_tracking_mouse.replace(true) {
            let mut request = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.window,
                ..Default::default()
            };
            // SAFETY: the structure lives until the call returns.
            let _ = unsafe { TrackMouseEvent(&raw mut request) };
        }
        let scale = window::scale(self.window);
        // The coordinates are signed 16-bit numbers.
        let x = f32::from((long.0 & 0xFFFF) as i16) / scale;
        let y = f32::from(((long.0 >> 16) & 0xFFFF) as i16) / scale;
        self.move_mouse(Some((x, y)));
    }

    fn on_mouse_leave(&self) {
        self.is_tracking_mouse.set(false);
        self.move_mouse(None);
    }

    fn move_mouse(&self, position: Option<(f32, f32)>) {
        let (target, is_over_chart) = {
            let mut view = self.view.borrow_mut();
            let target = view.move_mouse(position, Instant::now());
            (target, view.is_over_chart())
        };
        if let Some(target) = target {
            self.tooltip.hide();
            match target {
                Some(_) => self.start_timer(TIMER_TIP, TIP_DELAY_MS),
                None => self.stop_timer(TIMER_TIP),
            }
        }
        if target.is_some() || is_over_chart {
            self.render();
        }
    }

    fn show_tip(&self) {
        self.stop_timer(TIMER_TIP);
        if self.is_modal.get() || self.drag.get().is_some() {
            return;
        }
        let view = self.view.borrow();
        if let Some(tip) = view.hovered().and_then(|target| view.tip(target))
            && let Err(error) = self.tooltip.show(&self.canvas, &tip, window::scale(self.window))
        {
            log::warn!("The tooltip was not shown: {error}");
        }
    }

    fn on_press(&self) {
        self.tooltip.hide();
        self.stop_timer(TIMER_TIP);
        // SAFETY: the window belongs to this thread.
        unsafe { SetCapture(self.window) };
        let is_button = self.view.borrow_mut().press(Instant::now());
        if !is_button {
            self.drag.set(Some(Drag {
                mouse: system::cursor(),
                window: window::area(self.window),
            }));
        }
        self.render();
    }

    fn on_release(&self) {
        // SAFETY: no arguments.
        let _ = unsafe { ReleaseCapture() };
        if let Some(drag) = self.drag.take()
            && drag.window != window::area(self.window)
        {
            self.keep_inside();
            self.save_position();
        }
        let clicked = self.view.borrow_mut().release(Instant::now());
        self.render();
        match clicked {
            Some(Target::Refresh) => self.refresh(),
            Some(Target::Menu) => self.open_menu(),
            Some(Target::Hide) => self.hide(),
            Some(Target::Station(id)) => self.select(id),
            _ => {}
        }
    }

    fn on_double_click(&self) {
        if self.view.borrow_mut().press(Instant::now()) {
            self.render(); // the second of two quick clicks on a button
        } else {
            self.toggle(|settings| settings.is_compact = !settings.is_compact);
        }
    }

    fn on_tray(&self, message: u32) {
        match message {
            WM_LBUTTONUP => {
                let is_on_desktop = self.fleet.borrow().settings().layer == WindowLayer::default();
                if self.is_visible.get() && !self.is_hiding.get() && !is_on_desktop {
                    self.hide();
                } else {
                    self.open();
                }
            }
            WM_RBUTTONUP => {
                self.open();
                self.open_menu();
            }
            _ => {}
        }
    }

    // --- Menu ---

    /// Runs something with its own message loop. Returns `None` if there is one already.
    fn modal<T>(&self, show: impl FnOnce() -> T) -> Option<T> {
        if self.is_modal.replace(true) {
            return None;
        }
        self.tooltip.hide();
        self.layer.begin_modal();
        let result = show();
        self.layer.end_modal();
        self.is_modal.set(false);
        Some(result)
    }

    fn open_menu(&self) {
        let is_animated = uses_animations(self.fleet.borrow().settings());
        let menu = match menu::prepare(&self.fleet.borrow(), &self.paths, is_animated) {
            Ok(menu) => menu,
            Err(error) => {
                log::warn!("The menu was not created: {error}");
                return;
            }
        };
        let choice = self
            .modal(|| menu::choose(self.window, system::cursor(), menu))
            .flatten();
        if let Some(choice) = choice {
            self.on_choice(choice);
        }
    }

    fn on_choice(&self, choice: Choice) {
        match choice {
            Choice::Refresh => self.refresh(),
            Choice::Copy => self.copy_status(),
            Choice::OpenHistory => {
                let path = self.paths.history(self.fleet.borrow().selected().station());
                system::open(&path);
            }
            Choice::OpenEvents => system::open(&self.paths.events),
            Choice::OpenErrors => system::open(&self.paths.errors),
            Choice::CreateReport => self.create_report(),
            Choice::Send(command, question) => self.send(command, &question),
            Choice::Reserve(percent) => {
                self.change(self.selected(), |monitor| {
                    monitor.station_mut().reserve_percent = percent;
                });
                self.update();
            }
            Choice::Interval(seconds) => {
                let now = Now::current();
                self.toggle(|settings| settings.poll_interval_seconds = seconds);
                self.fleet
                    .borrow_mut()
                    .change_all(|monitor| monitor.set_interval(seconds, now));
                self.schedule();
                self.update();
            }
            Choice::Pause => {
                self.fleet.borrow_mut().change_all(Monitor::pause);
                self.schedule();
                self.update();
            }
            Choice::Select(id) => self.select(id),
            Choice::AddBattery => self.add_battery(),
            Choice::Rename => self.rename(),
            Choice::Remove => self.remove(),
            Choice::Address => self.change_address(),
            Choice::Notifications => {
                self.toggle(|settings| settings.show_notifications = !settings.show_notifications);
            }
            Choice::Card => {
                self.toggle(|settings| settings.show_card = !settings.show_card);
                self.renew_card();
            }
            Choice::Layer(layer) => {
                self.toggle(|settings| settings.layer = layer);
                self.layer.set(layer);
            }
            Choice::Solar => {
                self.change(self.selected(), |monitor| {
                    monitor.station_mut().show_solar = Some(!monitor.shows_solar());
                });
                self.update();
                self.update_card();
            }
            Choice::Compact => self.toggle(|settings| settings.is_compact = !settings.is_compact),
            Choice::Animations => {
                self.toggle(|settings| settings.use_animations = Some(!uses_animations(settings)));
                self.apply_animations();
            }
            Choice::Opacity(percent) => self.toggle(|settings| settings.opacity = f64::from(percent) / 100.0),
            Choice::Language(language) => {
                self.toggle(|settings| settings.language = language);
                self.renew_card(); // the text of its button cannot be changed in place
            }
            Choice::StartWithWindows => toggle_start_with_windows(),
            Choice::Exit => quit(),
        }
    }

    /// Changes a setting and shows the result.
    fn toggle(&self, change: impl FnOnce(&mut Settings)) {
        self.fleet.borrow_mut().update(change);
        self.update();
    }

    fn renew_card(&self) {
        self.with_card(Card::remove);
        self.update_card();
    }

    fn copy_status(&self) {
        let summary = FleetPresenter::new(&self.fleet.borrow(), Now::current()).summary();
        if let Some(Err(error)) = summary.map(|summary| system::copy(self.window, &summary)) {
            log::warn!("The clipboard is used by another program: {error}");
        }
    }

    fn select(&self, id: u32) {
        self.fleet.borrow_mut().select(id);
        self.update();
    }

    /// Looks for new batteries first. If there are none, the user can enter an address.
    fn add_battery(&self) {
        let search = self.fleet.borrow().search_for_new();
        self.workers.borrow().search(search);
        self.tray.notify(&Notification::info(self.texts().add_searching, ""));
    }

    fn finish_search(&self, batteries: &[FoundBattery]) {
        let now = Now::current();
        let texts = self.texts();
        let added = self.fleet.borrow_mut().add(batteries, now);
        let id = if let Some(first) = added.first() {
            let count = added.len().to_string();
            self.tray
                .notify(&Notification::info(fill(texts.add_done, &[&count]), ""));
            *first
        } else {
            let question = Question {
                title: texts.address_title,
                text: texts.add_text,
                value: "",
                button: texts.save,
                address_error: Some(texts.address_invalid),
            };
            let answer = self.modal(|| dialogs::ask(self.window, question)).flatten();
            let Some(host) = answer.filter(|host| !host.is_empty()) else {
                return;
            };
            self.fleet.borrow_mut().add_address(&host, now)
        };
        self.schedule();
        self.select(id);
    }

    fn rename(&self) {
        let texts = self.texts();
        let (id, name, title) = {
            let fleet = self.fleet.borrow();
            let monitor = fleet.selected();
            (
                monitor.station().id,
                monitor.station().name.clone(),
                monitor.model().title(),
            )
        };
        let question = Question {
            title: texts.name_title,
            text: &fill(texts.name_text, &[&title]),
            value: &name,
            button: texts.save,
            address_error: None,
        };
        if let Some(name) = self.modal(|| dialogs::ask(self.window, question)).flatten() {
            self.change(id, |monitor| monitor.station_mut().name = name);
            self.update();
        }
    }

    fn remove(&self) {
        let texts = self.texts();
        let (id, name) = {
            let fleet = self.fleet.borrow();
            (fleet.selected().station().id, fleet.name(fleet.selected()))
        };
        let question = fill(texts.menu_remove_confirm, &[&name]);
        if self.modal(|| dialogs::confirm(Some(self.window), &question, false)) == Some(true) {
            self.fleet.borrow_mut().remove(id, Now::current());
            self.workers.borrow_mut().stop(id);
            self.schedule();
            self.update();
            self.update_card();
        }
    }

    fn change_address(&self) {
        let id = self.selected();
        let address = self.fleet.borrow().selected().station().host.clone();
        let texts = self.texts();
        let question = Question {
            title: texts.address_title,
            text: texts.address_text,
            value: &address,
            button: texts.save,
            address_error: Some(texts.address_invalid),
        };
        let Some(address) = self.modal(|| dialogs::ask(self.window, question)).flatten() else {
            return;
        };
        let is_busy = self
            .fleet
            .borrow()
            .get(id)
            .is_some_and(|monitor| monitor.state().is_busy);
        if is_busy {
            self.modal(|| dialogs::warn(self.window, texts.error_busy));
            return;
        }
        let now = Now::current();
        self.change(id, |monitor| monitor.change_address(&address, now));
        self.schedule();
        self.update();
    }

    fn create_report(&self) {
        let environment = Environment {
            version: VERSION,
            windows: &system::windows_version(),
            started: self.started,
            now: Now::current().local,
            events: &logs::last_lines(&self.paths.events, EVENTS_IN_REPORT),
            errors: &logs::last_lines(&self.paths.errors, ERRORS_IN_REPORT),
        };
        let report = self.diagnostics.borrow().report(&self.fleet.borrow(), environment);
        match fs::write(&self.paths.report, report) {
            Ok(()) => system::open(&self.paths.report),
            Err(error) => log::warn!("The report was not saved: {error}"),
        }
    }

    // --- Timers ---

    fn start_timer(&self, timer: usize, milliseconds: u32) {
        // SAFETY: the window belongs to this thread.
        unsafe { SetTimer(Some(self.window), timer, milliseconds, None) };
    }

    fn stop_timer(&self, timer: usize) {
        // SAFETY: the window belongs to this thread. The timer may be stopped already.
        let _ = unsafe { KillTimer(Some(self.window), timer) };
    }
}

fn uses_animations(settings: &Settings) -> bool {
    settings.use_animations.unwrap_or_else(system::uses_animations)
}

fn toggle_start_with_windows() {
    let executable = std::env::current_exe().ok().filter(|_| !system::starts_with_windows());
    if let Err(error) = system::set_start_with_windows(executable.as_deref()) {
        log::warn!("Start with Windows was not changed: {error}");
    }
}

fn quit() {
    // SAFETY: the message loop of this thread ends.
    unsafe { PostQuitMessage(0) };
}
