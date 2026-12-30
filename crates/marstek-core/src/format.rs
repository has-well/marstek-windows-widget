//! Numbers, times and durations as texts.

use jiff::{SignedDuration, civil::DateTime};

use crate::texts::{Texts, fill};

const DURATION_STEP_MINUTES: i64 = 5;
const MINUTES_PER_HOUR: i64 = 60;
const TOO_LONG_MINUTES: i64 = 48 * MINUTES_PER_HOUR;

/// A whole number.
pub fn number(value: f64) -> String {
    (value.round() as i64).to_string()
}

/// A share, for example `57%`.
pub fn percent(value: f64) -> String {
    number(value) + "%"
}

/// A change, for example `+7%`.
pub fn signed_percent(value: f64) -> String {
    let sign = match value.round() as i64 {
        ..0 => "−",
        0 => "",
        1.. => "+",
    };
    sign.to_owned() + &percent(value.abs())
}

/// Time of the day.
pub fn time(time: DateTime) -> String {
    time.strftime("%H:%M").to_string()
}

impl Texts {
    /// Power.
    pub fn watts(&self, value: f64) -> String {
        fill(self.watts, &[&number(value)])
    }

    /// Energy.
    pub fn watt_hours(&self, value: f64) -> String {
        fill(self.watt_hours, &[&number(value)])
    }

    /// Date and time of the day.
    pub fn date_and_time(&self, time: DateTime) -> String {
        time.strftime(self.date_format).to_string()
    }

    /// A duration rounded to five minutes.
    pub fn duration(&self, duration: SignedDuration) -> String {
        let (hours, minutes) = match rounded_minutes(duration) {
            ..DURATION_STEP_MINUTES => return self.under_five_minutes.to_owned(),
            TOO_LONG_MINUTES.. => return self.over_two_days.to_owned(),
            total => (total / MINUTES_PER_HOUR, total % MINUTES_PER_HOUR),
        };
        match (hours, minutes) {
            (0, _) => fill(self.minutes, &[&minutes.to_string()]),
            (_, 0) => fill(self.hours, &[&hours.to_string()]),
            _ => fill(self.hours_and_minutes, &[&hours.to_string(), &minutes.to_string()]),
        }
    }

    /// A short duration: seconds, or minutes if there are many of them.
    pub fn short_duration(&self, duration: SignedDuration) -> String {
        let seconds = duration.as_secs();
        if seconds < 5 * 60 {
            fill(self.seconds, &[&seconds.to_string()])
        } else {
            self.duration(duration)
        }
    }

    /// An estimated duration, for example `≈ 4 h 15 min`.
    pub fn approximate_duration(&self, duration: SignedDuration) -> String {
        let is_exact = matches!(rounded_minutes(duration), ..DURATION_STEP_MINUTES | TOO_LONG_MINUTES..);
        let prefix = if is_exact { "" } else { "≈ " };
        prefix.to_owned() + &self.duration(duration)
    }

    /// How long the charge lasts, as a part of a sentence.
    pub fn time_left(&self, duration: Option<SignedDuration>) -> String {
        let Some(duration) = duration else {
            return self.left_unknown.to_owned();
        };
        match rounded_minutes(duration) {
            ..DURATION_STEP_MINUTES => self.left_under_five_minutes.to_owned(),
            TOO_LONG_MINUTES.. => self.left_over_two_days.to_owned(),
            _ => fill(self.left, &[&self.duration(duration)]),
        }
    }
}

fn rounded_minutes(duration: SignedDuration) -> i64 {
    let steps = duration.as_secs_f64() / (DURATION_STEP_MINUTES * 60) as f64;
    steps.round() as i64 * DURATION_STEP_MINUTES
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::texts::Language;

    #[test]
    fn duration_is_rounded_and_translated() {
        for (minutes, english, ukrainian) in [
            (2, "less than 5 min", "менше ніж 5 хв"),
            (43, "45 min", "45 хв"),
            (70, "1 h 10 min", "1 год 10 хв"),
            (300, "5 h", "5 год"),
            (3000, "more than 2 days", "понад 2 доби"),
        ] {
            let duration = SignedDuration::from_mins(minutes);
            assert_eq!(Language::English.texts().duration(duration), english);
            assert_eq!(Language::Ukrainian.texts().duration(duration), ukrainian);
        }
    }

    #[test]
    fn time_left_is_a_part_of_a_sentence() {
        let texts = Language::English.texts();
        assert_eq!(
            texts.time_left(Some(SignedDuration::from_mins(255))),
            "about 4 h 15 min left"
        );
        assert_eq!(
            texts.time_left(Some(SignedDuration::from_mins(1))),
            "less than 5 min left"
        );
        assert_eq!(texts.time_left(None), "time left unknown");
        assert_eq!(texts.short_duration(SignedDuration::from_secs(15)), "15 s");
    }

    #[test]
    fn changes_have_a_sign() {
        assert_eq!([7.4, -3.0, 0.2, -0.4].map(signed_percent), ["+7%", "−3%", "0%", "0%"]);
    }
}
