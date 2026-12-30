//! All batteries of the user.

use std::path::Path;

use jiff::SignedDuration;

use crate::{
    clock::Now,
    history::History,
    monitor::Monitor,
    power_events::Event,
    protocol::{FoundBattery, PollJob, PollReport, Search},
    reading::Reading,
    settings::{Settings, SettingsStore, Station},
};

type LoadHistory = Box<dyn Fn(&Station) -> History>;

/// Monitors of all batteries together with the settings. There is always at least one battery.
pub struct Fleet {
    settings: SettingsStore,
    monitors: Vec<Monitor>,
    load_history: LoadHistory,
}

impl std::fmt::Debug for Fleet {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Fleet")
            .field("monitors", &self.monitors)
            .finish_non_exhaustive()
    }
}

/// Values of all batteries together.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Total {
    /// Average charge, weighted by the capacity.
    pub charge_percent: f64,
    /// Stored energy.
    pub stored_wh: f64,
    /// Power of the loads.
    pub load_watts: f64,
    /// Power taken from the grid.
    pub grid_watts: f64,
}

impl Fleet {
    /// Creates monitors for all batteries in the settings.
    pub fn new(settings: SettingsStore, now: Now, load_history: impl Fn(&Station) -> History + 'static) -> Self {
        let interval = settings.current().poll_interval_seconds;
        let monitors = settings
            .current()
            .stations
            .iter()
            .map(|station| Monitor::new(station.clone(), interval, load_history(station), now))
            .collect();
        Self {
            settings,
            monitors,
            load_history: Box::new(load_history),
        }
    }

    /// Creates monitors that keep their history in a folder.
    pub fn load(settings: SettingsStore, folder: &Path, now: Now) -> Self {
        let folder = folder.to_owned();
        Self::new(settings, now, move |station| {
            History::load(folder.join(station.history_file()), Now::current().local)
        })
    }

    /// Settings of the widget.
    pub fn settings(&self) -> &Settings {
        self.settings.current()
    }

    /// Changes settings that do not belong to a battery.
    pub fn update(&mut self, change: impl FnOnce(&mut Settings)) {
        self.settings.update(change);
    }

    /// All monitors in the order of the interface.
    pub fn monitors(&self) -> &[Monitor] {
        &self.monitors
    }

    /// Whether there is more than one battery.
    pub fn is_group(&self) -> bool {
        self.monitors.len() > 1
    }

    /// The battery whose details are shown.
    pub fn selected(&self) -> &Monitor {
        self.get(self.settings().selected).unwrap_or(&self.monitors[0])
    }

    /// Shows the details of another battery.
    pub fn select(&mut self, id: u32) {
        if self.get(id).is_some() {
            self.settings.update(|settings| settings.selected = id);
        }
    }

    /// Monitor of a battery. `None` if it has been removed.
    pub fn get(&self, id: u32) -> Option<&Monitor> {
        self.monitors.iter().find(|monitor| monitor.station().id == id)
    }

    /// Changes the monitor of a battery and saves its settings.
    pub fn change<T>(&mut self, id: u32, change: impl FnOnce(&mut Monitor) -> T) -> Option<T> {
        let monitor = self.monitors.iter_mut().find(|monitor| monitor.station().id == id)?;
        let result = change(monitor);
        self.save();
        Some(result)
    }

    /// Changes the monitors of all batteries and saves their settings.
    pub fn change_all(&mut self, change: impl FnMut(&mut Monitor)) {
        self.monitors.iter_mut().for_each(change);
        self.save();
    }

    /// Name of a battery for people.
    ///
    /// Batteries of the same model are told apart by the end of the MAC address, as in the application of Marstek.
    pub fn name(&self, monitor: &Monitor) -> String {
        let station = monitor.station();
        if !station.name.is_empty() {
            return station.name.clone();
        }
        let title = monitor.model().title();
        let has_twin = |other: &Monitor| other.station().id != station.id && other.model().title() == title;
        if !self.monitors.iter().any(has_twin) {
            return title;
        }
        let short = title.strip_prefix("Marstek ").unwrap_or(&title);
        let characters: Vec<char> = station.mac.chars().collect();
        let end: String = characters[characters.len().saturating_sub(4)..].iter().collect();
        if end.is_empty() {
            format!("{short} #{}", station.id)
        } else {
            format!("{short} {}", end.to_uppercase())
        }
    }

    /// Time until one of the batteries has to be polled.
    pub fn time_to_next_poll(&self, now: Now) -> Option<SignedDuration> {
        self.monitors
            .iter()
            .filter_map(|monitor| monitor.time_to_next_poll(now))
            .min()
    }

    /// Starts all polls that are due.
    pub fn begin_polls(&mut self, now: Now) -> Vec<(u32, PollJob)> {
        let macs: Vec<(u32, String)> = self
            .monitors
            .iter()
            .map(|monitor| (monitor.station().id, monitor.station().mac.clone()))
            .collect();
        self.monitors
            .iter_mut()
            .filter_map(|monitor| {
                let id = monitor.station().id;
                let mut job = monitor.begin_poll(now)?;
                if let Some(search) = &mut job.search {
                    search.known_macs = macs
                        .iter()
                        .filter(|(other, mac)| *other != id && !mac.is_empty())
                        .map(|(_, mac)| mac.clone())
                        .collect();
                }
                Some((id, job))
            })
            .collect()
    }

    /// Takes the result of a poll and returns what happened. Other batteries found meanwhile are added.
    pub fn finish_poll(&mut self, id: u32, report: PollReport, now: Now) -> Vec<Event> {
        let others = report.found.get(1..).unwrap_or_default().to_vec();
        let events = self
            .change(id, |monitor| monitor.finish_poll(report, now))
            .unwrap_or_default();
        self.add(&others, now);
        events
    }

    /// What to look for if the user wants to add a battery.
    pub fn search_for_new(&self) -> Search {
        Search {
            mac: String::new(),
            known_macs: self.known_macs(),
            port: Station::DEFAULT_PORT,
        }
    }

    /// Adds batteries that are not known yet. Returns their numbers.
    pub fn add(&mut self, batteries: &[FoundBattery], now: Now) -> Vec<u32> {
        let known = self.known_macs();
        batteries
            .iter()
            .filter(|battery| !known.iter().any(|mac| battery.device.has_mac(mac)))
            .map(|battery| {
                let station = Station {
                    host: battery.endpoint.ip().to_string(),
                    port: battery.endpoint.port(),
                    mac: battery.device.mac.clone(),
                    device_name: battery.device.model.name().to_owned(),
                    firmware: battery.device.firmware.0,
                    ..Station::default()
                };
                self.add_station(station, now)
            })
            .collect()
    }

    /// Adds a battery by its address. Returns its number.
    pub fn add_address(&mut self, host: &str, now: Now) -> u32 {
        let station = Station {
            host: host.to_owned(),
            ..Station::default()
        };
        self.add_station(station, now)
    }

    /// Stops watching a battery. Its history stays in a renamed file. The last battery cannot be removed.
    pub fn remove(&mut self, id: u32, now: Now) {
        if !self.is_group() {
            return;
        }
        let Some(index) = self.monitors.iter().position(|monitor| monitor.station().id == id) else {
            return;
        };
        self.monitors.remove(index).archive_history(now);
        let next = self.monitors[index.min(self.monitors.len() - 1)].station().id;
        self.settings.update(|settings| {
            if settings.selected == id {
                settings.selected = next;
            }
        });
        self.save();
    }

    /// Values of all batteries together. `None` until the first reading.
    pub fn total(&self) -> Option<Total> {
        let readings: Vec<_> = self
            .monitors
            .iter()
            .filter_map(|monitor| monitor.state().reading.as_ref())
            .collect();
        if readings.is_empty() {
            return None;
        }
        let sum = |value: fn(&Reading) -> f64| readings.iter().map(|reading| value(reading)).sum::<f64>();
        let capacity = sum(|reading| reading.capacity_wh);
        let stored_wh = sum(Reading::stored_wh);
        Some(Total {
            charge_percent: if capacity > 0.0 {
                stored_wh / capacity * 100.0
            } else {
                sum(|reading| reading.charge_percent) / readings.len() as f64
            },
            stored_wh,
            load_watts: sum(|reading| reading.load_watts),
            grid_watts: sum(|reading| reading.grid_watts),
        })
    }

    fn known_macs(&self) -> Vec<String> {
        let macs = self.monitors.iter().map(|monitor| &monitor.station().mac);
        macs.filter(|mac| !mac.is_empty()).cloned().collect()
    }

    fn add_station(&mut self, station: Station, now: Now) -> u32 {
        let id = self.settings().next_id;
        let station = Station { id, ..station };
        let interval = self.settings().poll_interval_seconds;
        let history = (self.load_history)(&station);
        self.monitors.push(Monitor::new(station, interval, history, now));
        self.settings.update(|settings| settings.next_id = id + 1);
        self.save();
        id
    }

    fn save(&mut self) {
        let stations = self.monitors.iter().map(|monitor| monitor.station().clone()).collect();
        self.settings.update(|settings| settings.stations = stations);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        battery::{Firmware, Model},
        protocol::{BatteryError, DeviceInfo, PollResult},
        testing::{assert_close, now, reading},
    };

    fn found(address: u8, mac: &str) -> FoundBattery {
        FoundBattery {
            endpoint: format!("192.0.2.{address}:30000").parse().expect("an address"),
            device: DeviceInfo {
                model: Model::new("VenusE 3.0"),
                firmware: Firmware(151),
                mac: mac.into(),
            },
        }
    }

    fn report(found: Vec<FoundBattery>, reading: Reading) -> PollReport {
        let device = found.first().map(|battery| battery.device.clone());
        PollReport {
            found,
            result: Ok(PollResult {
                reading,
                device,
                system: None,
            }),
            calls: vec![],
        }
    }

    fn two_batteries() -> Fleet {
        let mut fleet = Fleet::new(SettingsStore::in_memory(Settings::default()), now(0.0), |_| {
            History::default()
        });
        let jobs = fleet.begin_polls(now(0.0));
        assert_eq!(jobs.len(), 1);
        let batteries = vec![found(5, "aabbccdd1111"), found(6, "aabbccdd2222")];
        fleet.finish_poll(1, report(batteries, reading(0.0, 76.0).load(42.0)), now(0.0));
        let jobs = fleet.begin_polls(now(0.0));
        assert_eq!(
            jobs.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
            [2],
            "the new battery is polled at once"
        );
        fleet.finish_poll(2, report(vec![], reading(0.0, 68.0).load(185.0)), now(0.0));
        fleet
    }

    #[test]
    fn the_first_search_adds_all_batteries() {
        let fleet = two_batteries();
        let hosts: Vec<&str> = fleet
            .settings()
            .stations
            .iter()
            .map(|station| station.host.as_str())
            .collect();
        assert_eq!(hosts, ["192.0.2.5", "192.0.2.6"]);
        let names: Vec<String> = fleet.monitors().iter().map(|monitor| fleet.name(monitor)).collect();
        assert_eq!(names, ["Venus E 3.0 1111", "Venus E 3.0 2222"]);
        assert_eq!(fleet.search_for_new().known_macs, ["aabbccdd1111", "aabbccdd2222"]);
    }

    #[test]
    fn totals_are_weighted_by_capacity() {
        let mut fleet = two_batteries();
        let total = fleet.total().expect("readings");
        assert_close(total.charge_percent, 72.0);
        assert_close(total.load_watts, 227.0);
        assert_close(total.stored_wh, 2880.0);
        let large = Reading {
            capacity_wh: 6000.0,
            ..reading(1.0, 20.0)
        };
        fleet.change(2, |monitor| monitor.refresh(now(1.0)));
        assert_eq!(fleet.begin_polls(now(1.0)).len(), 2);
        fleet.finish_poll(2, report(vec![], large), now(1.0));
        assert_close(fleet.total().expect("readings").charge_percent, 34.0);
    }

    #[test]
    fn a_known_battery_is_not_added_twice() {
        let mut fleet = two_batteries();
        assert_eq!(fleet.add(&[found(9, "AABBCCDD2222")], now(1.0)), Vec::<u32>::new());
        assert_eq!(fleet.add(&[found(7, "aabbccdd3333")], now(1.0)), [3]);
        assert_eq!(fleet.add_address("192.0.2.8", now(1.0)), 4);
        assert_eq!(fleet.monitors().len(), 4);
    }

    #[test]
    fn a_removed_battery_leaves_its_number_unused() {
        let mut fleet = two_batteries();
        fleet.select(2);
        fleet.remove(2, now(1.0));
        assert_eq!((fleet.selected().station().id, fleet.settings().selected), (1, 1));
        assert!(!fleet.is_group());
        fleet.remove(1, now(1.0));
        assert_eq!(fleet.monitors().len(), 1, "the last one stays");
        assert_eq!(fleet.add_address("192.0.2.8", now(1.0)), 3);
        let late = PollReport {
            found: vec![],
            result: Err(BatteryError::NoReply),
            calls: vec![],
        };
        assert_eq!(
            fleet.finish_poll(2, late, now(1.0)),
            [],
            "a late reply of the removed battery is ignored"
        );
    }

    #[test]
    fn a_lost_battery_is_not_mistaken_for_another_one() {
        let mut fleet = two_batteries();
        fleet.change(2, |monitor| monitor.change_address("", now(2.0)));
        let jobs = fleet.begin_polls(now(2.0));
        let (_, job) = jobs.iter().find(|(id, _)| *id == 2).expect("a job");
        let search = job.search.as_ref().expect("a search");
        assert_eq!(
            (search.mac.as_str(), &search.known_macs[..]),
            ("", &["aabbccdd1111".to_owned()][..])
        );
    }
}
