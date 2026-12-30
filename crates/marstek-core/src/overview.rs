//! What the interface shows for one or several batteries.
//!
//! With one battery everything is as [`Presenter`] says. With several, the values of all batteries come first.

use crate::{
    clock::Now,
    display::{
        CardDisplay, NO_VALUE, Notification, Overview, Presenter, Severity, StationCard, TrayColor, TrayDisplay,
        WidgetDisplay,
    },
    fleet::{Fleet, Total},
    format::{number, percent},
    monitor::Monitor,
    power_events::Event,
    texts::{Texts, fill},
};

const SEPARATOR: &str = " · ";

/// Turns the state of all batteries into texts.
#[derive(Debug, Clone, Copy)]
pub struct FleetPresenter<'a> {
    fleet: &'a Fleet,
    texts: &'static Texts,
    now: Now,
}

impl<'a> FleetPresenter<'a> {
    /// Creates a presenter for this moment.
    pub fn new(fleet: &'a Fleet, now: Now) -> Self {
        Self {
            fleet,
            texts: fleet.settings().language.texts(),
            now,
        }
    }

    /// Content of the main window: the details of the selected battery and an overview if there are several.
    pub fn window(&self) -> WidgetDisplay {
        let display = self.presenter(self.fleet.selected()).window();
        if !self.fleet.is_group() {
            return display;
        }
        WidgetDisplay {
            title: self.texts.all_batteries.to_owned(),
            overview: Some(self.overview()),
            ..display
        }
    }

    /// Content of the tray icon.
    pub fn tray(&self) -> TrayDisplay {
        if !self.fleet.is_group() {
            return self.presenter(self.fleet.selected()).tray();
        }
        let colors = self
            .fleet
            .monitors()
            .iter()
            .map(|monitor| self.presenter(monitor).tray().color);
        let color = colors.max_by_key(|color| match color {
            TrayColor::Gray => 0,
            TrayColor::Blue => 1,
            TrayColor::Amber => 2,
            TrayColor::Red => 3,
        });
        let lines: Vec<String> = self.cards().iter().map(card_line).collect();
        TrayDisplay {
            text: match self.fleet.total() {
                Some(total) if total.charge_percent >= 99.5 => "OK".to_owned(),
                Some(total) => number(total.charge_percent.round()),
                None => "?".to_owned(),
            },
            color: color.unwrap_or(TrayColor::Gray),
            tip: lines.join("\n"),
        }
    }

    /// Content of the card in the notification center.
    pub fn card(&self) -> Option<CardDisplay> {
        let selected = self.presenter(self.fleet.selected()).card();
        if !self.fleet.is_group() {
            return selected;
        }
        let total = self.fleet.total()?;
        let lines: Vec<String> = self.cards().iter().map(card_line).collect();
        Some(CardDisplay {
            title: [
                self.texts.all_batteries,
                &percent(total.charge_percent.round()),
                &self.texts.watts(total.load_watts),
            ]
            .join(SEPARATOR),
            line: lines.join("\n"),
            progress_title: self.texts.charge_label.to_owned(),
            progress: total.charge_percent / 100.0,
            progress_text: self.texts.watt_hours(total.stored_wh),
            status: selected.map(|card| card.status).unwrap_or_default(),
        })
    }

    /// Text for the clipboard and for screen readers.
    pub fn summary(&self) -> Option<String> {
        if !self.fleet.is_group() {
            return self.presenter(self.fleet.selected()).summary();
        }
        let summaries: Vec<String> = self
            .fleet
            .monitors()
            .iter()
            .filter_map(|monitor| {
                let summary = self.presenter(monitor).summary()?;
                Some(fill(self.texts.named_event, &[&self.fleet.name(monitor), &summary]))
            })
            .collect();
        (!summaries.is_empty()).then(|| summaries.join("\r\n"))
    }

    /// Text of a notification about an event of a battery.
    pub fn describe(&self, id: u32, event: &Event) -> Notification {
        let monitor = self.fleet.get(id).unwrap_or(self.fleet.selected());
        let mut notification = self.presenter(monitor).describe(event);
        if self.fleet.is_group() {
            notification.title = fill(
                self.texts.named_event,
                &[&self.fleet.name(monitor), &notification.title],
            );
        }
        notification
    }

    /// Texts for one battery.
    pub fn presenter(&self, monitor: &'a Monitor) -> Presenter<'a> {
        Presenter::new(monitor, self.fleet.settings(), self.now)
    }

    fn cards(&self) -> Vec<StationCard> {
        let selected = self.fleet.selected().station().id;
        let monitors = self.fleet.monitors().iter();
        monitors
            .map(|monitor| {
                let is_selected = monitor.station().id == selected;
                self.presenter(monitor)
                    .station_card(self.fleet.name(monitor), is_selected)
            })
            .collect()
    }

    fn overview(&self) -> Overview {
        let cards = self.cards();
        let total = self.fleet.total();
        let Total {
            charge_percent,
            stored_wh,
            load_watts,
            grid_watts,
        } = total.unwrap_or_default();
        let or_none = |text: String| if total.is_some() { text } else { NO_VALUE.to_owned() };
        let (energy, load) = (self.texts.watt_hours(stored_wh), self.texts.watts(load_watts));
        let severities = || cards.iter().map(|card| card.severity);
        Overview {
            charge_percent,
            severity: [Severity::Critical, Severity::Warning]
                .into_iter()
                .find(|severity| severities().any(|other| other == *severity))
                .unwrap_or(Severity::Neutral),
            tip: fill(
                self.texts.all_batteries_tip,
                &[&energy, &load, &self.texts.watts(grid_watts)],
            ),
            energy: or_none(energy),
            load: or_none(load),
            cards,
        }
    }
}

fn card_line(card: &StationCard) -> String {
    let charge = card.charge_percent.map_or(NO_VALUE.to_owned(), percent);
    format!("{}: {}", card.name, [charge, card.load.clone()].join(SEPARATOR))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        history::History,
        protocol::{BatteryError, PollReport, PollResult},
        reading::Reading,
        settings::{Settings, SettingsStore, Station},
        testing::{assert_close, now, reading},
    };

    fn fleet(readings: Vec<Option<Reading>>) -> Fleet {
        let stations = (1..)
            .zip(&readings)
            .map(|(id, _)| Station {
                id,
                name: format!("Room {id}"),
                host: format!("192.0.2.{id}"),
                firmware: 151,
                ..Station::default()
            })
            .collect();
        let settings = Settings {
            stations,
            ..Settings::default()
        };
        let mut fleet = Fleet::new(SettingsStore::in_memory(settings), now(0.0), |_| History::default());
        fleet.begin_polls(now(0.0));
        for (id, reading) in (1..).zip(readings) {
            let result = reading.ok_or(BatteryError::NoReply).map(|reading| PollResult {
                reading,
                device: None,
                system: None,
            });
            let report = PollReport {
                found: vec![],
                result,
                calls: vec![],
            };
            fleet.finish_poll(id, report, now(0.0));
        }
        fleet
    }

    #[test]
    fn one_battery_has_no_overview() {
        let fleet = fleet(vec![Some(reading(0.0, 76.0).load(42.0))]);
        let presenter = FleetPresenter::new(&fleet, now(0.0));
        let display = presenter.window();
        assert_eq!((display.title.as_str(), display.overview), ("Room 1", None));
        assert_eq!(presenter.tray().text, "76");
        assert_eq!(
            presenter.describe(1, &Event::GridRestored(76.0)).title,
            "Grid power is back"
        );
    }

    #[test]
    fn several_batteries_are_shown_together() {
        let mut fleet = fleet(vec![
            Some(reading(0.0, 76.0).load(42.0)),
            Some(reading(0.0, 18.0).load(185.0)),
            None,
        ]);
        fleet.select(2);
        let presenter = FleetPresenter::new(&fleet, now(0.0));
        let display = presenter.window();
        let overview = display.overview.expect("an overview");
        assert_eq!((display.title.as_str(), display.station_id), ("All batteries", 2));
        assert_close(display.charge_percent, 18.0);
        assert_close(overview.charge_percent, 47.0);
        assert_eq!(
            (overview.load.as_str(), overview.severity),
            ("227 W", Severity::Critical)
        );
        let cards: Vec<_> = overview
            .cards
            .iter()
            .map(|card| (card.name.as_str(), card.load.as_str(), card.is_selected))
            .collect();
        assert_eq!(
            cards,
            [
                ("Room 1", "42 W", false),
                ("Room 2", "185 W", true),
                ("Room 3", NO_VALUE, false)
            ]
        );

        let tray = presenter.tray();
        assert_eq!((tray.text.as_str(), tray.color), ("47", TrayColor::Red));
        assert_eq!(
            tray.tip,
            format!("Room 1: 76% · 42 W\nRoom 2: 18% · 185 W\nRoom 3: {NO_VALUE} · {NO_VALUE}")
        );
        assert_eq!(presenter.card().expect("a card").title, "All batteries · 47% · 227 W");
        assert_eq!(presenter.summary().expect("a summary").lines().count(), 2);
        assert_eq!(
            presenter.describe(1, &Event::GridRestored(76.0)).title,
            "Room 1: Grid power is back"
        );
    }
}
