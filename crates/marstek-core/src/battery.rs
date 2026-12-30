//! What is known about the battery itself: model, firmware and operating mode.

use std::{convert::Infallible, fmt, str::FromStr};

/// Firmware version. Some models report it with an extra decimal digit: 1509 means 150.9.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Firmware(pub u32);

impl Firmware {
    const FIRST_WITH_DECIMAL_DIGIT: u32 = 1000;
    const FIRST_WITH_FULL_API: u32 = 150;

    /// Whether the battery has reported its version.
    pub const fn is_known(self) -> bool {
        self.0 > 0
    }

    /// Version without the decimal digit.
    pub const fn generation(self) -> u32 {
        if self.0 >= Self::FIRST_WITH_DECIMAL_DIGIT {
            self.0 / 10
        } else {
            self.0
        }
    }

    /// Since version 150 the battery reports its mode and accepts commands.
    pub const fn has_full_api(self) -> bool {
        self.generation() >= Self::FIRST_WITH_FULL_API
    }
}

impl fmt::Display for Firmware {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Model of the battery and what it can do.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Model {
    name: String,
    key: String,
}

impl Model {
    const CONTROL_SINCE: u32 = 150;
    const LEGACY_CONTROL_SINCE: u32 = 158;

    /// Creates a model from the name the battery reports, for example `VenusE 3.0`.
    pub fn new(name: impl Into<String>) -> Self {
        let name = name.into();
        let key = name.replace([' ', '-'], "").to_uppercase();
        Self { name, key }
    }

    /// Name as the battery reports it.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Name for people, for example `Marstek Venus A`.
    pub fn title(&self) -> String {
        if self.name.is_empty() {
            return "Marstek".to_owned();
        }
        let spaced = self.name.replace("Venus", "Venus ");
        let words: Vec<&str> = spaced.split_whitespace().collect();
        format!("Marstek {}", words.join(" "))
    }

    /// Whether solar panels can be connected. An unknown model is assumed to have the inputs.
    pub fn has_solar_inputs(&self) -> bool {
        self.key.is_empty() || self.is_any_of(&["VENUSA", "VENUSD"])
    }

    /// Whether UPS mode can be turned on through the API.
    pub fn supports_ups(&self) -> bool {
        self.is_any_of(&["VENUSA", "VENUSD", "VENUSE3", "VENUSEMINI"])
    }

    /// First firmware that accepts commands on this model.
    pub fn control_since(&self) -> u32 {
        let has_legacy_board = matches!(self.key.as_str(), "VENUSC" | "VENUSE" | "VENUSE2.0");
        if has_legacy_board {
            Self::LEGACY_CONTROL_SINCE
        } else {
            Self::CONTROL_SINCE
        }
    }

    /// Whether commands work with this firmware.
    pub fn can_control(&self, firmware: Firmware) -> bool {
        firmware.generation() >= self.control_since()
    }

    fn is_any_of(&self, prefixes: &[&str]) -> bool {
        prefixes.iter().any(|prefix| self.key.starts_with(prefix))
    }
}

/// Operating mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    /// The battery follows the consumption of the house.
    Auto,
    /// The battery follows electricity prices.
    Ai,
    /// The battery stays charged for an outage.
    Ups,
    /// Schedule. Some firmware reports UPS mode this way too.
    Manual,
    /// Anything else, as reported.
    Other(String),
}

impl Mode {
    /// Name used by the API.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Auto => "Auto",
            Self::Ai => "AI",
            Self::Ups => "UPS",
            Self::Manual => "Manual",
            Self::Other(name) => name,
        }
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Mode {
    type Err = Infallible;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Ok(match name {
            "Auto" => Self::Auto,
            "AI" => Self::Ai,
            "UPS" => Self::Ups,
            "Manual" => Self::Manual,
            other => Self::Other(other.to_owned()),
        })
    }
}

impl Mode {
    /// Reads a mode from a reply or a file, where it may be missing.
    pub fn parse(name: &str) -> Option<Self> {
        if name.is_empty() { None } else { name.parse().ok() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firmware_understands_both_number_formats() {
        for (number, generation, has_full_api) in [
            (148, 148, false),
            (151, 151, true),
            (1491, 149, false),
            (1509, 150, true),
        ] {
            let firmware = Firmware(number);
            assert_eq!(
                (firmware.generation(), firmware.has_full_api()),
                (generation, has_full_api),
                "{number}"
            );
        }
    }

    #[test]
    fn model_knows_what_the_battery_can_do() {
        for (name, solar, ups, control_since, title) in [
            ("VenusA", true, true, 150, "Marstek Venus A"),
            ("Venus D", true, true, 150, "Marstek Venus D"),
            ("VenusE 3.0", false, true, 150, "Marstek Venus E 3.0"),
            ("VenusE", false, false, 158, "Marstek Venus E"),
            ("VenusC", false, false, 158, "Marstek Venus C"),
            ("", true, false, 150, "Marstek"),
        ] {
            let model = Model::new(name);
            let actual = (
                model.has_solar_inputs(),
                model.supports_ups(),
                model.control_since(),
                model.title(),
            );
            assert_eq!(actual, (solar, ups, control_since, title.to_owned()), "{name}");
        }
    }

    #[test]
    fn mode_survives_a_round_trip() {
        for name in ["Auto", "AI", "UPS", "Manual", "Passive"] {
            assert_eq!(Mode::parse(name).expect("a mode").as_str(), name);
        }
        assert_eq!(Mode::parse(""), None);
    }
}
