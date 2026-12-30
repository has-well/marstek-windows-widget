//! Calculations based on the history of readings.

mod charge_check;
mod energy;
mod grid_period;

pub use charge_check::{ChargeCheck, ChargeJump, is_jump};
pub use energy::{CHARGE_EFFICIENCY, average_battery_output, time_to_full, time_to_reserve, usable_wh};
pub use grid_period::GridPeriod;

use jiff::SignedDuration;

/// Readings further apart than this do not describe what happened between them.
const MAX_GAP: SignedDuration = SignedDuration::from_mins(6);
