//! Files of the widget.

use std::{
    env,
    path::{Path, PathBuf},
};

use marstek_core::settings::Station;

/// Where the settings, the history and the logs are.
#[derive(Debug, Clone)]
pub struct Paths {
    pub folder: PathBuf,
    pub settings: PathBuf,
    pub events: PathBuf,
    pub errors: PathBuf,
    pub report: PathBuf,
    pub icon: PathBuf,
    /// Another folder than usual: the copy must not disturb the installed widget.
    pub is_test: bool,
}

impl Paths {
    /// The usual folder, or another one for tests.
    pub fn new(folder: Option<&Path>) -> Self {
        let is_test = folder.is_some();
        let folder = folder.map_or_else(
            || PathBuf::from(env::var_os("APPDATA").unwrap_or_default()).join("MarstekWidget"),
            Path::to_path_buf,
        );
        Self {
            settings: folder.join("settings.json"),
            events: folder.join("events.txt"),
            errors: folder.join("error.log"),
            report: folder.join("diagnostics.txt"),
            icon: folder.join("icon.png"),
            folder,
            is_test,
        }
    }

    /// Readings of a battery.
    pub fn history(&self, station: &Station) -> PathBuf {
        self.folder.join(station.history_file())
    }
}
