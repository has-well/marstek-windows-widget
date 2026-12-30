//! Settings of the widget, kept in a JSON file.

use std::{collections::HashSet, fs, io, path::PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::texts::Language;

/// Where the window stays among the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowLayer {
    /// Under all windows, visible after Win+D.
    #[default]
    Desktop,
    /// Like any other window.
    Normal,
    /// Over all windows.
    Top,
}

impl<'de> Deserialize<'de> for WindowLayer {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match String::deserialize(deserializer)?.as_str() {
            "top" => Self::Top,
            "normal" => Self::Normal,
            _ => Self::Desktop,
        })
    }
}

/// Settings of one battery.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Station {
    /// Number of the battery. It never changes and is not used again after the battery is removed.
    pub id: u32,
    /// Name given by the user, may be empty.
    pub name: String,
    /// IP address, empty until the battery is found.
    pub host: String,
    /// UDP port of the API.
    pub port: u16,
    /// MAC address.
    pub mac: String,
    /// Model as the battery reports it.
    #[serde(rename = "Model")]
    pub device_name: String,
    /// Firmware version.
    #[serde(rename = "Ver")]
    pub firmware: u32,
    /// Solar tile. Without a choice it depends on the model.
    #[serde(rename = "Solar")]
    pub show_solar: Option<bool>,
    /// Last time at 100%.
    #[serde(rename = "FullAt", deserialize_with = "time_or_legacy_time")]
    pub last_full_charge: Option<Timestamp>,
    /// Charge at which the battery cuts power to the load.
    #[serde(rename = "ReservePct")]
    pub reserve_percent: u8,
    /// First warning about low charge.
    #[serde(rename = "LowPct")]
    pub low_percent: u8,
    /// Second warning about low charge.
    #[serde(rename = "CriticalPct")]
    pub critical_percent: u8,
}

impl Default for Station {
    fn default() -> Self {
        Self {
            id: Self::FIRST_ID,
            name: String::new(),
            host: String::new(),
            port: Self::DEFAULT_PORT,
            mac: String::new(),
            device_name: String::new(),
            firmware: 0,
            show_solar: None,
            last_full_charge: None,
            reserve_percent: 12,
            low_percent: 30,
            critical_percent: 20,
        }
    }
}

impl Station {
    /// Port of the Local API.
    pub const DEFAULT_PORT: u16 = 30000;
    /// Number of the first battery.
    pub const FIRST_ID: u32 = 1;

    /// Name of the file with the history. The first battery keeps the name of the previous versions.
    pub fn history_file(&self) -> String {
        if self.id == Self::FIRST_ID {
            "history.csv".to_owned()
        } else {
            format!("history-{}.csv", self.id)
        }
    }
}

/// Settings of the widget.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Settings {
    /// All batteries. There is always at least one, maybe without an address yet.
    pub stations: Vec<Station>,
    /// Number of the battery whose details are shown.
    pub selected: u32,
    /// Number of the next battery.
    pub next_id: u32,
    /// Language of the interface.
    pub language: Language,
    /// Left edge of the window.
    pub left: f64,
    /// Top edge of the window.
    pub top: f64,
    /// Place among other windows.
    pub layer: WindowLayer,
    /// Card in the notification center.
    #[serde(rename = "Card")]
    pub show_card: bool,
    /// Compact view.
    #[serde(rename = "Compact")]
    pub is_compact: bool,
    /// Notifications about events.
    #[serde(rename = "Notify")]
    pub show_notifications: bool,
    /// Animations. Without a choice Windows decides.
    #[serde(rename = "Animate")]
    pub use_animations: Option<bool>,
    /// Opacity of the window from 0 to 1.
    pub opacity: f64,
    /// Interval between polls, 0 for the default.
    #[serde(rename = "IntervalSec")]
    pub poll_interval_seconds: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            stations: vec![Station::default()],
            selected: Station::FIRST_ID,
            next_id: Station::FIRST_ID + 1,
            language: Language::default(),
            left: -1.0,
            top: -1.0,
            layer: WindowLayer::default(),
            show_card: true,
            is_compact: false,
            show_notifications: true,
            use_animations: None,
            opacity: 1.0,
            poll_interval_seconds: 0,
        }
    }
}

impl Settings {
    /// Reads the content of a settings file of any version.
    fn parse(content: &str) -> serde_json::Result<Self> {
        let value: Value = serde_json::from_str(content.trim_start_matches('\u{feff}'))?;
        let mut settings = Self::deserialize(&value)?;
        if value.get("Stations").is_none() {
            // Versions 1 and 2 knew only one battery and kept it together with everything else.
            settings.stations = vec![Station::deserialize(&value)?];
        }
        settings.repair();
        Ok(settings)
    }

    /// The file can be changed by hand, so the numbers may not fit together.
    fn repair(&mut self) {
        let mut seen = HashSet::new();
        self.stations.retain(|station| seen.insert(station.id));
        if self.stations.is_empty() {
            self.stations.push(Station::default());
        }
        if !self.stations.iter().any(|station| station.id == self.selected) {
            self.selected = self.stations[0].id;
        }
        let last = self.stations.iter().map(|station| station.id).max().unwrap_or_default();
        self.next_id = self.next_id.max(last + 1);
    }
}

/// Version 1 of the widget wrote times as `/Date(1767085200000)/`.
fn time_or_legacy_time<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Timestamp>, D::Error> {
    let text = Option::<String>::deserialize(deserializer)?.unwrap_or_default();
    let legacy = text.strip_prefix("/Date(").and_then(|rest| rest.strip_suffix(")/"));
    Ok(match legacy {
        Some(milliseconds) => milliseconds
            .parse()
            .ok()
            .and_then(|value| Timestamp::from_millisecond(value).ok()),
        None => text.parse().ok(),
    })
}

/// Current settings and the file they are saved to.
#[derive(Debug)]
pub struct SettingsStore {
    current: Settings,
    path: Option<PathBuf>,
}

impl SettingsStore {
    /// Reads the file. If it is missing or damaged, the defaults are used.
    pub fn load(path: PathBuf) -> Self {
        let current = match fs::read_to_string(&path) {
            Ok(content) => Settings::parse(&content).unwrap_or_else(|error| {
                log::warn!("Settings could not be read, using the defaults: {error}");
                Settings::default()
            }),
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    log::warn!("Settings could not be read, using the defaults: {error}");
                }
                Settings::default()
            }
        };
        Self {
            current,
            path: Some(path),
        }
    }

    /// Settings that are never written to a file.
    pub fn in_memory(settings: Settings) -> Self {
        Self {
            current: settings,
            path: None,
        }
    }

    /// Stops saving to the file: changes stay in memory.
    pub fn detach(&mut self) {
        self.path = None;
    }

    /// Current settings.
    pub fn current(&self) -> &Settings {
        &self.current
    }

    /// Changes the settings and saves them if anything is different.
    pub fn update(&mut self, change: impl FnOnce(&mut Settings)) {
        let before = self.current.clone();
        change(&mut self.current);
        if self.current != before
            && let Err(error) = self.save()
        {
            log::warn!("Settings were not saved: {error}");
        }
    }

    /// Writes a temporary file first, so that a power cut cannot damage the settings.
    fn save(&self) -> io::Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        let temporary = path.with_extension("json.tmp");
        fs::write(&temporary, serde_json::to_string_pretty(&self.current)?)?;
        fs::rename(&temporary, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(content: &str) -> Settings {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("settings.json");
        fs::write(&path, content).expect("a file");
        SettingsStore::load(path).current
    }

    #[test]
    fn settings_of_version_1_are_understood() {
        let settings = load(
            r#"{"Host":"192.0.2.5","Port":30001,"Mac":"aabbcc","Model":"VenusA","Language":"uk","Ver":151,"Left":10.5,
                "Top":20,"Topmost":true,"Layer":"top","Solar":false,"Card":false,"FullAt":"\/Date(1767085200000)\/",
                "Compact":true,"Notify":false,"Opacity":0.85,"IntervalSec":300,"ReservePct":20,"LowPct":35,"CriticalPct":25}"#,
        );
        let expected = Settings {
            stations: vec![Station {
                host: "192.0.2.5".into(),
                port: 30001,
                mac: "aabbcc".into(),
                device_name: "VenusA".into(),
                firmware: 151,
                show_solar: Some(false),
                last_full_charge: Timestamp::from_millisecond(1_767_085_200_000).ok(),
                reserve_percent: 20,
                low_percent: 35,
                critical_percent: 25,
                ..Station::default()
            }],
            language: Language::Ukrainian,
            left: 10.5,
            top: 20.0,
            layer: WindowLayer::Top,
            show_card: false,
            is_compact: true,
            show_notifications: false,
            use_animations: None,
            opacity: 0.85,
            poll_interval_seconds: 300,
            ..Settings::default()
        };
        assert_eq!(settings, expected);
    }

    #[test]
    fn settings_of_version_2_are_understood() {
        let settings =
            load(r#"{"FullAt": "2026-12-30T08:28:09.1575933Z", "Solar": null, "Left": 1354, "Animate": true}"#);
        assert_eq!(
            settings.stations[0].last_full_charge,
            "2026-12-30T08:28:09.1575933Z".parse().ok()
        );
        assert_eq!(
            (settings.stations[0].show_solar, settings.use_animations),
            (None, Some(true))
        );
        assert!(settings.show_card, "a missing value gets its default");
    }

    #[test]
    fn damaged_settings_are_replaced_by_defaults() {
        for content in ["", "{ damaged", "null"] {
            assert_eq!(load(content), Settings::default(), "{content}");
        }
    }

    #[test]
    fn the_last_update_is_saved() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("settings.json");
        let mut store = SettingsStore::load(path.clone());
        for percent in 1..=20 {
            store.update(|settings| {
                settings.stations[0].reserve_percent = percent;
                settings.stations[0].last_full_charge = Timestamp::from_second(1_767_085_200).ok();
            });
        }
        assert_eq!(store.current().stations[0].reserve_percent, 20);
        assert_eq!(SettingsStore::load(path).current(), store.current());
    }

    #[test]
    fn several_batteries_are_kept_and_wrong_numbers_are_repaired() {
        let settings = load(r#"{"Stations":[{"Id":1,"Name":"Home"},{"Id":4},{"Id":4}],"Selected":9,"NextId":2}"#);
        let ids: Vec<u32> = settings.stations.iter().map(|station| station.id).collect();
        assert_eq!((ids, settings.selected, settings.next_id), (vec![1, 4], 1, 5));
        assert_eq!(settings.stations[0].name, "Home");
        assert_eq!(settings.stations[1].history_file(), "history-4.csv");
        assert_eq!(load(r#"{"Stations":[]}"#), Settings::default());
    }
}
