//! A report that helps to find out what is wrong with a battery or the connection.

use std::fmt::Write;

use jiff::civil::DateTime;

use crate::{battery::Mode, clock::elapsed, fleet::Fleet, monitor::Monitor, power_events::Event, reading::Reading};

const MAX_POWER_LOSSES: usize = 50;
const RECENT_READINGS: usize = 30;

/// External power of this computer was away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PowerLoss {
    start: DateTime,
    end: Option<DateTime>,
}

/// Statistics collected while the widget is running.
#[derive(Debug, Default)]
pub struct Diagnostics {
    has_external_power: Option<bool>,
    power_losses: Vec<PowerLoss>,
}

/// Facts about the program and the computer for the report.
#[derive(Debug, Clone, Copy)]
pub struct Environment<'a> {
    /// Version of the widget.
    pub version: &'a str,
    /// Version of Windows.
    pub windows: &'a str,
    /// When the widget was started.
    pub started: DateTime,
    /// Current time.
    pub now: DateTime,
    /// Last lines of the event log.
    pub events: &'a str,
    /// Last lines of the error log.
    pub errors: &'a str,
}

impl Diagnostics {
    /// Remembers whether this computer has external power. Returns an event if that changed.
    ///
    /// If the computer is plugged into the battery, this shows interruptions that are too short for polling.
    pub fn external_power_changed(&mut self, is_on: bool, now: DateTime) -> Option<Event> {
        let previous = self.has_external_power.replace(is_on)?;
        match (previous, is_on) {
            (true, false) => {
                if self.power_losses.len() == MAX_POWER_LOSSES {
                    self.power_losses.remove(0);
                }
                self.power_losses.push(PowerLoss { start: now, end: None });
                Some(Event::ComputerPowerLost)
            }
            (false, true) => {
                let loss = self.power_losses.last_mut()?;
                loss.end = Some(now);
                Some(Event::ComputerPowerRestored(elapsed(loss.start, now).as_secs()))
            }
            _ => None,
        }
    }

    /// Writes a report in English, for the support of the battery or an issue on GitHub.
    ///
    /// The report has no addresses and no names: neither IP nor MAC.
    pub fn report(&self, fleet: &Fleet, environment: Environment<'_>) -> String {
        let mut report = String::new();
        // Writing to a string cannot fail.
        let _ = self.write_report(&mut report, fleet, environment);
        let stations = fleet.monitors().iter().map(Monitor::station);
        stations
            .flat_map(|station| {
                [
                    (&station.host, "<address>"),
                    (&station.mac, "<mac>"),
                    (&station.name, "<name>"),
                ]
            })
            .filter(|(secret, _)| !secret.is_empty())
            .fold(report, |text, (secret, mask)| text.replace(secret.as_str(), mask))
            .replace('\n', "\r\n")
    }

    fn write_report(&self, out: &mut String, fleet: &Fleet, environment: Environment<'_>) -> std::fmt::Result {
        let Environment {
            version,
            windows,
            started,
            now,
            events,
            errors,
        } = environment;
        writeln!(out, "Marstek Widget diagnostic report")?;
        writeln!(out, "Created:  {}", moment(now))?;
        writeln!(out, "Started:  {}", moment(started))?;
        writeln!(out, "Widget:   {version}")?;
        writeln!(out, "Windows:  {windows}")?;
        for (number, monitor) in (1..).zip(fleet.monitors()) {
            write_battery(out, number, monitor)?;
        }

        writeln!(out, "\nEXTERNAL POWER OF THIS COMPUTER")?;
        if self.power_losses.is_empty() {
            writeln!(out, "no interruptions since the start")?;
        }
        for loss in &self.power_losses {
            match loss.end {
                Some(end) => writeln!(
                    out,
                    "{}  away for {} s",
                    moment(loss.start),
                    elapsed(loss.start, end).as_secs()
                )?,
                None => writeln!(out, "{}  away until now", moment(loss.start))?,
            }
        }
        writeln!(out, "\nLAST EVENTS\n{}", or_none(events))?;
        writeln!(out, "\nLAST ERRORS\n{}", or_none(errors))
    }
}

fn write_battery(out: &mut String, number: u32, monitor: &Monitor) -> std::fmt::Result {
    let state = monitor.state();
    writeln!(out, "\nBATTERY {number}")?;
    writeln!(out, "Model:    {}", monitor.model().title())?;
    writeln!(out, "Firmware: {}", monitor.firmware())?;
    writeln!(out, "Mode:     {}", state.mode.as_ref().map_or("unknown", Mode::as_str))?;
    writeln!(out, "Polling:  every {} s", monitor.interval().as_secs())?;
    writeln!(out, "Failures: {} in a row", state.failure_count)?;
    if let Some(error) = &state.error {
        writeln!(out, "Error:    {error}")?;
    }

    writeln!(
        out,
        "\n{:<20}{:>9}{:>7}{:>9}{:>10}{:>10}",
        "requests", "answered", "lost", "refused", "avg, ms", "max, ms"
    )?;
    let requests = monitor.requests();
    for (name, method) in requests.methods().chain([("total", requests.summary())]) {
        writeln!(
            out,
            "{name:<20}{:>9}{:>7}{:>9}{:>10}{:>10}",
            method.answered,
            method.lost,
            method.refused,
            method.average_milliseconds(),
            method.longest_time.as_millis()
        )?;
    }

    writeln!(
        out,
        "\n{:<21}{:>8}{:>9}{:>9}{:>9}  mode",
        "last readings", "charge", "load, W", "grid, W", "solar, W"
    )?;
    let readings = monitor.history().readings();
    readings[readings.len().saturating_sub(RECENT_READINGS)..]
        .iter()
        .try_for_each(|reading| write_reading(out, reading))
}

fn write_reading(out: &mut String, reading: &Reading) -> std::fmt::Result {
    writeln!(
        out,
        "{:<21}{:>7}%{:>9.0}{:>9.0}{:>9.0}  {}",
        moment(reading.time),
        reading.charge_percent,
        reading.load_watts,
        reading.grid_watts,
        reading.solar_watts,
        reading.mode.as_ref().map_or("", |mode| mode.as_str()),
    )
}

fn moment(time: DateTime) -> String {
    time.strftime("%Y-%m-%d %H:%M:%S").to_string()
}

fn or_none(lines: &str) -> &str {
    let lines = lines.trim();
    if lines.is_empty() { "none" } else { lines }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        history::History,
        settings::{Settings, SettingsStore, Station},
        testing::{at, now, reading},
    };

    #[test]
    fn interruptions_of_external_power_are_measured() {
        let mut diagnostics = Diagnostics::default();
        assert_eq!(
            diagnostics.external_power_changed(true, at(0.0)),
            None,
            "the first value is not a change"
        );
        assert_eq!(
            diagnostics.external_power_changed(false, at(1.0)),
            Some(Event::ComputerPowerLost)
        );
        assert_eq!(diagnostics.external_power_changed(false, at(1.1)), None);
        assert_eq!(
            diagnostics.external_power_changed(true, at(1.25)),
            Some(Event::ComputerPowerRestored(15))
        );
    }

    #[test]
    fn the_report_has_no_addresses() {
        let settings = Settings {
            stations: vec![Station {
                name: "Bedroom".into(),
                host: "192.0.2.5".into(),
                mac: "aabbccddeeff".into(),
                device_name: "VenusA".into(),
                firmware: 151,
                ..Station::default()
            }],
            ..Settings::default()
        };
        let fleet = Fleet::new(SettingsStore::in_memory(settings), now(0.0), |_| {
            History::in_memory(vec![reading(0.0, 55.0).load(120.0)])
        });
        let mut diagnostics = Diagnostics::default();
        diagnostics.external_power_changed(true, at(0.0));
        diagnostics.external_power_changed(false, at(1.0));
        let report = diagnostics.report(
            &fleet,
            Environment {
                version: "3.0.0",
                windows: "10.0",
                started: at(0.0),
                now: at(5.0),
                events: "",
                errors: "Bedroom: no route to 192.0.2.5 (aabbccddeeff)",
            },
        );
        assert!(
            !report.contains("192.0.2.5") && !report.contains("aabbccddeeff"),
            "{report}"
        );
        for expected in [
            "Marstek Venus A",
            "Firmware: 151",
            "away until now",
            "<name>: no route to <address> (<mac>)",
            "LAST EVENTS\r\nnone",
        ] {
            assert!(report.contains(expected), "{expected} is missing in\n{report}");
        }
    }
}
