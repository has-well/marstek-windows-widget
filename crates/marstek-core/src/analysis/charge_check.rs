//! Compares the reported percentage with the energy that passed through the battery.

use jiff::SignedDuration;

use super::{MAX_GAP, energy::DISCHARGE_EFFICIENCY};
use crate::{
    clock::{elapsed, elapsed_hours, hours},
    reading::{NOISE_WATTS, Reading},
};

const JUMP_TOLERANCE_PERCENT: f64 = 3.0;
const POWER_MARGIN: f64 = 1.5;
const POWER_MARGIN_WATTS: f64 = 100.0;
const LARGE_CAPACITY_WH: f64 = 4000.0;
const MAX_POWER_WATTS: f64 = 1500.0;
const LARGE_MODEL_MAX_POWER_WATTS: f64 = 2500.0;
const JUMP_WINDOW: SignedDuration = SignedDuration::from_hours(24);

/// A change of the percentage that energy cannot explain.
#[derive(Debug, Clone, PartialEq)]
pub struct ChargeJump {
    /// Last reading before the jump.
    pub before: Reading,
    /// First reading after the jump.
    pub after: Reading,
}

/// Result of the comparison.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChargeCheck {
    /// Latest jump within a day.
    pub jump: Option<ChargeJump>,
    /// Change of the reported percentage.
    pub actual_percent: f64,
    /// Change that follows from the energy.
    pub expected_percent: f64,
    /// Time covered by the comparison.
    pub span: SignedDuration,
}

impl ChargeCheck {
    /// The charge has to change this much before the comparison means anything.
    pub const REQUIRED_PERCENT: f64 = 10.0;
    const RELATIVE_TOLERANCE: f64 = 0.25;
    const MINIMUM_TOLERANCE_PERCENT: f64 = 3.0;

    /// Checks the latest uninterrupted run of charging or discharging.
    pub fn analyze(readings: &[Reading], capacity_wh: f64) -> Self {
        let Some(last) = readings.last().filter(|_| capacity_wh > 0.0) else {
            return Self::default();
        };
        let mut stored = 0.0;
        let mut start = last;
        for pair in readings.windows(2).rev() {
            let [before, after] = pair else { continue };
            if !is_same_run(before, after, last, capacity_wh) {
                break;
            }
            let output = f64::midpoint(before.battery_output_watts(), after.battery_output_watts());
            stored += stored_wh(output, elapsed(before.time, after.time));
            start = before;
        }
        Self {
            jump: find_latest_jump(readings, last, capacity_wh),
            actual_percent: last.charge_percent - start.charge_percent,
            expected_percent: stored / capacity_wh * 100.0,
            span: elapsed(start.time, last.time),
        }
    }

    /// Whether the charge has changed enough for a verdict.
    pub fn is_ready(&self) -> bool {
        self.actual_percent.abs() >= Self::REQUIRED_PERCENT || self.expected_percent.abs() >= Self::REQUIRED_PERCENT
    }

    /// Whether the percentage agrees with the energy.
    pub fn is_consistent(&self) -> bool {
        let tolerance = (Self::RELATIVE_TOLERANCE * self.expected_percent.abs()).max(Self::MINIMUM_TOLERANCE_PERCENT);
        (self.actual_percent - self.expected_percent).abs() <= tolerance
    }
}

/// Whether the percentage changed more than the battery could have charged or discharged.
pub fn is_jump(before: &Reading, after: &Reading, capacity_wh: f64) -> bool {
    let gap = elapsed(before.time, after.time);
    if !gap.is_positive() || capacity_wh <= 0.0 {
        return false;
    }
    let possible_watts = if gap <= MAX_GAP {
        // Short gap: the measured power with a margin.
        let measured = before
            .battery_output_watts()
            .abs()
            .max(after.battery_output_watts().abs());
        POWER_MARGIN * measured + POWER_MARGIN_WATTS
    } else {
        // Long gap: the most this battery can deliver.
        let limit = if capacity_wh > LARGE_CAPACITY_WH {
            LARGE_MODEL_MAX_POWER_WATTS
        } else {
            MAX_POWER_WATTS
        };
        limit / DISCHARGE_EFFICIENCY
    };
    let possible_percent = possible_watts * hours(gap) / capacity_wh * 100.0;
    (after.charge_percent - before.charge_percent).abs() > JUMP_TOLERANCE_PERCENT + possible_percent
}

fn find_latest_jump(readings: &[Reading], last: &Reading, capacity_wh: f64) -> Option<ChargeJump> {
    readings
        .windows(2)
        .rev()
        .take_while(|pair| elapsed(pair[1].time, last.time) < JUMP_WINDOW)
        .find(|pair| is_jump(&pair[0], &pair[1], capacity_wh))
        .map(|pair| ChargeJump {
            before: pair[0].clone(),
            after: pair[1].clone(),
        })
}

fn is_same_run(before: &Reading, after: &Reading, last: &Reading, capacity_wh: f64) -> bool {
    let output = before.battery_output_watts();
    elapsed(before.time, after.time) <= MAX_GAP
        && output.abs() >= NOISE_WATTS
        && output * last.battery_output_watts() >= 0.0
        && elapsed_hours(before.time, after.time) >= 0.0
        && !is_jump(before, after, capacity_wh)
}

fn stored_wh(output_watts: f64, duration: SignedDuration) -> f64 {
    let efficiency = if output_watts < 0.0 {
        super::CHARGE_EFFICIENCY
    } else {
        1.0 / DISCHARGE_EFFICIENCY
    };
    -output_watts * hours(duration) * efficiency
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{CAPACITY, assert_close, reading};

    #[test]
    fn jump_is_a_change_beyond_the_possible_energy() {
        for (before, after, minutes, expected) in [
            (43.0, 4.0, 22.0, true), // seen on a real battery after a firmware update
            (43.0, 42.0, 22.0, false),
            (20.0, 60.0, 60.0, false), // a long gap: this much could have been charged
        ] {
            let before = reading(0.0, before).load(130.0);
            let after = reading(minutes, after).load(130.0);
            assert_eq!(is_jump(&before, &after, CAPACITY), expected, "{before:?} {after:?}");
        }
    }

    #[test]
    fn check_compares_percent_with_energy() {
        // 1000 W for an hour with 10% losses is 45% of 2000 Wh, or 0.75% a minute.
        for (percent_per_minute, is_consistent) in [(0.75, true), (1.2, false)] {
            let readings: Vec<Reading> = (0..=40)
                .map(|minute| reading(f64::from(minute), 20.0 + f64::from(minute) * percent_per_minute).grid(-1000.0))
                .collect();
            let check = ChargeCheck::analyze(&readings, CAPACITY);
            assert!(check.is_ready());
            assert_close(check.expected_percent, 30.0);
            assert_eq!(check.is_consistent(), is_consistent);
            assert_eq!(check.jump, None);
        }
    }

    #[test]
    fn check_without_readings_is_not_ready() {
        assert!(!ChargeCheck::analyze(&[], CAPACITY).is_ready());
        assert!(!ChargeCheck::analyze(&[reading(0.0, 50.0)], 0.0).is_ready());
    }
}
