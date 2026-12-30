//! Command line.

use std::path::{Path, PathBuf};

use marstek_core::settings::Station;

pub const INSTALL: &str = "--install";
pub const UNINSTALL: &str = "--uninstall";
pub const UPDATED: &str = "--updated";

/// What the program was started for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Show the widget.
    Run(RunOptions),
    /// Ask and install: the file has "setup" in its name.
    Setup,
    /// Install without questions.
    Install,
    /// Remove the program.
    Uninstall,
}

/// How to show the widget.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RunOptions {
    /// Tell the user about the new version.
    pub is_updated: bool,
    /// Folder for the settings and the history instead of the usual one. Used for tests.
    pub data: Option<PathBuf>,
    /// Address of the battery instead of the saved one.
    pub host: Option<String>,
    /// Port of the battery.
    pub port: Option<u16>,
    /// Save a picture of the widget to this file and exit.
    pub shot: Option<PathBuf>,
}

/// Reads the arguments. Unknown ones are ignored, for example a link of the notification.
pub fn parse(arguments: &[String], executable: &Path) -> Action {
    let is_setup = executable
        .file_stem()
        .is_some_and(|name| name.to_string_lossy().to_lowercase().contains("setup"));
    match arguments.first().map(String::as_str) {
        None if is_setup => return Action::Setup,
        Some(INSTALL) => return Action::Install,
        Some(UNINSTALL) => return Action::Uninstall,
        _ => {}
    }
    let value = |name: &str| {
        arguments
            .iter()
            .skip_while(|argument| *argument != name)
            .nth(1)
            .cloned()
    };
    Action::Run(RunOptions {
        is_updated: arguments.iter().any(|argument| argument == UPDATED),
        data: value("--data").map(PathBuf::from),
        host: value("--host"),
        port: value("--port").map(|port| port.parse().unwrap_or(Station::DEFAULT_PORT)),
        shot: value("--shot").map(PathBuf::from),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_line(line: &str, executable: &str) -> Action {
        let arguments: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        parse(&arguments, Path::new(executable))
    }

    #[test]
    fn the_name_of_the_file_starts_the_setup() {
        assert_eq!(parse_line("", "MarstekWidget-Setup.exe"), Action::Setup);
        assert_eq!(parse_line("", "MarstekWidget-Setup (1).exe"), Action::Setup);
        assert_eq!(parse_line("", "MarstekWidget.exe"), Action::Run(RunOptions::default()));
        assert_eq!(parse_line("--install", "MarstekWidget-Setup.exe"), Action::Install);
        assert_eq!(parse_line("--uninstall", "MarstekWidget.exe"), Action::Uninstall);
    }

    #[test]
    fn options_are_read() {
        let expected = RunOptions {
            data: Some("folder".into()),
            host: Some("192.0.2.5".into()),
            port: Some(30001),
            ..RunOptions::default()
        };
        assert_eq!(
            parse_line("--data folder --host 192.0.2.5 --port 30001", "a.exe"),
            Action::Run(expected)
        );
        assert_eq!(
            parse_line("marstek-widget:open", "a.exe"),
            Action::Run(RunOptions::default())
        );
        let updated = RunOptions {
            is_updated: true,
            ..RunOptions::default()
        };
        assert_eq!(parse_line("--updated", "a.exe"), Action::Run(updated));
    }
}
