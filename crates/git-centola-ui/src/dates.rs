//! Human-friendly rendering of git timestamps.
//!
//! Git reports author dates as strict RFC 3339 strings (see `%aI`). The commit
//! detail panel shows a relative age such as `2 h ago`, with the original value
//! available on hover, so this module keeps the parsing and formatting in one
//! place and free of any new dependency.

use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds since the Unix epoch for the current wall clock.
pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

/// Parse a git RFC 3339 author date into seconds since the Unix epoch.
///
/// Accepts `Z`, a numeric offset such as `+01:00`, and an optional fractional
/// second component. Returns `None` when the value cannot be understood.
pub fn parse_rfc3339_unix(value: &str) -> Option<i64> {
    let value = value.trim();
    let (date, rest) = value.split_once(['T', 't', ' '])?;

    let mut date_parts = date.split('-');
    let year: i64 = date_parts.next()?.parse().ok()?;
    let month: u32 = date_parts.next()?.parse().ok()?;
    let day: u32 = date_parts.next()?.parse().ok()?;
    if date_parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    let (time, offset_seconds) = split_offset(rest)?;
    let time = time.split('.').next().unwrap_or(time);
    let mut time_parts = time.split(':');
    let hour: i64 = time_parts.next()?.parse().ok()?;
    let minute: i64 = time_parts.next()?.parse().ok()?;
    let second: i64 = time_parts.next().unwrap_or("0").parse().ok()?;
    if time_parts.next().is_some()
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=60).contains(&second)
    {
        return None;
    }

    let days = days_from_civil(year, month, day);
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second - offset_seconds)
}

/// Split the time portion from its numeric offset, returning both the bare time
/// and the offset in seconds east of UTC.
fn split_offset(rest: &str) -> Option<(&str, i64)> {
    if let Some(time) = rest.strip_suffix(['Z', 'z']) {
        return Some((time, 0));
    }
    let index = rest.rfind(['+', '-'])?;
    let (time, offset) = rest.split_at(index);
    let sign = if offset.starts_with('-') { -1 } else { 1 };
    let mut parts = offset[1..].split(':');
    let hours: i64 = parts.next()?.parse().ok()?;
    let minutes: i64 = parts.next().unwrap_or("0").parse().ok()?;
    if parts.next().is_some() || hours > 23 || minutes > 59 {
        return None;
    }
    Some((time, sign * (hours * 3_600 + minutes * 60)))
}

/// Days since the Unix epoch for a civil date, using Howard Hinnant's algorithm.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let year_of_era = year - era * 400;
    let month_prime = i64::from(if month > 2 { month - 3 } else { month + 9 });
    let day_of_year = (153 * month_prime + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// Compact relative age for a Unix timestamp, e.g. `just now` or `3 h ago`.
pub fn relative_time(then: i64, now: i64) -> String {
    let elapsed = now.saturating_sub(then);
    if elapsed < 60 {
        return "just now".to_owned();
    }
    if elapsed < 3_600 {
        return format!("{} min ago", elapsed / 60);
    }
    if elapsed < 86_400 {
        return format!("{} h ago", elapsed / 3_600);
    }
    if elapsed < 30 * 86_400 {
        return format!("{} d ago", elapsed / 86_400);
    }
    if elapsed < 365 * 86_400 {
        return format!("{} mo ago", elapsed / (30 * 86_400));
    }
    format!("{} y ago", elapsed / (365 * 86_400))
}

/// Relative age for a git RFC 3339 author date, falling back to the raw value
/// when it cannot be parsed.
pub fn relative_authored_at(value: &str, now: i64) -> String {
    match parse_rfc3339_unix(value) {
        Some(then) => relative_time(then, now),
        None => value.trim().to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REFERENCE: i64 = 1_796_720_235; // 2026-12-08T08:57:15Z

    #[test]
    fn parses_rfc3339_with_z_suffix() {
        assert_eq!(parse_rfc3339_unix("2026-12-08T08:57:15Z"), Some(REFERENCE));
    }

    #[test]
    fn parses_rfc3339_with_numeric_offset() {
        assert_eq!(
            parse_rfc3339_unix("2026-12-08T09:57:15+01:00"),
            Some(REFERENCE)
        );
        assert_eq!(
            parse_rfc3339_unix("2026-12-08T03:57:15-05:00"),
            Some(REFERENCE)
        );
    }

    #[test]
    fn parses_fractional_seconds() {
        assert_eq!(
            parse_rfc3339_unix("2026-12-08T08:57:15.987Z"),
            Some(REFERENCE)
        );
    }

    #[test]
    fn rejects_invalid_values() {
        assert_eq!(parse_rfc3339_unix(""), None);
        assert_eq!(parse_rfc3339_unix("not a date"), None);
        assert_eq!(parse_rfc3339_unix("2026-13-08T08:57:15Z"), None);
        assert_eq!(parse_rfc3339_unix("2026-12-08T25:57:15Z"), None);
        assert_eq!(parse_rfc3339_unix("2026-12-08T08:57:15"), None);
    }

    #[test]
    fn formats_relative_ages() {
        assert_eq!(relative_time(REFERENCE, REFERENCE + 5), "just now");
        assert_eq!(relative_time(REFERENCE, REFERENCE + 125), "2 min ago");
        assert_eq!(relative_time(REFERENCE, REFERENCE + 3 * 3_600), "3 h ago");
        assert_eq!(relative_time(REFERENCE, REFERENCE + 2 * 86_400), "2 d ago");
        assert_eq!(
            relative_time(REFERENCE, REFERENCE + 45 * 86_400),
            "1 mo ago"
        );
        assert_eq!(
            relative_time(REFERENCE, REFERENCE + 400 * 86_400),
            "1 y ago"
        );
    }

    #[test]
    fn falls_back_to_raw_value_when_unparseable() {
        assert_eq!(relative_authored_at("yesterday", REFERENCE), "yesterday");
        assert_eq!(
            relative_authored_at("2026-12-08T08:57:15Z", REFERENCE + 3_600),
            "1 h ago"
        );
    }
}
