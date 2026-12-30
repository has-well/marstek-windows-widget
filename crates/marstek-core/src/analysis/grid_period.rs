//! The latest time without interruption on grid power.

use jiff::{SignedDuration, civil::DateTime};

use super::MAX_GAP;
use crate::{
    clock::{elapsed, elapsed_hours, hours},
    reading::Reading,
};

/// During a longer gap a drop of the charge means that the power was out.
const MAX_DROP_DURING_GAP_PERCENT: f64 = 2.0;

/// The latest period on grid power and how much was charged.
#[derive(Debug, Clone, PartialEq)]
pub struct GridPeriod {
    /// When grid power came back.
    pub start: DateTime,
    /// Last reading on grid power.
    pub end: DateTime,
    /// Whether the period goes on now.
    pub is_active: bool,
    /// Whether the start was seen or could be restored.
    pub is_start_known: bool,
    /// Whether the start was restored from the counter of the battery.
    pub is_start_estimated: bool,
    /// Charge at the start.
    pub start_percent: f64,
    /// Charge at the end.
    pub end_percent: f64,
    /// Energy taken from the grid.
    pub grid_wh: f64,
    /// Energy used by the load.
    pub load_wh: f64,
    /// Energy that went into the battery.
    pub battery_wh: f64,
}

struct Origin<'a> {
    reading: &'a Reading,
    start: DateTime,
    is_known: bool,
    is_estimated: bool,
}

impl GridPeriod {
    /// Finds the latest period, if the history has any.
    pub fn find_latest(readings: &[Reading]) -> Option<Self> {
        let last = readings.iter().rposition(Reading::is_on_grid)?;
        let mut first = last;
        while first > 0 && readings[first - 1].is_on_grid() && !is_unseen_outage(&readings[first - 1], &readings[first])
        {
            first -= 1;
        }

        let period = &readings[first..=last];
        let end = &readings[last];
        let origin = find_origin(first.checked_sub(1).map(|index| &readings[index]), period);
        let duration = elapsed_hours(origin.start, end.time);
        let grid_wh = sum_grid_import(origin.reading, period);
        let supplied_wh = grid_wh + average(period, |r| r.solar_watts) * duration;
        let load_wh = supplied_wh.min(average(period, |r| r.load_watts) * duration);
        Some(Self {
            start: origin.start,
            end: end.time,
            is_active: last + 1 == readings.len(),
            is_start_known: origin.is_known,
            is_start_estimated: origin.is_estimated,
            start_percent: origin.reading.charge_percent,
            end_percent: end.charge_percent,
            grid_wh,
            load_wh,
            battery_wh: supplied_wh - load_wh,
        })
    }

    /// Change of the charge.
    pub fn charged_percent(&self) -> f64 {
        self.end_percent - self.start_percent
    }

    /// Length of the period.
    pub fn duration(&self) -> SignedDuration {
        elapsed(self.start, self.end)
    }
}

fn is_unseen_outage(before: &Reading, after: &Reading) -> bool {
    elapsed(before.time, after.time) > MAX_GAP
        && after.charge_percent < before.charge_percent - MAX_DROP_DURING_GAP_PERCENT
}

fn find_origin<'a>(previous: Option<&'a Reading>, period: &'a [Reading]) -> Origin<'a> {
    let start = &period[0];
    let unseen = Origin {
        reading: start,
        start: start.time,
        is_known: false,
        is_estimated: false,
    };
    let Some(previous) = previous else { return unseen };
    if elapsed(previous.time, start.time) <= MAX_GAP {
        return Origin {
            reading: previous,
            start: start.time,
            is_known: true,
            is_estimated: false,
        };
    }
    if previous.is_on_grid() {
        return unseen;
    }

    // The widget did not see the start: restore it from the counter of the battery.
    let next = period.iter().position(|reading| reading.grid_import_total_wh.is_some());
    let (Some(before), Some(next)) = (previous.grid_import_total_wh, next) else {
        return unseen;
    };
    let imported = period[next].grid_import_total_wh.unwrap_or_default() - before;
    if imported < 0.0 {
        return unseen;
    }
    let import_watts = average(&period[..=next], Reading::grid_import_watts);
    let ago = SignedDuration::from_secs_f64(imported / import_watts * 3600.0);
    let estimate = period[next].time.saturating_sub(ago).clamp(previous.time, start.time);
    Origin {
        reading: previous,
        start: estimate,
        is_known: true,
        is_estimated: true,
    }
}

/// Prefers the counter of the battery. Between its values the measured power is used.
fn sum_grid_import(origin: &Reading, period: &[Reading]) -> f64 {
    let mut total = 0.0;
    let mut since_last_counter = 0.0;
    let mut counter = origin.grid_import_total_wh;
    let mut previous = origin;
    for current in period {
        let step = elapsed(previous.time, current.time);
        if step <= MAX_GAP {
            since_last_counter +=
                f64::midpoint(previous.grid_import_watts(), current.grid_import_watts()) * hours(step);
        }
        if let Some(value) = current.grid_import_total_wh {
            total += match counter {
                None => since_last_counter,
                Some(known) if value >= known => value - known,
                Some(_) => value, // the counter was reset
            };
            counter = Some(value);
            since_last_counter = 0.0;
        }
        previous = current;
    }
    total + since_last_counter
}

fn average(readings: &[Reading], value: impl Fn(&Reading) -> f64) -> f64 {
    readings.iter().map(value).sum::<f64>() / readings.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{assert_close, at, reading};

    #[test]
    fn a_seen_start_counts_from_the_last_reading_on_battery() {
        let period = GridPeriod::find_latest(&[
            reading(0.0, 20.0).load(100.0).counter(1000.0),
            reading(5.0, 21.0).grid(-1000.0).load(100.0).counter(1080.0),
            reading(10.0, 25.0).grid(-1000.0).load(100.0).counter(1160.0),
        ])
        .expect("a period");
        assert!(period.is_active && period.is_start_known && !period.is_start_estimated);
        assert_close(period.charged_percent(), 5.0);
        assert_close(period.grid_wh, 160.0);
        assert_close(period.load_wh + period.battery_wh, 160.0);
    }

    #[test]
    fn an_unseen_start_is_restored_from_the_counter() {
        let period = GridPeriod::find_latest(&[
            reading(0.0, 20.0).load(100.0).counter(1000.0),
            reading(120.0, 60.0).grid(-1000.0).load(100.0).counter(2000.0),
            reading(121.0, 60.0).grid(-1000.0).load(100.0).counter(2016.0),
        ])
        .expect("a period");
        assert!(period.is_start_known && period.is_start_estimated);
        assert!(elapsed(at(60.0), period.start).abs() < SignedDuration::from_secs(1));
        assert_close(period.grid_wh, 1016.0);
        assert_close(period.charged_percent(), 40.0);
    }

    #[test]
    fn a_counter_reset_does_not_spoil_the_sum() {
        let period = GridPeriod::find_latest(&[
            reading(0.0, 20.0).load(100.0).counter(1000.0),
            reading(5.0, 21.0).grid(-1000.0).counter(1080.0),
            reading(10.0, 22.0).grid(-1000.0).counter(50.0),
        ]);
        assert_close(period.expect("a period").grid_wh, 130.0);
    }

    #[test]
    fn power_is_used_without_a_counter() {
        let period = GridPeriod::find_latest(&[
            reading(0.0, 20.0).load(100.0),
            reading(3.0, 21.0).grid(-1200.0),
            reading(6.0, 22.0).grid(-1200.0),
        ]);
        assert_close(period.expect("a period").grid_wh, 90.0);
    }

    #[test]
    fn an_outage_during_a_gap_starts_a_new_period() {
        let period = GridPeriod::find_latest(&[
            reading(0.0, 80.0).grid(-900.0),
            reading(60.0, 60.0).grid(-900.0),
            reading(61.0, 61.0).grid(-900.0),
        ])
        .expect("a period");
        assert_eq!((period.start, period.is_start_known), (at(60.0), false));
    }

    #[test]
    fn there_is_no_period_without_the_grid() {
        assert_eq!(GridPeriod::find_latest(&[reading(0.0, 20.0).load(100.0)]), None);
    }
}
