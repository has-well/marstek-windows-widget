//! Readings of the last week, kept in a CSV file that opens in Excel.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

use jiff::{SignedDuration, civil::DateTime};

use crate::{battery::Mode, clock::elapsed, reading::Reading};

const LEGACY_HEADER: &str = "time;soc_pct;load_w;grid_w;pv_w;battery_out_w";
const HEADER: &str = "time;soc_pct;load_w;grid_w;pv_w;battery_out_w;grid_in_total_wh;mode";
const RETENTION: SignedDuration = SignedDuration::from_hours(7 * 24);

/// Readings, oldest first.
#[derive(Debug, Default)]
pub struct History {
    readings: Vec<Reading>,
    path: Option<PathBuf>,
}

impl History {
    /// Reads the file. Older readings stay in the file but are not used.
    pub fn load(path: PathBuf, now: DateTime) -> Self {
        let readings = match read(&path, now) {
            Ok(readings) => readings,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    log::warn!("History could not be read: {error}");
                }
                Vec::new()
            }
        };
        Self {
            readings,
            path: Some(path),
        }
    }

    /// History that is never written to a file.
    pub fn in_memory(readings: Vec<Reading>) -> Self {
        Self { readings, path: None }
    }

    /// Readings of the last week.
    pub fn readings(&self) -> &[Reading] {
        &self.readings
    }

    /// Adds a reading and forgets those older than a week.
    pub fn add(&mut self, reading: Reading) {
        if let Some(path) = &self.path
            && let Err(error) = append(path, &reading)
        {
            log::info!("One line of the history was skipped, the file may be open in Excel: {error}");
        }
        let expired = self
            .readings
            .partition_point(|old| elapsed(old.time, reading.time) > RETENTION);
        self.readings.drain(..expired);
        self.readings.push(reading);
    }

    /// Starts from scratch after another battery was connected. The old file is renamed.
    pub fn archive(&mut self, mac: &str, now: DateTime) {
        self.readings.clear();
        let Some(path) = &self.path else { return };
        let archived = path.with_file_name(format!("history-{mac}-{}.csv", now.strftime("%Y%m%d%H%M%S")));
        match fs::rename(path, archived) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                log::warn!("History of the previous battery was not renamed: {error}");
            }
            _ => {}
        }
    }
}

fn read(path: &Path, now: DateTime) -> io::Result<Vec<Reading>> {
    let content = fs::read_to_string(path)?;
    if content.lines().next() == Some(LEGACY_HEADER) {
        fs::write(path, format!("{HEADER}{}", &content[LEGACY_HEADER.len()..]))?;
    }
    Ok(content
        .lines()
        .filter_map(parse)
        .filter(|reading| elapsed(reading.time, now) <= RETENTION)
        .collect())
}

fn append(path: &Path, reading: &Reading) -> io::Result<()> {
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    let mut line = format(reading) + "\r\n";
    if file.metadata()?.len() == 0 {
        line = format!("{HEADER}\r\n{line}");
    }
    file.write_all(line.as_bytes())
}

fn format(reading: &Reading) -> String {
    let charge = format!("{:.1}", reading.charge_percent);
    format!(
        "{};{};{:.0};{:.0};{:.0};{:.0};{:.0};{}",
        reading.time.strftime("%Y-%m-%d %H:%M:%S"),
        charge.strip_suffix(".0").unwrap_or(&charge),
        reading.load_watts,
        reading.grid_watts,
        reading.solar_watts,
        reading.battery_output_watts(),
        reading.grid_import_total_wh.unwrap_or(-1.0),
        reading.mode.as_ref().map_or("", Mode::as_str),
    )
}

fn parse(line: &str) -> Option<Reading> {
    let mut columns = line.split(';');
    let time = columns.next()?.parse().ok()?;
    let mut number = || columns.next()?.parse::<f64>().ok();
    let (charge_percent, load_watts, grid_watts, solar_watts) = (number()?, number()?, number()?, number()?);
    let _battery_output = number(); // follows from the other columns
    let grid_import_total_wh = number().filter(|total| *total >= 0.0);
    let mode = columns.next().and_then(Mode::parse);
    Some(Reading {
        time,
        charge_percent,
        load_watts,
        grid_watts,
        solar_watts,
        grid_import_total_wh,
        mode,
        capacity_wh: 0.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{at, reading};

    fn folder() -> (tempfile::TempDir, PathBuf) {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("history.csv");
        (folder, path)
    }

    #[test]
    fn history_is_read_back_as_written() {
        let (_folder, path) = folder();
        let mut first = reading(0.0, 55.5).grid(-900.0).load(120.0).counter(1234.0);
        first.mode = Some(Mode::Ups);
        let expected = [first, reading(1.0, 56.0).grid(-900.0).load(121.0)].map(|r| Reading { capacity_wh: 0.0, ..r });
        let mut history = History::load(path.clone(), at(0.0));
        for reading in &expected {
            history.add(reading.clone());
        }
        assert_eq!(History::load(path, at(60.0)).readings(), expected);
    }

    #[test]
    fn the_first_file_format_gets_the_new_header() {
        let (_folder, path) = folder();
        let old = format!(
            "{LEGACY_HEADER}\r\n2026-01-15 12:00:00;43;130;0;0;130\r\nbroken line\r\n2025-12-01 12:00:00;50;1;1;1;1\r\n"
        );
        fs::write(&path, old).expect("a file");
        let history = History::load(path.clone(), at(60.0));
        assert_eq!(history.readings().len(), 1, "the broken and the old line are skipped");
        assert_eq!(
            (
                history.readings()[0].charge_percent,
                history.readings()[0].grid_import_total_wh
            ),
            (43.0, None)
        );
        let content = fs::read_to_string(path).expect("a file");
        assert!(content.starts_with(&format!("{HEADER}\r\n2026-01-15")), "{content}");
    }

    #[test]
    fn readings_older_than_a_week_are_forgotten() {
        let mut history = History::in_memory(vec![reading(0.0, 50.0)]);
        history.add(reading(8.0 * 24.0 * 60.0, 60.0));
        assert_eq!(history.readings().len(), 1);
    }

    #[test]
    fn an_archived_file_is_kept() {
        let (folder, path) = folder();
        let mut history = History::load(path.clone(), at(0.0));
        history.add(reading(0.0, 50.0));
        history.archive("aabbcc", at(5.0));
        assert!(history.readings().is_empty() && !path.exists());
        assert!(folder.path().join("history-aabbcc-20260115120500.csv").exists());
    }
}
