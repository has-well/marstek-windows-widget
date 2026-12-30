//! Notices outages, the return of power and low charge.

use jiff::civil::DateTime;

use crate::{
    battery::{Firmware, Mode},
    reading::{PowerSource, Reading},
};

/// Something the user may want to know about.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The battery has new firmware.
    FirmwareUpdated(Firmware, Firmware),
    /// The operating mode changed.
    ModeChanged(Mode, Mode),
    /// The percentage changed more than energy can explain.
    ChargeJumped(f64, f64),
    /// The load switched to the battery.
    OutageStarted(f64),
    /// Power from the grid is back.
    GridRestored(f64),
    /// First warning about low charge.
    ChargeLow(f64),
    /// Second warning about low charge.
    ChargeCritical(f64),
    /// This computer runs from its own battery.
    ComputerPowerLost,
    /// External power of this computer is back after so many seconds.
    ComputerPowerRestored(i64),
}

/// Levels of charge that matter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thresholds {
    /// The battery cuts power to the load.
    pub reserve: u8,
    /// First warning.
    pub low: u8,
    /// Second warning.
    pub critical: u8,
}

/// Result of one reading.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Update {
    /// What happened.
    pub events: Vec<Event>,
    /// The source of power seems to have changed: one more reading is needed to be sure.
    pub needs_confirmation: bool,
}

/// Follows the source of power and the charge from reading to reading.
#[derive(Debug, Default)]
pub struct PowerTracker {
    confirmed: PowerSource,
    candidate: PowerSource,
    is_low_reported: bool,
    is_critical_reported: bool,
    since: Option<DateTime>,
}

impl PowerTracker {
    /// The charge has to rise this much before a warning can repeat.
    const REARM_PERCENT: f64 = 3.0;

    /// When the source of power changed, if it was seen.
    pub fn since(&self) -> Option<DateTime> {
        self.since
    }

    /// Takes the next reading into account.
    pub fn track(&mut self, reading: &Reading, thresholds: Thresholds) -> Update {
        let mut update = Update::default();
        self.track_source(reading, thresholds, &mut update);
        self.track_charge(reading, thresholds, &mut update.events);
        update
    }

    fn track_source(&mut self, reading: &Reading, thresholds: Thresholds, update: &mut Update) {
        let source = self.source(reading, thresholds);
        if source == PowerSource::Unknown || source == self.confirmed {
            self.candidate = PowerSource::Unknown;
            return;
        }
        if self.confirmed == PowerSource::Unknown {
            self.confirmed = source; // first reading after the start
            return;
        }
        if self.candidate != source {
            self.candidate = source;
            update.needs_confirmation = true;
            return;
        }

        self.confirmed = source;
        self.candidate = PowerSource::Unknown;
        self.since = Some(reading.time);
        if source == PowerSource::Grid {
            update.events.push(Event::GridRestored(reading.charge_percent));
        } else if matches!(reading.mode, None | Some(Mode::Ups | Mode::Manual)) {
            // In the other modes the battery feeds the load by its own decision.
            update.events.push(Event::OutageStarted(reading.charge_percent));
            // This event already tells the charge, so a second notification is not needed.
            self.is_low_reported |= reading.charge_percent <= f64::from(thresholds.low);
            self.is_critical_reported |= reading.charge_percent <= f64::from(thresholds.critical);
        }
    }

    fn source(&self, reading: &Reading, thresholds: Thresholds) -> PowerSource {
        match reading.power_source() {
            PowerSource::Solar => PowerSource::Battery,
            // Empty and taking nothing from the grid at the start: the power is out, wait for it to return.
            PowerSource::Unknown
                if self.confirmed == PowerSource::Unknown
                    && reading.charge_percent <= f64::from(thresholds.reserve) =>
            {
                PowerSource::Battery
            }
            source => source,
        }
    }

    fn track_charge(&mut self, reading: &Reading, thresholds: Thresholds, events: &mut Vec<Event>) {
        let charge = reading.charge_percent;
        let (low, critical) = (f64::from(thresholds.low), f64::from(thresholds.critical));
        self.is_low_reported &= charge <= low + Self::REARM_PERCENT;
        self.is_critical_reported &= charge <= critical + Self::REARM_PERCENT;
        if self.confirmed != PowerSource::Battery || !reading.is_discharging() {
            return;
        }
        if charge <= critical && !self.is_critical_reported {
            self.is_critical_reported = true;
            self.is_low_reported = true;
            events.push(Event::ChargeCritical(charge));
        } else if charge <= low && !self.is_low_reported {
            self.is_low_reported = true;
            events.push(Event::ChargeLow(charge));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{at, reading};

    const THRESHOLDS: Thresholds = Thresholds {
        reserve: 12,
        low: 30,
        critical: 20,
    };

    #[test]
    fn an_outage_is_reported_only_after_the_second_reading() {
        let mut tracker = PowerTracker::default();
        assert_eq!(
            tracker.track(&reading(0.0, 80.0).grid(-200.0).load(150.0), THRESHOLDS),
            Update::default()
        );
        let first = tracker.track(&reading(1.0, 80.0).load(150.0), THRESHOLDS);
        assert_eq!(
            first,
            Update {
                events: vec![],
                needs_confirmation: true
            }
        );
        let second = tracker.track(&reading(2.0, 80.0).load(150.0), THRESHOLDS);
        assert_eq!(
            second,
            Update {
                events: vec![Event::OutageStarted(80.0)],
                needs_confirmation: false
            }
        );
        assert_eq!(tracker.since(), Some(at(2.0)));
    }

    #[test]
    fn a_single_odd_reading_is_ignored() {
        let mut tracker = PowerTracker::default();
        let on_grid = reading(0.0, 80.0).grid(-200.0).load(150.0);
        tracker.track(&on_grid, THRESHOLDS);
        tracker.track(&reading(1.0, 80.0).load(150.0), THRESHOLDS);
        assert_eq!(tracker.track(&on_grid, THRESHOLDS), Update::default());
        let again = tracker.track(&reading(3.0, 80.0).load(150.0), THRESHOLDS);
        assert_eq!(
            again,
            Update {
                events: vec![],
                needs_confirmation: true
            }
        );
    }

    #[test]
    fn low_charge_is_reported_once() {
        let mut tracker = PowerTracker::default();
        let events: Vec<Event> = [32.0, 30.0, 29.0, 20.0, 19.0]
            .into_iter()
            .flat_map(|charge| tracker.track(&reading(0.0, charge).load(150.0), THRESHOLDS).events)
            .collect();
        assert_eq!(events, [Event::ChargeLow(30.0), Event::ChargeCritical(20.0)]);
    }

    #[test]
    fn the_return_of_power_is_noticed_after_a_start_with_an_empty_battery() {
        let mut tracker = PowerTracker::default();
        tracker.track(&reading(0.0, 4.0), THRESHOLDS);
        tracker.track(&reading(1.0, 4.0).grid(-900.0), THRESHOLDS);
        let update = tracker.track(&reading(2.0, 5.0).grid(-900.0), THRESHOLDS);
        assert_eq!(update.events, [Event::GridRestored(5.0)]);
    }

    #[test]
    fn a_change_of_source_in_automatic_mode_is_not_an_outage() {
        let mut tracker = PowerTracker::default();
        tracker.track(&reading(0.0, 80.0).grid(-200.0).load(150.0), THRESHOLDS);
        let on_battery = Reading {
            mode: Some(Mode::Auto),
            ..reading(1.0, 80.0).load(150.0)
        };
        tracker.track(&on_battery, THRESHOLDS);
        assert_eq!(tracker.track(&on_battery, THRESHOLDS).events, []);
    }
}
