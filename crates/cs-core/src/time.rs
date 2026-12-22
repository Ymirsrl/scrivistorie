//! Current date and time in RFC 3339 (UTC, seconds); the day in the computer's time zone.

use std::time::{SystemTime, UNIX_EPOCH};

/// The current time in RFC 3339 (UTC, seconds).
///
/// Falls back to the epoch (0 seconds) if the system clock predates it; never panics.
pub fn now_rfc3339() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format_unix(secs)
}

/// Converts Unix seconds into `YYYY-MM-DDTHH:MM:SSZ` (H. Hinnant's "civil from days" algorithm).
///
/// Always UTC (the trailing `Z`); the algorithm handles any `u64` second count, so dates far
/// beyond the year 9999 still format correctly.
pub fn format_unix(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{h:02}:{m:02}:{s:02}Z")
}

/// The day (`YYYY-MM-DD`) of an RFC 3339 instant in this computer's time zone: an edit at 0:30
/// at night in Italy is the new day, not the previous one (in UTC it would still be 23:30). If
/// the instant cannot be read, the first ten characters.
pub fn local_day(rfc3339: &str) -> String {
    day_in(rfc3339, &jiff::tz::TimeZone::system())
}

/// The day of an RFC 3339 instant in the given time zone.
///
/// Returns the first ten characters of the input (its `YYYY-MM-DD` prefix) when it does not
/// parse as a timestamp.
fn day_in(rfc3339: &str, tz: &jiff::tz::TimeZone) -> String {
    match rfc3339.parse::<jiff::Timestamp>() {
        Ok(ts) => ts.to_zoned_datetime(tz.clone()).date().to_string(),
        Err(_) => rfc3339.get(..10).unwrap_or_default().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{day_in, format_unix};

    /// The day of an instant depends on the time zone.
    #[test]
    fn giorno_nel_fuso_orario() {
        let roma = jiff::tz::TimeZone::fixed(jiff::tz::offset(1));
        // Le 23:30 UTC del 16 sono le 0:30 del 17 a Roma.
        assert_eq!(day_in("2026-11-16T23:30:00Z", &roma), "2026-11-17");
        assert_eq!(day_in("2026-11-16T22:30:00Z", &roma), "2026-11-16");
        assert_eq!(day_in("2026-11-16T23:30:00Z", &jiff::tz::TimeZone::UTC), "2026-11-16");
        assert_eq!(day_in("non è una data", &roma), "non è una");
    }

    /// Known instants convert to the expected RFC 3339 strings.
    #[test]
    fn date_note() {
        assert_eq!(format_unix(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_unix(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(format_unix(1_793_712_345), "2026-11-03T13:25:45Z");
    }
}
