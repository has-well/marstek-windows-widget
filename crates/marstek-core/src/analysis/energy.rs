//! How long the charge lasts and how long charging takes.

use jiff::SignedDuration;

use crate::{
    clock::elapsed,
    reading::{NOISE_WATTS, Reading},
};

/// Share of the stored energy that reaches the load.
pub(super) const DISCHARGE_EFFICIENCY: f64 = 0.85;
/// Share of the energy from the grid that is stored.
pub const CHARGE_EFFICIENCY: f64 = 0.90;

const MAX_HOURS: f64 = 999.0;

/// Average battery output over the latest readings with the same direction of power.
pub fn average_battery_output(readings: &[Reading], window: SignedDuration) -> f64 {
    let Some(last) = readings.last() else { return 0.0 };
    let direction = sign(last.battery_output_watts());
    let mut sum = 0.0;
    let mut count = 0.0;
    for reading in readings.iter().rev() {
        let output = reading.battery_output_watts();
        if elapsed(reading.time, last.time) > window || sign(output) != direction {
            break;
        }
        sum += output;
        count += 1.0;
    }
    sum / count
}

/// Energy the load can get before the charge falls to the reserve.
pub fn usable_wh(reading: &Reading, reserve_percent: u8) -> f64 {
    let available = (reading.charge_percent - f64::from(reserve_percent)).max(0.0);
    reading.capacity_wh * available / 100.0 * DISCHARGE_EFFICIENCY
}

/// Time until the charge falls to the reserve.
pub fn time_to_reserve(reading: &Reading, reserve_percent: u8, load_watts: f64) -> Option<SignedDuration> {
    is_measurable(reading, load_watts).then(|| duration(usable_wh(reading, reserve_percent) / load_watts))
}

/// Time until the battery is fully charged.
pub fn time_to_full(reading: &Reading, charge_watts: f64) -> Option<SignedDuration> {
    let missing_wh = reading.capacity_wh * (100.0 - reading.charge_percent) / 100.0;
    is_measurable(reading, charge_watts).then(|| duration(missing_wh / (charge_watts * CHARGE_EFFICIENCY)))
}

fn is_measurable(reading: &Reading, watts: f64) -> bool {
    watts >= NOISE_WATTS && reading.capacity_wh > 0.0
}

fn duration(hours: f64) -> SignedDuration {
    SignedDuration::from_secs_f64(hours.min(MAX_HOURS) * 3600.0)
}

/// Unlike [`f64::signum`], tells zero from a positive number.
fn sign(value: f64) -> i8 {
    i8::from(value > 0.0) - i8::from(value < 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        clock::hours,
        testing::{assert_close, reading},
    };

    #[test]
    fn average_stops_where_the_direction_changes() {
        let readings = [
            reading(0.0, 50.0).grid(-900.0).load(100.0),
            reading(1.0, 50.0).load(100.0),
            reading(2.0, 50.0).load(200.0),
        ];
        assert_close(average_battery_output(&readings, SignedDuration::from_mins(20)), 150.0);
        assert_close(average_battery_output(&readings, SignedDuration::from_secs(30)), 200.0);
        assert_close(average_battery_output(&[], SignedDuration::from_mins(20)), 0.0);
    }

    #[test]
    fn estimates_allow_for_losses() {
        let reading = reading(0.0, 62.0);
        assert_close(usable_wh(&reading, 12), 850.0);
        assert_close(hours(time_to_reserve(&reading, 12, 100.0).expect("a time")), 8.5);
        assert_close(hours(time_to_full(&reading, 1000.0).expect("a time")), 760.0 / 900.0);
        assert_eq!(time_to_reserve(&reading, 12, 1.0), None);
    }
}
