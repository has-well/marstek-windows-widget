//! Helpers shared by the tests.

use jiff::{SignedDuration, civil::DateTime, tz::TimeZone};

use crate::{clock::Now, reading::Reading};

pub const CAPACITY: f64 = 2000.0;

pub fn at(minute: f64) -> DateTime {
    let start = jiff::civil::date(2026, 1, 15).at(12, 0, 0, 0);
    start.saturating_add(SignedDuration::from_secs_f64(minute * 60.0))
}

/// The tests run in UTC, whatever the time zone of the computer is.
pub fn now(minute: f64) -> Now {
    let local = at(minute);
    Now {
        utc: local
            .to_zoned_datetime(TimeZone::UTC)
            .expect("a valid time")
            .timestamp(),
        local,
    }
}

pub fn reading(minute: f64, charge_percent: f64) -> Reading {
    Reading {
        time: at(minute),
        charge_percent,
        capacity_wh: CAPACITY,
        ..Reading::default()
    }
}

impl Reading {
    /// Power taken from the grid.
    #[must_use]
    pub fn grid(self, grid_watts: f64) -> Self {
        Self { grid_watts, ..self }
    }

    /// Power of the load.
    #[must_use]
    pub fn load(self, load_watts: f64) -> Self {
        Self { load_watts, ..self }
    }

    /// Total energy taken from the grid.
    #[must_use]
    pub fn counter(self, total_wh: f64) -> Self {
        Self {
            grid_import_total_wh: Some(total_wh),
            ..self
        }
    }
}

pub fn assert_close(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-6, "{actual} is not {expected}");
}
