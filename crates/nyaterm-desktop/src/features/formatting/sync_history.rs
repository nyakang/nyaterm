use nyaterm_i18n::t;
use time::{OffsetDateTime, UtcOffset};

pub(in crate::features) struct SyncHistoryTimeFormatter {
    now: OffsetDateTime,
}

impl SyncHistoryTimeFormatter {
    pub(in crate::features) fn new() -> Self {
        let offset = UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC);
        Self {
            now: OffsetDateTime::now_utc().to_offset(offset),
        }
    }

    fn datetime(&self, timestamp_ms: u64) -> Option<OffsetDateTime> {
        if timestamp_ms == 0 {
            return None;
        }
        OffsetDateTime::from_unix_timestamp_nanos(i128::from(timestamp_ms) * 1_000_000)
            .ok()
            .map(|value| value.to_offset(self.now.offset()))
    }

    pub(in crate::features) fn day(&self, timestamp_ms: u64) -> String {
        let Some(value) = self.datetime(timestamp_ms) else {
            return t!("settings.syncHistory.unknownDate").to_string();
        };
        if value.date() == self.now.date() {
            t!("settings.syncHistory.today").to_string()
        } else if Some(value.date()) == self.now.date().previous_day() {
            t!("settings.syncHistory.yesterday").to_string()
        } else {
            value.date().to_string()
        }
    }

    pub(in crate::features) fn clock(&self, timestamp_ms: u64) -> String {
        self.datetime(timestamp_ms)
            .map(|value| format!("{:02}:{:02}", value.hour(), value.minute()))
            .unwrap_or_else(|| "—".to_string())
    }

    pub(in crate::features) fn full(&self, timestamp_ms: u64) -> String {
        self.datetime(timestamp_ms)
            .map(|value| {
                format!(
                    "{} {:02}:{:02}:{:02}",
                    value.date(),
                    value.hour(),
                    value.minute(),
                    value.second()
                )
            })
            .unwrap_or_else(|| t!("settings.syncHistory.unknownDate").to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::SyncHistoryTimeFormatter;
    use time::{Date, Month, UtcOffset};

    #[test]
    fn history_groups_use_local_calendar_days_across_year_boundaries() {
        let offset = UtcOffset::from_hms(8, 0, 0).unwrap();
        let now = Date::from_calendar_date(2026, Month::January, 1)
            .unwrap()
            .with_hms(0, 10, 0)
            .unwrap()
            .assume_offset(offset);
        let formatter = SyncHistoryTimeFormatter { now };
        let previous = now - time::Duration::minutes(20);
        let timestamp = (previous.unix_timestamp_nanos() / 1_000_000) as u64;
        assert_eq!(formatter.clock(timestamp), "23:50");
        assert_eq!(
            formatter.day(timestamp),
            nyaterm_i18n::t!("settings.syncHistory.yesterday")
        );
        assert_eq!(formatter.full(timestamp), "2025-12-31 23:50:00");
        let earlier = (now - time::Duration::days(2)).unix_timestamp_nanos() / 1_000_000;
        assert_eq!(formatter.day(earlier as u64), "2025-12-30");
        assert_eq!(formatter.clock(u64::MAX), "—");
        assert_eq!(formatter.clock(0), "—");
    }
}
