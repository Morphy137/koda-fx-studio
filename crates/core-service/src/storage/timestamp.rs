//! UTC timestamps without a date-time dependency: ISO 8601 for preset files and a compact form
//! for backup file names.

use std::time::{SystemTime, UNIX_EPOCH};

const SECONDS_PER_MINUTE: u64 = 60;
const SECONDS_PER_HOUR: u64 = 3_600;
const SECONDS_PER_DAY: u64 = 86_400;
/// Days between 0000-03-01 and 1970-01-01 (the shifted epoch of the civil-date algorithm).
const DAYS_TO_UNIX_EPOCH: i64 = 719_468;
const DAYS_PER_ERA: i64 = 146_097;
const YEARS_PER_ERA: i64 = 400;

/// A broken-down UTC date and time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DateTime {
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
}

/// `2026-11-11T10:20:30Z`. Times before the Unix epoch read as the epoch.
pub(crate) fn iso8601_utc(time: SystemTime) -> String {
    let DateTime {
        year,
        month,
        day,
        hour,
        minute,
        second,
    } = break_down(time);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// `20261111T102030Z`, safe inside a file name.
pub(crate) fn compact_utc(time: SystemTime) -> String {
    let DateTime {
        year,
        month,
        day,
        hour,
        minute,
        second,
    } = break_down(time);
    format!("{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}Z")
}

fn break_down(time: SystemTime) -> DateTime {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let days = (seconds / SECONDS_PER_DAY) as i64;
    let in_day = seconds % SECONDS_PER_DAY;
    let (year, month, day) = civil_from_days(days);
    DateTime {
        year,
        month,
        day,
        hour: (in_day / SECONDS_PER_HOUR) as u32,
        minute: (in_day % SECONDS_PER_HOUR / SECONDS_PER_MINUTE) as u32,
        second: (in_day % SECONDS_PER_MINUTE) as u32,
    }
}

/// Converts days since 1970-01-01 to a proleptic Gregorian (year, month, day).
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let shifted = days_since_epoch + DAYS_TO_UNIX_EPOCH;
    let era = shifted.div_euclid(DAYS_PER_ERA);
    let day_of_era = shifted.rem_euclid(DAYS_PER_ERA);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_index + 2) / 5 + 1) as u32;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    } as u32;
    let year = year_of_era + era * YEARS_PER_ERA + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn the_epoch_is_formatted() {
        assert_eq!(iso8601_utc(at(0)), "1970-01-01T00:00:00Z");
        assert_eq!(compact_utc(at(0)), "19700101T000000Z");
    }

    #[test]
    fn known_instants_are_formatted() {
        assert_eq!(iso8601_utc(at(1_700_000_000)), "2023-11-14T22:13:20Z");
        // Leap day of a leap year.
        assert_eq!(iso8601_utc(at(1_709_208_000)), "2024-02-29T12:00:00Z");
        assert_eq!(compact_utc(at(1_700_000_000)), "20231114T221320Z");
        // The last second of a year.
        assert_eq!(iso8601_utc(at(1_735_689_599)), "2024-12-31T23:59:59Z");
    }

    #[test]
    fn times_before_the_epoch_read_as_the_epoch() {
        let before = UNIX_EPOCH - Duration::from_secs(10);
        assert_eq!(iso8601_utc(before), "1970-01-01T00:00:00Z");
    }
}
