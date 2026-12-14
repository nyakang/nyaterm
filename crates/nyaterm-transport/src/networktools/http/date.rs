//! HTTP date formatting and parsing for `Last-Modified`, `Date` and
//! `If-Modified-Since`.
//!
//! Only the IMF-fixdate form (`Sun, 06 Nov 1994 08:49:37 GMT`) is emitted and
//! understood. That is the form RFC 9110 requires senders to use, and it is
//! enough for conditional requests from ordinary clients.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use time::{Date, Month, OffsetDateTime, Time, UtcOffset};

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

pub(crate) fn format(time: SystemTime) -> String {
    let time = OffsetDateTime::from(time).to_offset(UtcOffset::UTC);
    let weekday = WEEKDAYS[usize::from(time.weekday().number_days_from_sunday())];
    let month = MONTHS[usize::from(u8::from(time.month())) - 1];
    format!(
        "{weekday}, {:02} {month} {:04} {:02}:{:02}:{:02} GMT",
        time.day(),
        time.year(),
        time.hour(),
        time.minute(),
        time.second()
    )
}

/// Parse the IMF-fixdate form. Seconds precision matches the response we send,
/// so a value produced by [`format`] always parses back.
pub(crate) fn parse(value: &str) -> Option<SystemTime> {
    let value = value.trim();
    let (weekday, rest) = value.split_once(", ")?;
    if !WEEKDAYS.contains(&weekday) {
        return None;
    }
    let mut parts = rest.split_whitespace();
    let day = parts.next()?.parse::<u8>().ok()?;
    let month = parts.next()?;
    let month = Month::try_from(u8::try_from(month_index(month)? + 1).ok()?).ok()?;
    let year = parts.next()?.parse::<i32>().ok()?;
    let clock = parts.next()?;
    if parts.next()? != "GMT" {
        return None;
    }
    let mut clock = clock.split(':');
    let hour = clock.next()?.parse::<u8>().ok()?;
    let minute = clock.next()?.parse::<u8>().ok()?;
    let second = clock.next()?.parse::<u8>().ok()?;
    if clock.next().is_some() {
        return None;
    }
    let date = Date::from_calendar_date(year, month, day).ok()?;
    let time = Time::from_hms(hour, minute, second).ok()?;
    let datetime = date.with_time(time).assume_utc();
    Some(UNIX_EPOCH + Duration::from_secs(u64::try_from(datetime.unix_timestamp()).ok()?))
}

fn month_index(month: &str) -> Option<usize> {
    MONTHS.iter().position(|candidate| *candidate == month)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::{format, parse};

    fn instant() -> std::time::SystemTime {
        // 1994-11-06T08:49:37Z, the example date from RFC 9110.
        UNIX_EPOCH + Duration::from_secs(784_111_777)
    }

    #[test]
    fn imf_fixdate_format_matches_the_rfc_example() {
        assert_eq!(format(instant()), "Sun, 06 Nov 1994 08:49:37 GMT");
    }

    #[test]
    fn formatted_dates_parse_back_to_the_same_second() {
        let parsed = parse(&format(instant())).unwrap();
        assert_eq!(parsed, instant());
    }

    #[test]
    fn invalid_dates_are_ignored() {
        for value in [
            "",
            "not a date",
            "Sun, 06 Nov 1994 08:49:37 UTC",
            "Sun, 31 Feb 1994 08:49:37 GMT",
            "Sun, 06 Foo 1994 08:49:37 GMT",
        ] {
            assert!(parse(value).is_none(), "{value}");
        }
    }
}
