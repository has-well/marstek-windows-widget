//! Decides what to ask the battery and when, and keeps what is known about it.
//!
//! The monitor does no input or output with the battery. It hands out a [`PollJob`] or a [`CommandJob`], somebody
//! carries it out on another thread and brings the result back. So there is nothing to lock and nothing to wait for
//! in the tests.

use std::net::{Ipv4Addr, SocketAddrV4};

use jiff::{SignedDuration, Timestamp, civil::DateTime};

use crate::{
    analysis::is_jump,
    battery::{Firmware, Mode, Model},
    clock::{Now, elapsed},
    history::History,
    power_events::{Event, PowerTracker, Thresholds},
    protocol::{BatteryError, Command, CommandJob, DeviceInfo, PollJob, PollReport, PollResult, Search},
    reading::Reading,
    requests::RequestStatistics,
    settings::Station,
};

const DEFAULT_INTERVAL: SignedDuration = SignedDuration::from_mins(1);
/// Old firmware may reset the settings of the battery if it is asked too often.
const DEFAULT_INTERVAL_OF_OLD_FIRMWARE: SignedDuration = SignedDuration::from_mins(2);
const MAX_RETRY_DELAY: SignedDuration = SignedDuration::from_mins(10);
const CONFIRMATION_DELAY: SignedDuration = SignedDuration::from_secs(15);
const DELAY_AFTER_COMMAND: SignedDuration = SignedDuration::from_secs(3);
const MINIMUM_REFRESH_AGE: SignedDuration = SignedDuration::from_secs(10);
const MINIMUM_STALE_AGE: SignedDuration = SignedDuration::from_mins(5);
const MODE_CHECK_INTERVAL: SignedDuration = SignedDuration::from_mins(5);
const DEVICE_CHECK_INTERVAL: SignedDuration = SignedDuration::from_hours(6);
const SEARCH_INTERVAL: SignedDuration = SignedDuration::from_mins(10);
const FAILURES_BEFORE_STALE: u32 = 2;
const FAILURES_BEFORE_SEARCH: u32 = 3;

/// What is known at the moment.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct State {
    /// Latest values.
    pub reading: Option<Reading>,
    /// Why the last poll failed.
    pub error: Option<BatteryError>,
    /// Operating mode.
    pub mode: Option<Mode>,
    /// Depth of discharge in percent, if the battery reports it.
    pub discharge_depth: Option<u8>,
    /// Panel light, if the battery reports it.
    pub is_led_on: Option<bool>,
    /// Failed polls in a row.
    pub failure_count: u32,
    /// A poll or a command is being carried out.
    pub is_busy: bool,
    /// Regular polling is turned off.
    pub is_paused: bool,
}

/// The monitor.
#[derive(Debug)]
pub struct Monitor {
    station: Station,
    poll_interval_seconds: u32,
    history: History,
    requests: RequestStatistics,
    state: State,
    tracker: PowerTracker,
    next_poll: Option<Timestamp>,
    last_device_check: Option<Timestamp>,
    last_mode_check: Option<Timestamp>,
    last_search: Option<Timestamp>,
    replaced_mac: Option<String>,
}

impl Monitor {
    /// Creates a monitor. The first poll is due at once.
    pub fn new(station: Station, poll_interval_seconds: u32, history: History, now: Now) -> Self {
        Self {
            station,
            poll_interval_seconds,
            history,
            requests: RequestStatistics::default(),
            state: State::default(),
            tracker: PowerTracker::default(),
            next_poll: Some(now.utc),
            last_device_check: None,
            last_mode_check: None,
            last_search: None,
            replaced_mac: None,
        }
    }

    /// What is known at the moment.
    pub fn state(&self) -> &State {
        &self.state
    }

    /// Settings of the battery.
    pub fn station(&self) -> &Station {
        &self.station
    }

    /// Settings that do not affect polling can be changed directly.
    pub fn station_mut(&mut self) -> &mut Station {
        &mut self.station
    }

    /// Requests since the start.
    pub fn requests(&self) -> &RequestStatistics {
        &self.requests
    }

    /// Readings of the last week.
    pub fn history(&self) -> &History {
        &self.history
    }

    /// When the load switched to the current source of power, if it was seen.
    pub fn power_source_since(&self) -> Option<DateTime> {
        self.tracker.since()
    }

    /// Model of the battery.
    pub fn model(&self) -> Model {
        Model::new(self.station.device_name.as_str())
    }

    /// Firmware of the battery.
    pub fn firmware(&self) -> Firmware {
        Firmware(self.station.firmware)
    }

    /// Whether the battery accepts commands.
    pub fn can_control(&self) -> bool {
        self.model().can_control(self.firmware())
    }

    /// Whether the solar tile is shown.
    pub fn shows_solar(&self) -> bool {
        self.station
            .show_solar
            .unwrap_or_else(|| self.model().has_solar_inputs())
    }

    /// Whether the latest reading is too old to be trusted.
    pub fn is_stale(&self, now: Now) -> bool {
        let Some(reading) = &self.state.reading else {
            return true;
        };
        self.state.failure_count >= FAILURES_BEFORE_STALE
            || elapsed(reading.time, now.local) > (self.interval() * 3).max(MINIMUM_STALE_AGE)
    }

    /// Time until the next poll. Grows while the battery does not answer.
    pub fn interval(&self) -> SignedDuration {
        if self.state.failure_count > 0 {
            let factor = 2_i32.saturating_pow(self.state.failure_count - 1);
            return DEFAULT_INTERVAL.saturating_mul(factor).min(MAX_RETRY_DELAY);
        }
        self.normal_interval()
    }

    /// Time between polls while the battery answers.
    pub fn normal_interval(&self) -> SignedDuration {
        let is_old = self.firmware().is_known() && !self.firmware().has_full_api();
        match self.poll_interval_seconds {
            0 if is_old => DEFAULT_INTERVAL_OF_OLD_FIRMWARE,
            // More frequent requests can make the firmware unstable.
            seconds => SignedDuration::from_secs(seconds.into()).max(DEFAULT_INTERVAL),
        }
    }

    /// Time to wait before [`Self::begin_poll`] returns a job. `None` while there is nothing to wait for.
    pub fn time_to_next_poll(&self, now: Now) -> Option<SignedDuration> {
        let next = self.next_poll.filter(|_| !self.state.is_busy)?;
        Some(next.duration_since(now.utc).max(SignedDuration::ZERO))
    }

    /// Starts a poll if it is due. The result has to come back to [`Self::finish_poll`].
    pub fn begin_poll(&mut self, now: Now) -> Option<PollJob> {
        if self.time_to_next_poll(now)?.is_positive() {
            return None;
        }
        self.next_poll = None;
        self.state.is_busy = true;

        let station = &self.station;
        let is_search_due =
            self.state.failure_count >= FAILURES_BEFORE_SEARCH && is_due(self.last_search, SEARCH_INTERVAL, now);
        let search = (station.host.is_empty() || is_search_due).then(|| Search {
            mac: station.mac.clone(),
            known_macs: Vec::new(),
            port: station.port,
        });
        let job = PollJob {
            endpoint: endpoint(station),
            expected_mac: station.mac.clone(),
            firmware: self.firmware(),
            read_device: !self.firmware().is_known() || is_due(self.last_device_check, DEVICE_CHECK_INTERVAL, now),
            // Every request that is not needed is a load on the battery.
            read_solar: self.shows_solar() && self.model().has_solar_inputs() && is_daytime(now),
            read_mode: is_due(self.last_mode_check, MODE_CHECK_INTERVAL, now),
            search,
        };
        if job.search.is_some() {
            self.last_search = Some(now.utc);
        }
        Some(job)
    }

    /// Takes the result of a poll and returns what happened.
    pub fn finish_poll(&mut self, report: PollReport, now: Now) -> Vec<Event> {
        self.state.is_busy = false;
        self.requests.record(&report.calls);
        if let Some(found) = report.found.first() {
            // Keep the address even if the battery stops answering now.
            self.station.host = found.endpoint.ip().to_string();
        }
        match report.result {
            Ok(result) => {
                self.state.error = None;
                self.state.failure_count = 0;
                let (events, needs_confirmation) = self.apply(result, now);
                self.schedule(
                    if needs_confirmation {
                        CONFIRMATION_DELAY
                    } else {
                        self.interval()
                    },
                    now,
                );
                events
            }
            Err(error) => {
                log::info!("Poll failed: {error}");
                self.state.error = Some(error);
                self.state.failure_count += 1;
                self.schedule(self.interval(), now);
                Vec::new()
            }
        }
    }

    /// Starts a command. Returns `None` if the battery is busy or its address is not known.
    pub fn begin_command(&mut self, command: Command) -> Option<CommandJob> {
        let endpoint = endpoint(&self.station).ok().filter(|_| !self.state.is_busy)?;
        self.state.is_busy = true;
        Some(CommandJob { endpoint, command })
    }

    /// Takes the result of a command.
    pub fn finish_command(&mut self, command: &Command, result: &Result<(), BatteryError>, now: Now) {
        self.state.is_busy = false;
        if result.is_ok() {
            match command {
                Command::SetMode(_) => {}
                Command::SetDischargeDepth(percent) => self.apply_discharge_depth(*percent),
                Command::SetLed(is_on) => self.state.is_led_on = Some(*is_on),
            }
        }
        self.last_mode_check = None; // see what the battery makes of it
        self.schedule(DELAY_AFTER_COMMAND, now);
    }

    /// Polls now, unless the values are fresh. Works during a pause too, and the pause stays on.
    pub fn refresh(&mut self, now: Now) {
        let is_fresh = self
            .state
            .reading
            .as_ref()
            .is_some_and(|reading| elapsed(reading.time, now.local) < MINIMUM_REFRESH_AGE);
        if !self.state.is_busy && !is_fresh {
            self.last_mode_check = None;
            self.next_poll = Some(now.utc);
        }
    }

    /// Gives the network time to come back after the computer wakes up.
    pub fn resume_after(&mut self, delay: SignedDuration, now: Now) {
        self.state.failure_count = 0;
        self.schedule(delay, now);
    }

    /// Stops regular polling.
    pub fn pause(&mut self) {
        self.state.is_paused = true;
        self.next_poll = None;
    }

    /// Changes the interval and ends a pause.
    pub fn set_interval(&mut self, seconds: u32, now: Now) {
        self.poll_interval_seconds = seconds;
        self.state.is_paused = false;
        let delay = if self.state.reading.is_none() {
            SignedDuration::ZERO
        } else {
            self.interval()
        };
        self.schedule(delay, now);
    }

    /// Connects to another address, or searches for the battery if it is empty.
    pub fn change_address(&mut self, host: &str, now: Now) {
        let mac = std::mem::take(&mut self.station.mac);
        if !mac.is_empty() {
            self.replaced_mac = Some(mac);
        }
        host.clone_into(&mut self.station.host);
        self.station.firmware = 0;
        self.last_search = None;
        self.state.reading = None;
        self.state.error = None;
        self.state.failure_count = 0;
        self.schedule(SignedDuration::ZERO, now);
    }

    fn schedule(&mut self, delay: SignedDuration, now: Now) {
        self.next_poll = (!self.state.is_paused).then(|| now.utc.saturating_add(delay).unwrap_or(now.utc));
    }

    fn apply(&mut self, result: PollResult, now: Now) -> (Vec<Event>, bool) {
        let PollResult {
            mut reading,
            device,
            system,
        } = result;
        let mut events = Vec::new();
        if let Some(device) = device {
            self.last_device_check = Some(now.utc);
            events.extend(self.apply_device(device, now));
        }
        if let Some(system) = system {
            if let Some(percent) = system.discharge_depth {
                self.apply_discharge_depth(percent);
            }
            self.state.is_led_on = system.is_led_on.or(self.state.is_led_on);
        }
        if let Some(mode) = &reading.mode {
            self.last_mode_check = Some(now.utc);
            let previous = self.state.mode.replace(mode.clone());
            events.extend(
                previous
                    .filter(|old| old != mode)
                    .map(|old| Event::ModeChanged(old, mode.clone())),
            );
        } else {
            reading.mode.clone_from(&self.state.mode);
        }

        if reading.is_full() {
            self.station.last_full_charge = Some(now.utc);
        }
        if let Some(previous) = self.history.readings().last()
            && is_jump(previous, &reading, reading.capacity_wh)
        {
            events.push(Event::ChargeJumped(previous.charge_percent, reading.charge_percent));
        }
        self.history.add(reading.clone());

        let thresholds = Thresholds {
            reserve: self.station.reserve_percent,
            low: self.station.low_percent,
            critical: self.station.critical_percent,
        };
        let update = self.tracker.track(&reading, thresholds);
        events.extend(update.events);
        self.state.reading = Some(reading);
        (events, update.needs_confirmation)
    }

    fn apply_device(&mut self, device: DeviceInfo, now: Now) -> Option<Event> {
        if !device.mac.is_empty()
            && let Some(replaced) = self.replaced_mac.take()
            && !device.has_mac(&replaced)
        {
            self.forget_battery(&replaced, now);
        }
        let previous = self.firmware();
        let current = device.firmware;
        self.station.firmware = current.0;
        if !device.mac.is_empty() {
            self.station.mac = device.mac;
        }
        if !device.model.name().is_empty() {
            device.model.name().clone_into(&mut self.station.device_name);
        }
        (previous.is_known() && previous != current).then_some(Event::FirmwareUpdated(previous, current))
    }

    /// Starts the history from scratch and renames its file.
    pub fn archive_history(&mut self, now: Now) {
        let mac = if self.station.mac.is_empty() {
            "unknown"
        } else {
            &self.station.mac
        };
        self.history.archive(mac, now.local);
    }

    fn forget_battery(&mut self, mac: &str, now: Now) {
        self.history.archive(mac, now.local);
        self.station.last_full_charge = None;
        self.tracker = PowerTracker::default();
        self.state.mode = None;
        self.state.discharge_depth = None;
        self.state.is_led_on = None;
    }

    fn apply_discharge_depth(&mut self, percent: u8) {
        self.state.discharge_depth = Some(percent);
        self.station.reserve_percent = 100 - percent.min(100);
    }
}

fn endpoint(station: &Station) -> Result<SocketAddrV4, BatteryError> {
    if station.host.is_empty() {
        return Err(BatteryError::NotFound);
    }
    let address: Ipv4Addr = station.host.parse().map_err(|_| BatteryError::InvalidAddress)?;
    Ok(SocketAddrV4::new(address, station.port))
}

fn is_due(last: Option<Timestamp>, interval: SignedDuration, now: Now) -> bool {
    last.is_none_or(|last| now.utc.duration_since(last) >= interval)
}

fn is_daytime(now: Now) -> bool {
    (5..22).contains(&now.local.hour())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::FoundBattery;
    use crate::testing::{now, reading};

    fn monitor() -> Monitor {
        let station = Station {
            host: "192.0.2.5".into(),
            mac: "aabbcc".into(),
            device_name: "VenusA".into(),
            firmware: 151,
            ..Station::default()
        };
        Monitor::new(station, 0, History::default(), now(0.0))
    }

    fn device(mac: &str, firmware: u32) -> DeviceInfo {
        DeviceInfo {
            model: Model::new("VenusA"),
            firmware: Firmware(firmware),
            mac: mac.into(),
        }
    }

    fn success(reading: Reading, device: Option<DeviceInfo>) -> PollReport {
        PollReport {
            found: vec![],
            result: Ok(PollResult {
                reading,
                device,
                system: None,
            }),
            calls: vec![],
        }
    }

    fn failure() -> PollReport {
        PollReport {
            found: vec![],
            result: Err(BatteryError::NoReply),
            calls: vec![],
        }
    }

    /// Polls as soon as it is due and returns the time of the poll in minutes.
    fn poll(monitor: &mut Monitor, minute: f64, report: PollReport) -> (f64, PollJob, Vec<Event>) {
        let wait = monitor.time_to_next_poll(now(minute)).expect("a scheduled poll");
        let minute = minute + wait.as_secs_f64() / 60.0;
        let job = monitor.begin_poll(now(minute)).expect("a job");
        assert!(monitor.state().is_busy);
        let events = monitor.finish_poll(report, now(minute));
        (minute, job, events)
    }

    #[test]
    fn the_battery_is_polled_once_a_minute() {
        let mut monitor = monitor();
        poll(&mut monitor, 0.0, success(reading(0.0, 70.0).load(100.0), None));
        assert_eq!(monitor.begin_poll(now(0.9)), None);
        assert!(monitor.begin_poll(now(1.0)).is_some());
        assert_eq!(monitor.begin_poll(now(5.0)), None, "one poll at a time");
    }

    #[test]
    fn a_shorter_interval_is_not_possible() {
        let mut monitor = monitor();
        for (seconds, expected) in [(0, 60), (30, 60), (300, 300)] {
            monitor.set_interval(seconds, now(0.0));
            assert_eq!(monitor.interval().as_secs(), expected);
        }
    }

    #[test]
    fn nothing_is_asked_without_a_need() {
        let mut monitor = monitor();
        let ups = || Reading {
            mode: Some(Mode::Ups),
            ..reading(0.0, 70.0).load(100.0)
        };
        let (_, first, _) = poll(&mut monitor, 0.0, success(ups(), Some(device("aabbcc", 151))));
        assert!(first.read_device && first.read_mode && first.read_solar && first.search.is_none());
        monitor.station_mut().show_solar = Some(false);
        let (_, second, _) = poll(&mut monitor, 0.0, success(reading(1.0, 70.0).load(100.0), None));
        assert!(!second.read_device && !second.read_mode && !second.read_solar);
        assert_eq!(
            monitor.history().readings()[1].mode,
            Some(Mode::Ups),
            "the known mode is kept"
        );
        let (_, later, _) = poll(&mut monitor, 5.0, failure());
        assert!(later.read_mode);
    }

    #[test]
    fn failures_make_the_interval_longer_until_the_battery_answers() {
        let mut monitor = monitor();
        let mut minute = 0.0;
        let intervals: Vec<i64> = (0..6)
            .map(|_| {
                minute = poll(&mut monitor, minute, failure()).0;
                monitor.interval().as_secs()
            })
            .collect();
        assert_eq!(intervals, [60, 120, 240, 480, 600, 600]);
        assert_eq!(monitor.state().error, Some(BatteryError::NoReply));
        assert!(monitor.is_stale(now(minute)));

        minute = poll(
            &mut monitor,
            minute,
            success(reading(minute + 10.0, 70.0).load(100.0), None),
        )
        .0;
        assert!(!monitor.is_stale(now(minute)));
        assert_eq!((monitor.state().failure_count, &monitor.state().error), (0, &None));
    }

    #[test]
    fn the_battery_is_searched_for_after_three_failures() {
        let mut monitor = monitor();
        let mut minute = 0.0;
        for _ in 0..3 {
            let (at, job, _) = poll(&mut monitor, minute, failure());
            assert_eq!(job.search, None);
            minute = at;
        }
        let found = PollReport {
            found: vec![FoundBattery {
                endpoint: "192.0.2.77:30000".parse().expect("an address"),
                device: DeviceInfo {
                    model: Model::new("VenusA"),
                    firmware: Firmware(151),
                    mac: "aabbcc".into(),
                },
            }],
            ..failure()
        };
        let (at, job, _) = poll(&mut monitor, minute, found);
        assert_eq!(
            job.search,
            Some(Search {
                mac: "aabbcc".into(),
                known_macs: vec![],
                port: 30000
            })
        );
        assert_eq!(monitor.station().host, "192.0.2.77");
        let (_, job, _) = poll(&mut monitor, at, failure());
        assert_eq!(job.search, None, "not more often than every ten minutes");
        assert_eq!(
            job.endpoint.map(|endpoint| endpoint.to_string()),
            Ok("192.0.2.77:30000".into())
        );
    }

    #[test]
    fn the_interval_depends_on_the_firmware_and_the_choice() {
        for (firmware, seconds, expected) in [
            (151, 0, 60),
            (0, 0, 60),
            (148, 0, 120),
            (148, 60, 60),
            (151, 30, 60),
            (151, 300, 300),
        ] {
            let mut monitor = monitor();
            monitor.station_mut().firmware = firmware;
            monitor.set_interval(seconds, now(0.0));
            assert_eq!(monitor.interval().as_secs(), expected, "{firmware}, {seconds}");
        }
    }

    #[test]
    fn a_missing_or_wrong_address_is_explained() {
        for (host, is_searched, expected) in [
            ("", true, BatteryError::NotFound),
            ("not an address", false, BatteryError::InvalidAddress),
        ] {
            let mut monitor = monitor();
            monitor.station_mut().host = host.into();
            let job = monitor.begin_poll(now(0.0)).expect("a job");
            assert_eq!((job.search.is_some(), job.endpoint), (is_searched, Err(expected)));
        }
    }

    #[test]
    fn new_firmware_mode_and_a_jump_are_reported() {
        let mut monitor = monitor();
        let first = Reading {
            mode: Some(Mode::Ups),
            ..reading(0.0, 43.0).load(130.0)
        };
        poll(&mut monitor, 0.0, success(first, Some(device("aabbcc", 151))));
        let second = Reading {
            mode: Some(Mode::Manual),
            ..reading(1.0, 4.0).load(130.0)
        };
        let (_, _, events) = poll(&mut monitor, 1.0, success(second, Some(device("aabbcc", 152))));
        let expected = [
            Event::FirmwareUpdated(Firmware(151), Firmware(152)),
            Event::ModeChanged(Mode::Ups, Mode::Manual),
            Event::ChargeJumped(43.0, 4.0),
            Event::ChargeCritical(4.0),
        ];
        assert_eq!(events, expected);
    }

    #[test]
    fn a_change_of_the_power_source_is_checked_sooner() {
        let mut monitor = monitor();
        poll(
            &mut monitor,
            0.0,
            success(reading(0.0, 70.0).grid(-500.0).load(100.0), None),
        );
        poll(&mut monitor, 0.0, success(reading(1.0, 70.0).load(100.0), None));
        assert_eq!(monitor.time_to_next_poll(now(1.0)), Some(CONFIRMATION_DELAY));
        let (_, _, events) = poll(&mut monitor, 1.0, success(reading(1.25, 70.0).load(100.0), None));
        assert_eq!(events, [Event::OutageStarted(70.0)]);
    }

    #[test]
    fn another_battery_starts_a_new_history() {
        for (mac, expected_readings) in [("aabbcc", 2), ("ddeeff", 1)] {
            let mut monitor = monitor();
            poll(&mut monitor, 0.0, success(reading(0.0, 70.0).load(100.0), None));
            monitor.change_address("192.0.2.9", now(0.5));
            let station = monitor.station();
            assert_eq!((station.host.as_str(), station.mac.as_str()), ("192.0.2.9", ""));
            poll(
                &mut monitor,
                0.5,
                success(reading(0.5, 70.0).load(100.0), Some(device(mac, 151))),
            );
            assert_eq!(monitor.history().readings().len(), expected_readings, "{mac}");
            assert_eq!(monitor.station().mac, mac);
        }
    }

    #[test]
    fn a_command_changes_the_state_only_if_it_succeeds() {
        let command = Command::SetDischargeDepth(70);
        for (result, depth, reserve) in [(Ok(()), Some(70), 30), (Err(BatteryError::NoReply), None, 12)] {
            let mut monitor = monitor();
            poll(&mut monitor, 0.0, success(reading(0.0, 70.0), None));
            assert!(monitor.begin_command(command.clone()).is_some());
            assert_eq!(monitor.begin_command(command.clone()), None, "one task at a time");
            monitor.finish_command(&command, &result, now(0.1));
            assert_eq!(monitor.state().discharge_depth, depth);
            assert_eq!(monitor.station().reserve_percent, reserve);
            assert_eq!(monitor.time_to_next_poll(now(0.1)), Some(DELAY_AFTER_COMMAND));
            assert!(monitor.begin_poll(now(0.2)).expect("a job").read_mode);
        }
    }

    #[test]
    fn a_pause_stops_regular_polls_but_not_a_refresh() {
        let mut monitor = monitor();
        poll(&mut monitor, 0.0, success(reading(0.0, 70.0).load(100.0), None));
        monitor.pause();
        assert_eq!(monitor.time_to_next_poll(now(60.0)), None);
        monitor.refresh(now(0.1));
        assert_eq!(monitor.time_to_next_poll(now(0.1)), None, "the values are fresh");
        monitor.refresh(now(60.0));
        poll(&mut monitor, 60.0, success(reading(60.0, 70.0).load(100.0), None));
        assert_eq!(monitor.time_to_next_poll(now(60.0)), None);
        monitor.set_interval(120, now(60.0));
        assert_eq!(monitor.time_to_next_poll(now(60.0)), Some(SignedDuration::from_mins(2)));
    }
}
