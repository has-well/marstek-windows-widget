//! What the interface shows, as ready texts and colors.

use jiff::{SignedDuration, civil::DateTime, tz::TimeZone};

use crate::{
    analysis::{
        CHARGE_EFFICIENCY, ChargeCheck, GridPeriod, average_battery_output, time_to_full, time_to_reserve, usable_wh,
    },
    battery::Mode,
    clock::{Now, elapsed},
    format::{number, percent, signed_percent, time},
    monitor::Monitor,
    power_events::Event,
    protocol::BatteryError,
    reading::{NOISE_WATTS, PowerSource, Reading},
    settings::{Settings, Station},
    texts::{Texts, fill},
};

/// Shown instead of a value that is not known.
pub const NO_VALUE: &str = "–";

const SEPARATOR: &str = " · ";
const AVERAGE_WINDOW: SignedDuration = SignedDuration::from_mins(20);
const CHART_WINDOW: SignedDuration = SignedDuration::from_hours(12);
const EXAMPLE_LOADS: [u32; 5] = [30, 60, 100, 150, 300];

/// How good or bad something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Severity {
    /// Neither good nor bad.
    #[default]
    Neutral,
    /// Good.
    Good,
    /// Needs attention.
    Warning,
    /// Needs action.
    Critical,
}

/// Direction of the energy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Flow {
    /// The battery is idle.
    #[default]
    None,
    /// Into the battery.
    Charging,
    /// Out of the battery.
    Discharging,
}

/// Icon next to a status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(missing_docs, reason = "the names say it all")]
pub enum StatusIcon {
    Updating,
    Ok,
    Warning,
    Battery,
    Sun,
    Info,
}

/// A status line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// Text.
    pub text: String,
    /// Icon.
    pub icon: StatusIcon,
    /// Color.
    pub severity: Severity,
}

impl Status {
    fn new(text: impl Into<String>, icon: StatusIcon, severity: Severity) -> Self {
        Self {
            text: text.into(),
            icon,
            severity,
        }
    }
}

/// One point of a chart.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartPoint {
    /// Local time.
    pub time: DateTime,
    /// Value.
    pub value: f64,
}

/// Values of all batteries together and a small card for each of them.
#[derive(Debug, Clone, PartialEq)]
pub struct Overview {
    /// Average charge.
    pub charge_percent: f64,
    /// Color of the worst charge.
    pub severity: Severity,
    /// Stored energy.
    pub energy: String,
    /// Power of all loads.
    pub load: String,
    /// Explanation.
    pub tip: String,
    /// The batteries.
    pub cards: Vec<StationCard>,
}

/// One battery in the overview.
#[derive(Debug, Clone, PartialEq)]
pub struct StationCard {
    /// Number of the battery.
    pub id: u32,
    /// Name.
    pub name: String,
    /// State of charge. `None` until the first reading.
    pub charge_percent: Option<f64>,
    /// Color of the state of charge.
    pub severity: Severity,
    /// Power of the load.
    pub load: String,
    /// Main status.
    pub status: Status,
    /// The values are out of date.
    pub is_stale: bool,
    /// The details of this battery are shown.
    pub is_selected: bool,
}

/// Content of the main window.
#[derive(Debug, Clone, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent parts of the window are shown or hidden"
)]
pub struct WidgetDisplay {
    /// Number of the battery whose details are shown.
    pub station_id: u32,
    /// Headline of the window.
    pub title: String,
    /// All batteries together, if there are several.
    pub overview: Option<Overview>,
    /// Main status.
    pub status: Status,
    /// The values are out of date.
    pub is_stale: bool,
    /// Compact view.
    pub is_compact: bool,
    /// Solar tile.
    pub shows_solar: bool,
    /// Time of the reading.
    pub reading_time: Option<DateTime>,
    /// Direction of the energy.
    pub flow: Flow,
    /// State of charge.
    pub charge_percent: f64,
    /// Color of the state of charge.
    pub charge_severity: Severity,
    /// Mark on the ring.
    pub reserve_percent: u8,
    /// Stored energy.
    pub energy: String,
    /// Power of the load.
    pub load: String,
    /// Direction of the grid power.
    pub grid_label: &'static str,
    /// Power of the grid.
    pub grid: String,
    /// Power of the solar panels.
    pub solar: String,
    /// How long the charge lasts.
    pub time_left: String,
    /// Details to it.
    pub time_detail: String,
    /// Tooltip with examples.
    pub time_tip: String,
    /// Charge over time.
    pub charge_points: Vec<ChartPoint>,
    /// Load over time.
    pub load_points: Vec<ChartPoint>,
    /// Latest period on grid power with a tooltip.
    pub period: Option<(String, String)>,
    /// Check of the percentage with a tooltip.
    pub check: Option<(Status, String)>,
    /// Last line.
    pub footer: String,
    /// Tooltip of the last line.
    pub footer_tip: String,
}

/// Content of the card in the notification center.
#[derive(Debug, Clone, PartialEq)]
pub struct CardDisplay {
    /// Headline.
    pub title: String,
    /// Load and grid.
    pub line: String,
    /// Text above the bar.
    pub progress_title: String,
    /// Charge from 0 to 1.
    pub progress: f64,
    /// Text at the end of the bar.
    pub progress_text: String,
    /// Text below the bar.
    pub status: String,
}

/// Color of the tray icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayColor {
    /// No data.
    Gray,
    /// On the grid.
    Blue,
    /// On the battery.
    Amber,
    /// Almost empty.
    Red,
}

/// Content of the tray icon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayDisplay {
    /// Text of the icon.
    pub text: String,
    /// Color of the icon.
    pub color: TrayColor,
    /// Tooltip.
    pub tip: String,
}

/// A notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    /// Headline.
    pub title: String,
    /// Details, may be empty.
    pub text: String,
    /// Shown with a warning icon.
    pub is_warning: bool,
}

impl Notification {
    /// Creates an ordinary notification.
    pub fn info(title: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            text: text.into(),
            is_warning: false,
        }
    }

    fn warning(title: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            is_warning: true,
            ..Self::info(title, text)
        }
    }
}

struct TimeText {
    main: String,
    detail: String,
}

/// Turns the state of the monitor into texts.
#[derive(Debug, Clone, Copy)]
pub struct Presenter<'a> {
    monitor: &'a Monitor,
    settings: &'a Settings,
    texts: &'static Texts,
    now: Now,
}

impl<'a> Presenter<'a> {
    /// Creates a presenter for this moment.
    pub fn new(monitor: &'a Monitor, settings: &'a Settings, now: Now) -> Self {
        Self {
            monitor,
            settings,
            texts: settings.language.texts(),
            now,
        }
    }

    /// Content of the main window.
    pub fn window(&self) -> WidgetDisplay {
        let texts = self.texts;
        let state = self.monitor.state();
        let recent = self.recent_readings();
        let points = |value: fn(&Reading) -> f64| {
            recent
                .iter()
                .map(|reading| ChartPoint {
                    time: reading.time,
                    value: value(reading),
                })
                .collect()
        };
        let empty = WidgetDisplay {
            station_id: self.station().id,
            title: if self.station().name.is_empty() {
                self.monitor.model().title()
            } else {
                self.station().name.clone()
            },
            overview: None,
            status: self.status(),
            is_stale: self.monitor.is_stale(self.now),
            is_compact: self.settings.is_compact,
            shows_solar: self.monitor.shows_solar(),
            reading_time: None,
            flow: Flow::None,
            charge_percent: 0.0,
            charge_severity: Severity::Neutral,
            reserve_percent: self.station().reserve_percent,
            energy: String::new(),
            load: NO_VALUE.to_owned(),
            grid_label: texts.from_grid_label,
            grid: NO_VALUE.to_owned(),
            solar: NO_VALUE.to_owned(),
            time_left: String::new(),
            time_detail: String::new(),
            time_tip: String::new(),
            charge_points: points(|reading| reading.charge_percent),
            load_points: points(|reading| reading.load_watts),
            period: None,
            check: None,
            footer: self.footer(),
            footer_tip: self.footer_tip(),
        };
        let Some(reading) = &state.reading else { return empty };

        let time = self.time_text(reading);
        WidgetDisplay {
            reading_time: Some(reading.time),
            flow: match reading {
                r if r.is_charging() => Flow::Charging,
                r if r.is_discharging() => Flow::Discharging,
                _ => Flow::None,
            },
            charge_percent: reading.charge_percent,
            charge_severity: self.charge_severity(reading),
            energy: texts.watt_hours(reading.stored_wh()),
            load: texts.watts(reading.load_watts),
            grid_label: if reading.is_exporting() {
                texts.to_grid_label
            } else {
                texts.from_grid_label
            },
            grid: texts.watts(reading.grid_watts.abs()),
            solar: texts.watts(reading.solar_watts),
            time_left: time.main,
            time_detail: time.detail,
            time_tip: self.time_tip(reading),
            period: self.period(reading),
            check: (!self.settings.is_compact).then(|| self.check(reading)),
            ..empty
        }
    }

    /// Content of the card in the notification center.
    pub fn card(&self) -> Option<CardDisplay> {
        let texts = self.texts;
        let reading = self.monitor.state().reading.as_ref()?;
        let time_text = self.time_text(reading);
        let template = if reading.is_exporting() {
            texts.card_load_to_grid
        } else {
            texts.card_load_from_grid
        };
        let mut line = fill(
            template,
            &[&texts.watts(reading.load_watts), &texts.watts(reading.grid_watts.abs())],
        );
        if reading.solar_watts > 0.0 && self.monitor.shows_solar() {
            line += &fill(texts.card_solar, &[&texts.watts(reading.solar_watts)]);
        }

        let mut status = Vec::new();
        status.extend(self.monitor.state().mode.as_ref().map(Mode::to_string));
        if let Some(period) = GridPeriod::find_latest(self.readings()).filter(|period| period.is_active) {
            status.push(fill(
                texts.since,
                &[&signed_percent(period.charged_percent()), &self.start_text(&period)],
            ));
        }
        status.push(fill(texts.card_as_of, &[&time(reading.time)]));
        Some(CardDisplay {
            title: [percent(reading.charge_percent), self.status().text].join(SEPARATOR),
            line,
            progress_title: if time_text.detail.is_empty() {
                time_text.main
            } else {
                format!("{}, {}", time_text.main, time_text.detail)
            },
            progress: reading.charge_percent / 100.0,
            progress_text: texts.watt_hours(reading.stored_wh()),
            status: status.join(SEPARATOR),
        })
    }

    /// Content of the tray icon.
    pub fn tray(&self) -> TrayDisplay {
        let status = self.status().text;
        let Some(reading) = &self.monitor.state().reading else {
            return TrayDisplay {
                text: "?".to_owned(),
                color: TrayColor::Gray,
                tip: status,
            };
        };
        let is_critical = reading.charge_percent <= f64::from(self.station().critical_percent);
        let color = if self.monitor.is_stale(self.now) {
            TrayColor::Gray
        } else if reading.is_discharging() && is_critical {
            TrayColor::Red
        } else if reading.power_source() == PowerSource::Battery {
            TrayColor::Amber
        } else {
            TrayColor::Blue
        };
        let charge = number(reading.charge_percent);
        let load = self.texts.watts(reading.load_watts);
        let tip = fill(
            self.texts.tray_tip,
            &[&charge, &status, &load, &self.time_text(reading).main],
        );
        TrayDisplay {
            text: if reading.is_full() { "OK".to_owned() } else { charge },
            color,
            tip,
        }
    }

    /// One line for the clipboard.
    pub fn summary(&self) -> Option<String> {
        let reading = self.monitor.state().reading.as_ref()?;
        let time_text = self.time_text(reading);
        let mut summary = fill(
            self.texts.status_summary,
            &[
                &number(reading.charge_percent),
                &time(reading.time),
                &self.status().text,
                &self.texts.watts(reading.load_watts),
                &time_text.main,
                &time_text.detail,
            ],
        );
        if let Some((period, _)) = self.period(reading) {
            summary.push(' ');
            summary.push_str(&period);
            summary.push('.');
        }
        Some(summary)
    }

    /// Text of a notification about an event.
    pub fn describe(&self, event: &Event) -> Notification {
        let texts = self.texts;
        let charge = |template, charge: f64| fill(template, &[&number(charge)]);
        let on_battery = |charge: f64| fill(texts.event_outage_text, &[&number(charge), &self.time_left()]);
        let low = || fill(texts.event_low_text, &[&self.time_left()]);
        match event {
            Event::FirmwareUpdated(old, new) => Notification::info(
                fill(texts.event_firmware, &[&old.to_string(), &new.to_string()]),
                if new.has_full_api() {
                    texts.event_firmware_text
                } else {
                    ""
                },
            ),
            Event::ModeChanged(old, new) => {
                let title = fill(texts.event_mode, &[old.as_str(), new.as_str()]);
                if *old == Mode::Ups {
                    Notification::warning(title, texts.event_mode_text)
                } else {
                    Notification::info(title, "")
                }
            }
            Event::ChargeJumped(old, new) => Notification::warning(
                fill(texts.event_jump, &[&number(*old), &number(*new)]),
                texts.event_jump_text,
            ),
            Event::OutageStarted(value) => Notification::warning(texts.event_outage, on_battery(*value)),
            Event::GridRestored(value) => {
                Notification::info(texts.event_grid_back, charge(texts.event_grid_back_text, *value))
            }
            Event::ChargeLow(value) => Notification::warning(charge(texts.event_low, *value), low()),
            Event::ChargeCritical(value) => Notification::warning(charge(texts.event_critical, *value), low()),
            Event::ComputerPowerLost => {
                let state = self.monitor.state();
                let charge = state
                    .reading
                    .as_ref()
                    .map_or("?".to_owned(), |reading| number(reading.charge_percent));
                let mode = state.mode.as_ref().map_or(texts.unknown, Mode::as_str);
                Notification::warning(
                    texts.event_computer_power_lost,
                    fill(texts.event_computer_power_lost_text, &[&charge, mode]),
                )
            }
            Event::ComputerPowerRestored(seconds) => {
                let duration = texts.short_duration(SignedDuration::from_secs(*seconds));
                Notification::info(fill(texts.event_computer_power_back, &[&duration]), "")
            }
        }
    }

    /// Text of an error.
    pub fn describe_error(&self, error: &BatteryError) -> String {
        let texts = self.texts;
        match error {
            BatteryError::Rejected(message) if !message.is_empty() => message,
            BatteryError::Rejected(_) => texts.error_rejected,
            BatteryError::NoReply => texts.error_no_reply,
            BatteryError::UnreadableRequest => texts.error_unreadable_request,
            BatteryError::InvalidAddress => texts.error_invalid_address,
            BatteryError::NotFound => texts.error_not_found,
            BatteryError::DifferentBattery => texts.error_different_battery,
            BatteryError::MissingCharge => texts.error_missing_charge,
        }
        .to_owned()
    }

    fn station(&self) -> &'a Station {
        self.monitor.station()
    }

    fn readings(&self) -> &'a [Reading] {
        self.monitor.history().readings()
    }

    fn recent_readings(&self) -> &'a [Reading] {
        let readings = self.readings();
        let first = readings.partition_point(|reading| elapsed(reading.time, self.now.local) > CHART_WINDOW);
        &readings[first..]
    }

    /// Small card for the overview.
    pub(crate) fn station_card(&self, name: String, is_selected: bool) -> StationCard {
        let reading = self.monitor.state().reading.as_ref();
        StationCard {
            id: self.station().id,
            name,
            charge_percent: reading.map(|reading| reading.charge_percent),
            severity: reading.map_or(Severity::Neutral, |reading| self.charge_severity(reading)),
            load: reading.map_or(NO_VALUE.to_owned(), |reading| self.texts.watts(reading.load_watts)),
            status: self.status(),
            is_stale: self.monitor.is_stale(self.now),
            is_selected,
        }
    }

    fn status(&self) -> Status {
        let texts = self.texts;
        let state = self.monitor.state();
        let error = state.error.as_ref().map(|error| self.describe_error(error));
        let Some(reading) = &state.reading else {
            let text = error.unwrap_or_else(|| texts.state_connecting.to_owned());
            return Status::new(text, StatusIcon::Updating, Severity::Neutral);
        };
        if self.monitor.is_stale(self.now) {
            let text = error.unwrap_or_else(|| texts.state_stale.to_owned());
            return Status::new(text, StatusIcon::Warning, Severity::Warning);
        }

        let with_since = |text: &str| match self.monitor.power_source_since() {
            Some(since) => fill(texts.since, &[text, &time(since)]),
            None => text.to_owned(),
        };
        let is_empty = reading.charge_percent <= f64::from(self.station().reserve_percent);
        match reading.power_source() {
            PowerSource::Grid => {
                let text = if reading.is_charging() {
                    texts.state_charging
                } else {
                    texts.state_grid
                };
                Status::new(with_since(text), StatusIcon::Ok, Severity::Good)
            }
            PowerSource::Battery => {
                Status::new(with_since(texts.state_battery), StatusIcon::Battery, Severity::Warning)
            }
            PowerSource::Solar => Status::new(texts.state_solar, StatusIcon::Sun, Severity::Good),
            PowerSource::Unknown if reading.is_charging() => {
                Status::new(texts.state_charging, StatusIcon::Updating, Severity::Neutral)
            }
            PowerSource::Unknown if is_empty => Status::new(texts.state_empty, StatusIcon::Warning, Severity::Critical),
            PowerSource::Unknown => {
                let text = if reading.is_discharging() {
                    texts.state_exporting
                } else {
                    texts.state_idle
                };
                Status::new(text, StatusIcon::Updating, Severity::Neutral)
            }
        }
    }

    fn charge_severity(&self, reading: &Reading) -> Severity {
        if reading.is_charging() {
            Severity::Neutral
        } else if reading.charge_percent <= f64::from(self.station().critical_percent) {
            Severity::Critical
        } else if reading.charge_percent <= f64::from(self.station().low_percent) {
            Severity::Warning
        } else {
            Severity::Neutral
        }
    }

    fn time_text(&self, reading: &Reading) -> TimeText {
        let texts = self.texts;
        let reserve = self.station().reserve_percent;
        let reserve_text = reserve.to_string();
        let output = average_battery_output(self.readings(), AVERAGE_WINDOW);
        if output > NOISE_WATTS
            && let Some(left) = time_to_reserve(reading, reserve, output)
        {
            let detail = if left < SignedDuration::from_hours(24) {
                fill(texts.time_until, &[&time(reading.time.saturating_add(left))])
            } else {
                fill(texts.time_to_reserve, &[&reserve_text])
            };
            return TimeText {
                main: texts.approximate_duration(left),
                detail,
            };
        }
        if output < -NOISE_WATTS
            && reading.charge_percent < 100.0
            && let Some(until_full) = time_to_full(reading, -output)
        {
            let detail = fill(texts.time_to_full, &[&texts.watts(-output)]);
            return TimeText {
                main: texts.approximate_duration(until_full),
                detail,
            };
        }
        if reading.charge_percent <= f64::from(reserve) && !reading.is_on_grid() {
            let detail = fill(texts.time_below_reserve, &[&reserve_text]);
            return TimeText {
                main: texts.time_waiting_to_charge.to_owned(),
                detail,
            };
        }
        let main = if reading.is_full() {
            texts.time_fully_charged
        } else {
            texts.time_standby
        };
        TimeText {
            main: main.to_owned(),
            detail: texts.time_unused.to_owned(),
        }
    }

    fn time_tip(&self, reading: &Reading) -> String {
        let texts = self.texts;
        let reserve = self.station().reserve_percent;
        if reading.charge_percent <= f64::from(reserve) {
            return fill(texts.time_tip_below_reserve, &[&reserve.to_string()]);
        }
        let usable = texts.watt_hours(usable_wh(reading, reserve));
        EXAMPLE_LOADS.iter().map(|load| f64::from(*load)).fold(
            fill(texts.time_tip_usable, &[&reserve.to_string(), &usable]),
            |tip, load| {
                let duration = time_to_reserve(reading, reserve, load).unwrap_or_default();
                format!("{tip}\n{}: {}", texts.watts(load), texts.duration(duration))
            },
        )
    }

    fn time_left(&self) -> String {
        let Some(reading) = &self.monitor.state().reading else {
            return self.texts.left_unknown.to_owned();
        };
        let reserve = self.station().reserve_percent;
        if reading.charge_percent <= f64::from(reserve) {
            return fill(self.texts.time_below_reserve, &[&reserve.to_string()]);
        }
        let output = average_battery_output(self.readings(), AVERAGE_WINDOW);
        self.texts.time_left(time_to_reserve(reading, reserve, output))
    }

    fn period(&self, reading: &Reading) -> Option<(String, String)> {
        let texts = self.texts;
        let period = GridPeriod::find_latest(self.readings())?;
        let start = self.start_text(&period);
        let change = signed_percent(period.charged_percent());
        let energy = texts.watt_hours(period.battery_wh);
        let text = if period.is_active {
            fill(texts.period_active, &[&start, &change, &energy])
        } else {
            fill(texts.period_last, &[&start, &time(period.end), &change, &energy])
        };

        let expected_percent = if reading.capacity_wh > 0.0 {
            period.battery_wh * CHARGE_EFFICIENCY / reading.capacity_wh * 100.0
        } else {
            0.0
        };
        let origin = if period.is_start_known {
            texts.period_since_grid_back
        } else {
            texts.period_since_first_reading
        };
        let mut tip = fill(
            texts.period_tip,
            &[
                origin,
                &number(period.start_percent),
                &number(period.end_percent),
                &texts.duration(period.duration()),
                &texts.watt_hours(period.grid_wh),
                &texts.watt_hours(period.load_wh),
                &energy,
                &signed_percent(expected_percent),
            ],
        );
        if period.is_start_estimated {
            tip = format!("{tip}\n\n{}", texts.period_start_estimated);
        }
        Some((text, tip))
    }

    fn start_text(&self, period: &GridPeriod) -> String {
        let is_today = period.start.date() == self.now.local.date();
        let start = if is_today {
            time(period.start)
        } else {
            self.texts.date_and_time(period.start)
        };
        if period.is_start_estimated {
            format!("≈{start}")
        } else {
            start
        }
    }

    fn check(&self, reading: &Reading) -> (Status, String) {
        let texts = self.texts;
        let check = ChargeCheck::analyze(self.readings(), reading.capacity_wh);
        let (actual, expected) = (
            signed_percent(check.actual_percent),
            signed_percent(check.expected_percent),
        );
        let status = if check.is_ready() && !check.is_consistent() {
            let text = fill(texts.check_inconsistent, &[&actual, &expected]);
            Status::new(text, StatusIcon::Warning, Severity::Warning)
        } else if let Some(jump) = &check.jump {
            let (before, after) = (number(jump.before.charge_percent), number(jump.after.charge_percent));
            let text = fill(texts.check_jump, &[&before, &after, &time(jump.after.time)]);
            Status::new(text, StatusIcon::Warning, Severity::Warning)
        } else if check.is_ready() {
            Status::new(
                fill(texts.check_consistent, &[&actual, &expected]),
                StatusIcon::Ok,
                Severity::Good,
            )
        } else {
            let text = fill(texts.check_pending, &[&number(ChargeCheck::REQUIRED_PERCENT), &actual]);
            Status::new(text, StatusIcon::Info, Severity::Neutral)
        };

        let span = if check.span >= SignedDuration::from_mins(1) {
            fill(texts.check_span, &[&texts.duration(check.span)])
        } else {
            String::new()
        };
        let last_full = self.station().last_full_charge.map_or_else(
            || texts.check_never_full.to_owned(),
            |time| texts.date_and_time(time.to_zoned_datetime(TimeZone::system()).datetime()),
        );
        (status, fill(texts.check_tip, &[&span, &last_full]))
    }

    fn footer(&self) -> String {
        let texts = self.texts;
        let state = self.monitor.state();
        let mut parts = Vec::new();
        if state.is_busy {
            parts.push(texts.footer_updating.to_owned());
        } else if let Some(reading) = &state.reading {
            parts.push(time(reading.time));
            if state.is_paused {
                parts.push(texts.footer_paused.to_owned());
            }
        }
        let firmware = self.monitor.firmware();
        if firmware.is_known() {
            parts.push(fill(texts.footer_firmware, &[&firmware.to_string()]));
            if let Some(mode) = &state.mode {
                parts.push(fill(texts.footer_mode, &[mode.as_str()]));
            } else if !self.monitor.can_control() {
                parts.push(texts.footer_mode_in_app.to_owned());
            }
        }
        parts.join(SEPARATOR)
    }

    fn footer_tip(&self) -> String {
        let mut paragraphs = Vec::new();
        if self.monitor.state().mode == Some(Mode::Manual) {
            paragraphs.push(self.texts.footer_manual_tip.to_owned());
        }
        let calls = self.monitor.requests().summary();
        if calls.total() > 0 {
            let numbers = [
                calls.answered.to_string(),
                calls.total().to_string(),
                calls.average_milliseconds().to_string(),
            ];
            paragraphs.push(fill(self.texts.footer_tip, &numbers.each_ref().map(String::as_str)));
        }
        paragraphs.join("\n\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        battery::Firmware,
        history::History,
        protocol::{PollReport, PollResult},
        testing::{at, now, reading},
        texts::Language,
    };

    fn monitor(mut readings: Vec<Reading>) -> Monitor {
        let station = Station {
            host: "192.0.2.5".into(),
            device_name: "VenusA".into(),
            firmware: 151,
            ..Station::default()
        };
        let last = readings.pop();
        let mut monitor = Monitor::new(station, 0, History::in_memory(readings), now(10.0));
        monitor.begin_poll(now(10.0)).expect("a job");
        let result = last.ok_or(BatteryError::NoReply).map(|reading| PollResult {
            reading,
            device: None,
            system: None,
        });
        monitor.finish_poll(
            PollReport {
                found: vec![],
                result,
                calls: vec![],
            },
            now(10.0),
        );
        monitor
    }

    fn settings(language: Language) -> Settings {
        Settings {
            language,
            ..Settings::default()
        }
    }

    fn on_battery() -> Monitor {
        monitor(vec![reading(9.0, 62.0).load(200.0), reading(10.0, 62.0).load(200.0)])
    }

    fn window(monitor: &Monitor) -> WidgetDisplay {
        Presenter::new(monitor, &settings(Language::English), now(10.0)).window()
    }

    #[test]
    fn while_charging_the_time_to_full_and_the_period_are_shown() {
        let monitor = monitor(vec![
            reading(0.0, 50.0).load(100.0).counter(1000.0),
            reading(5.0, 53.0).grid(-1000.0).load(100.0).counter(1080.0),
            reading(10.0, 57.0).grid(-1000.0).load(100.0).counter(1160.0),
        ]);
        let display = window(&monitor);
        assert_eq!(display.title, "Marstek Venus A");
        assert_eq!(display.status, Status::new("Charging", StatusIcon::Ok, Severity::Good));
        assert_eq!((display.energy.as_str(), display.load.as_str()), ("1140 Wh", "100 W"));
        assert_eq!((display.grid_label, display.grid.as_str()), ("From grid", "1000 W"));
        assert_eq!(
            (display.time_left.as_str(), display.time_detail.as_str()),
            ("≈ 1 h 5 min", "to 100%, charging at 900 W")
        );
        assert_eq!(display.period.expect("a period").0, "Charged since 12:05: +7% · 152 Wh");
        assert_eq!(
            (display.flow, display.is_stale, display.shows_solar),
            (Flow::Charging, false, true)
        );
        assert_eq!(display.footer, "12:10 · firmware 151");
    }

    #[test]
    fn on_battery_the_time_left_is_shown() {
        let mut last = reading(10.0, 62.0).load(200.0);
        last.mode = Some(Mode::Manual);
        let monitor = monitor(vec![reading(9.0, 62.0).load(200.0), last]);
        let display = window(&monitor);
        assert_eq!(
            display.status,
            Status::new("Battery power", StatusIcon::Battery, Severity::Warning)
        );
        assert_eq!(
            (display.time_left.as_str(), display.time_detail.as_str()),
            ("≈ 4 h 15 min", "lasts until 16:25")
        );
        assert_eq!(display.footer, "12:10 · firmware 151 · Manual mode");
        assert!(display.footer_tip.starts_with("The battery itself reports Manual mode"));

        let settings = settings(Language::English);
        let presenter = Presenter::new(&monitor, &settings, now(10.0));
        let tip = "62% · Battery power\nLoad 200 W ≈ 4 h 15 min".to_owned();
        assert_eq!(
            presenter.tray(),
            TrayDisplay {
                text: "62".into(),
                color: TrayColor::Amber,
                tip
            }
        );
        assert_eq!(presenter.card().expect("a card").title, "62% · Battery power");
        assert_eq!(
            presenter.summary().expect("a summary"),
            "Battery 62% (12:10). Battery power. Load 200 W. ≈ 4 h 15 min, lasts until 16:25."
        );
    }

    #[test]
    fn low_charge_changes_the_color() {
        for (charge, severity, color) in [
            (25.0, Severity::Warning, TrayColor::Amber),
            (18.0, Severity::Critical, TrayColor::Red),
        ] {
            let monitor = monitor(vec![reading(10.0, charge).load(200.0)]);
            assert_eq!(window(&monitor).charge_severity, severity);
            assert_eq!(
                Presenter::new(&monitor, &settings(Language::English), now(10.0))
                    .tray()
                    .color,
                color
            );
        }
    }

    #[test]
    fn without_readings_the_error_is_shown() {
        let monitor = monitor(vec![]);
        let display = window(&monitor);
        assert_eq!(display.status.text, "The battery is not responding");
        assert_eq!(
            (display.reading_time, display.period, display.load.as_str()),
            (None, None, NO_VALUE)
        );
        let settings = settings(Language::English);
        let presenter = Presenter::new(&monitor, &settings, now(10.0));
        assert_eq!((presenter.card(), presenter.summary()), (None, None));
    }

    #[test]
    fn the_window_is_translated() {
        let display = Presenter::new(&on_battery(), &settings(Language::Ukrainian), now(10.0)).window();
        assert_eq!(display.status.text, "Від батареї");
        assert_eq!(
            (display.time_left.as_str(), display.time_detail.as_str()),
            ("≈ 4 год 15 хв", "вистачить до 16:25")
        );
        assert_eq!(display.load, "200 Вт");
        assert_eq!(Language::English.texts().date_and_time(at(0.0)), "Jan 15, 12:00");
        assert_eq!(Language::Ukrainian.texts().date_and_time(at(0.0)), "15.01 12:00");
    }

    #[test]
    fn events_are_described() {
        let monitor = on_battery();
        let settings = settings(Language::English);
        let presenter = Presenter::new(&monitor, &settings, now(10.0));
        for (event, title, text, is_warning) in [
            (
                Event::OutageStarted(62.0),
                "The power seems to be out",
                "Running on battery: 62%, about 4 h 15 min left.",
                true,
            ),
            (Event::GridRestored(62.0), "Grid power is back", "Charge: 62%.", false),
            (
                Event::ModeChanged(Mode::Manual, Mode::Ups),
                "Mode changed: Manual → UPS",
                "",
                false,
            ),
            (
                Event::FirmwareUpdated(Firmware(148), Firmware(151)),
                "Firmware updated: 148 → 151",
                "Battery control is now available in the widget menu.",
                false,
            ),
            (
                Event::ComputerPowerRestored(15),
                "External power of this computer is back after 15 s",
                "",
                false,
            ),
        ] {
            let expected = Notification {
                title: title.into(),
                text: text.into(),
                is_warning,
            };
            assert_eq!(presenter.describe(&event), expected);
        }
        assert!(
            presenter
                .describe(&Event::ModeChanged(Mode::Ups, Mode::Manual))
                .is_warning
        );
    }
}
