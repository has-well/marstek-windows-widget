//! One set of values read from the battery.

use jiff::civil::DateTime;

use crate::battery::Mode;

/// Power below this level is measurement noise.
pub const NOISE_WATTS: f64 = 5.0;

const FULL_PERCENT: f64 = 99.5;

/// Where the load gets its power from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PowerSource {
    /// Nothing is connected to the backup output, or the state is not clear.
    #[default]
    Unknown,
    /// The grid.
    Grid,
    /// The battery.
    Battery,
    /// Solar panels.
    Solar,
}

/// Values read from the battery at one moment.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Reading {
    /// Local time of the reading.
    pub time: DateTime,
    /// State of charge.
    pub charge_percent: f64,
    /// Capacity of the battery. The history file does not keep it.
    pub capacity_wh: f64,
    /// Power of the solar panels.
    pub solar_watts: f64,
    /// Grid power: negative when taken from the grid, positive when fed into it.
    pub grid_watts: f64,
    /// Power of the backup output.
    pub load_watts: f64,
    /// Counter of the energy taken from the grid.
    pub grid_import_total_wh: Option<f64>,
    /// Operating mode, if known.
    pub mode: Option<Mode>,
}

impl Reading {
    /// Power taken from the grid.
    pub fn grid_import_watts(&self) -> f64 {
        (-self.grid_watts).max(0.0)
    }

    /// Power that leaves the battery, negative while it is charging.
    pub fn battery_output_watts(&self) -> f64 {
        self.grid_watts + self.load_watts - self.solar_watts
    }

    /// Energy stored in the battery.
    pub fn stored_wh(&self) -> f64 {
        self.capacity_wh * self.charge_percent / 100.0
    }

    /// Whether power is taken from the grid.
    pub fn is_on_grid(&self) -> bool {
        self.grid_import_watts() > NOISE_WATTS
    }

    /// Whether power is fed into the grid.
    pub fn is_exporting(&self) -> bool {
        self.grid_watts > NOISE_WATTS
    }

    /// Whether the battery is being charged.
    pub fn is_charging(&self) -> bool {
        self.battery_output_watts() < -NOISE_WATTS
    }

    /// Whether the battery is being discharged.
    pub fn is_discharging(&self) -> bool {
        self.battery_output_watts() > NOISE_WATTS
    }

    /// Whether the battery is fully charged.
    pub fn is_full(&self) -> bool {
        self.charge_percent >= FULL_PERCENT
    }

    /// Where the load gets its power from.
    pub fn power_source(&self) -> PowerSource {
        if self.is_on_grid() {
            PowerSource::Grid
        } else if self.load_watts <= NOISE_WATTS {
            PowerSource::Unknown
        } else if self.is_discharging() {
            PowerSource::Battery
        } else {
            PowerSource::Solar
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_source_depends_on_where_the_power_comes_from() {
        for (grid_watts, load_watts, solar_watts, expected) in [
            (-500.0, 200.0, 0.0, PowerSource::Grid),
            (0.0, 200.0, 0.0, PowerSource::Battery),
            (0.0, 200.0, 300.0, PowerSource::Solar),
            (0.0, 0.0, 0.0, PowerSource::Unknown),
            (300.0, 0.0, 0.0, PowerSource::Unknown),
        ] {
            let reading = Reading {
                solar_watts,
                grid_watts,
                load_watts,
                ..Reading::default()
            };
            assert_eq!(reading.power_source(), expected, "{reading:?}");
        }
    }
}
