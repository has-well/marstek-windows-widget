//! The current time, passed to the logic as a value so that tests do not have to wait.

use jiff::{SignedDuration, Timestamp, ZonedDateTime, civil::DateTime};

/// One moment, in both forms the program needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Now {
    /// For intervals and schedules: does not jump when clocks change.
    pub utc: Timestamp,
    /// For people and for the history file.
    pub local: DateTime,
}

impl Now {
    /// Reads the system clock.
    pub fn current() -> Self {
        let now = ZonedDateTime::now();
        Self {
            utc: now.timestamp(),
            local: now.datetime(),
        }
    }
}

/// Time from `start` to `end`, negative if `end` is earlier.
pub fn elapsed(start: DateTime, end: DateTime) -> SignedDuration {
    end.duration_since(start)
}

/// Hours from `start` to `end`.
pub fn elapsed_hours(start: DateTime, end: DateTime) -> f64 {
    hours(elapsed(start, end))
}

/// Length of a duration in hours.
pub fn hours(duration: SignedDuration) -> f64 {
    duration.as_secs_f64() / 3600.0
}
