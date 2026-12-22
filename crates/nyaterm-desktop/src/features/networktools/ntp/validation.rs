//! NTP field rules.
//!
//! Pure checks only. The saved settings stay permissive so older documents
//! load, but this form refuses values the listener would reject at start time.

use nyaterm_core::models::networktools::{
    NTP_BURST_LIMIT, NTP_DISPERSION_LIMIT_MS, NTP_MAX_OFFSET_LIMIT_MS, NTP_MAX_REQUESTS_LIMIT,
    NTP_PRECISION_MAX, NTP_PRECISION_MIN, NTP_ROOT_DISTANCE_LIMIT_MS, NTP_STRATUM_MAX,
    NTP_UPSTREAM_LIMIT, NTP_UPSTREAM_MIN_POLL_FLOOR_SECS, NTP_UPSTREAM_POLL_CEILING_SECS,
    NTP_UPSTREAM_TIMEOUT_MAX_MS, NTP_UPSTREAM_TIMEOUT_MIN_MS, NtpSyncMode, NtpUpstream,
};
use rust_i18n::t;

/// Per-field validation messages. `None` means the field is valid.
#[derive(Default, Clone)]
pub(in crate::features) struct NtpFieldErrors {
    pub bind: Option<String>,
    pub port: Option<String>,
    pub upstreams: Option<String>,
    pub poll: Option<String>,
    pub timeout: Option<String>,
    pub stratum: Option<String>,
    pub reference_id: Option<String>,
    pub precision: Option<String>,
    pub rate_limit: Option<String>,
    pub burst: Option<String>,
    pub root_distance: Option<String>,
    pub max_offset: Option<String>,
    pub dispersion: Option<String>,
}

impl NtpFieldErrors {
    pub(in crate::features) fn any(&self) -> bool {
        self.bind.is_some()
            || self.port.is_some()
            || self.upstreams.is_some()
            || self.poll.is_some()
            || self.timeout.is_some()
            || self.stratum.is_some()
            || self.reference_id.is_some()
            || self.precision.is_some()
            || self.rate_limit.is_some()
            || self.burst.is_some()
            || self.root_distance.is_some()
            || self.max_offset.is_some()
            || self.dispersion.is_some()
    }
}

/// Split the single-line upstream field into entries.
pub(in crate::features) fn upstream_entries(value: &str) -> Vec<String> {
    value
        .split(|character: char| character.is_whitespace() || character == ',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(str::to_string)
        .collect()
}

/// Validate the NTP form's current values.
#[allow(clippy::too_many_arguments)]
pub(in crate::features) fn field_errors(
    bind: &str,
    port: &str,
    sync_mode: NtpSyncMode,
    upstreams: &str,
    min_poll: &str,
    max_poll: &str,
    timeout: &str,
    stratum: &str,
    reference_id: &str,
    precision: &str,
    rate: &str,
    burst: &str,
    root_distance: &str,
    max_offset: &str,
    dispersion: &str,
) -> NtpFieldErrors {
    let mut errors = NtpFieldErrors::default();
    let bind = bind.trim();
    if !bind.is_empty() && bind.parse::<std::net::IpAddr>().is_err() {
        errors.bind = Some(t!("networktools.common.error.bind").to_string());
    }
    if !matches!(port.trim().parse::<u16>(), Ok(value) if value != 0) {
        errors.port = Some(t!("networktools.common.error.port").to_string());
    }
    if !matches!(
        stratum.trim().parse::<u8>(),
        Ok(value) if (1..=NTP_STRATUM_MAX).contains(&value)
    ) {
        errors.stratum =
            Some(t!("networktools.ntp.error.stratum", max = NTP_STRATUM_MAX).to_string());
    }
    let reference = reference_id.trim();
    if reference.len() > 4
        || !reference
            .bytes()
            .all(|byte| byte.is_ascii_graphic() || byte == b' ')
    {
        errors.reference_id = Some(t!("networktools.ntp.error.referenceId").to_string());
    }
    if !matches!(
        precision.trim().parse::<i8>(),
        Ok(value) if (NTP_PRECISION_MIN..=NTP_PRECISION_MAX).contains(&value)
    ) {
        errors.precision = Some(
            t!(
                "networktools.ntp.error.precision",
                min = NTP_PRECISION_MIN,
                max = NTP_PRECISION_MAX
            )
            .to_string(),
        );
    }
    if !matches!(
        rate.trim().parse::<u16>(),
        Ok(value) if (1..=NTP_MAX_REQUESTS_LIMIT).contains(&value)
    ) {
        errors.rate_limit = Some(
            t!(
                "networktools.ntp.error.rateLimit",
                max = NTP_MAX_REQUESTS_LIMIT
            )
            .to_string(),
        );
    }
    if !matches!(
        burst.trim().parse::<u16>(),
        Ok(value) if (1..=NTP_BURST_LIMIT).contains(&value)
    ) {
        errors.burst = Some(t!("networktools.ntp.error.burst", max = NTP_BURST_LIMIT).to_string());
    }
    if !matches!(
        root_distance.trim().parse::<u32>(),
        Ok(value) if (1..=NTP_ROOT_DISTANCE_LIMIT_MS).contains(&value)
    ) {
        errors.root_distance = Some(
            t!(
                "networktools.ntp.error.rootDistance",
                max = NTP_ROOT_DISTANCE_LIMIT_MS
            )
            .to_string(),
        );
    }
    if !matches!(
        max_offset.trim().parse::<u32>(),
        Ok(value) if (1..=NTP_MAX_OFFSET_LIMIT_MS).contains(&value)
    ) {
        errors.max_offset = Some(
            t!(
                "networktools.ntp.error.maxOffset",
                max = NTP_MAX_OFFSET_LIMIT_MS
            )
            .to_string(),
        );
    }
    if !matches!(
        dispersion.trim().parse::<u32>(),
        Ok(value) if (1..=NTP_DISPERSION_LIMIT_MS).contains(&value)
    ) {
        errors.dispersion = Some(
            t!(
                "networktools.ntp.error.dispersion",
                max = NTP_DISPERSION_LIMIT_MS
            )
            .to_string(),
        );
    }
    if sync_mode != NtpSyncMode::Upstream {
        return errors;
    }
    let entries = upstream_entries(upstreams);
    if entries.is_empty() {
        errors.upstreams = Some(t!("networktools.ntp.error.upstreams").to_string());
    } else if entries.len() > NTP_UPSTREAM_LIMIT {
        errors.upstreams = Some(
            t!(
                "networktools.ntp.error.upstreamCount",
                max = NTP_UPSTREAM_LIMIT
            )
            .to_string(),
        );
    } else if entries
        .iter()
        .any(|entry| NtpUpstream::parse(entry).is_err())
    {
        errors.upstreams = Some(t!("networktools.ntp.error.upstreamEntry").to_string());
    }
    if !matches!(
        (min_poll.trim().parse::<u16>(), max_poll.trim().parse::<u16>()),
        (Ok(min), Ok(max))
            if min >= NTP_UPSTREAM_MIN_POLL_FLOOR_SECS
                && max >= min
                && max <= NTP_UPSTREAM_POLL_CEILING_SECS
    ) {
        errors.poll = Some(
            t!(
                "networktools.ntp.error.upstreamPoll",
                min = NTP_UPSTREAM_MIN_POLL_FLOOR_SECS,
                max = NTP_UPSTREAM_POLL_CEILING_SECS
            )
            .to_string(),
        );
    }
    if !matches!(
        timeout.trim().parse::<u16>(),
        Ok(value) if (NTP_UPSTREAM_TIMEOUT_MIN_MS..=NTP_UPSTREAM_TIMEOUT_MAX_MS).contains(&value)
    ) {
        errors.timeout = Some(
            t!(
                "networktools.ntp.error.upstreamTimeout",
                min = NTP_UPSTREAM_TIMEOUT_MIN_MS,
                max = NTP_UPSTREAM_TIMEOUT_MAX_MS
            )
            .to_string(),
        );
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::field_errors;
    use nyaterm_core::models::networktools::NtpSyncMode;

    fn preload() {
        nyaterm_i18n::preload().expect("catalog");
    }

    #[allow(clippy::too_many_arguments)]
    fn check(
        sync_mode: NtpSyncMode,
        upstreams: &str,
        min_poll: &str,
        max_poll: &str,
        timeout: &str,
    ) -> super::NtpFieldErrors {
        field_errors(
            "127.0.0.1",
            "123",
            sync_mode,
            upstreams,
            min_poll,
            max_poll,
            timeout,
            "2",
            "LOCL",
            "-20",
            "4",
            "8",
            "1500",
            "5000",
            "200",
        )
    }

    #[test]
    fn a_local_clock_configuration_is_valid() {
        preload();
        let errors = check(NtpSyncMode::Local, "", "64", "1024", "1000");
        assert!(!errors.any());
    }

    #[test]
    fn upstream_mode_needs_at_least_one_server() {
        preload();
        let errors = check(NtpSyncMode::Upstream, "  ", "64", "1024", "1000");
        assert!(errors.upstreams.is_some());
    }

    #[test]
    fn upstream_entries_are_parsed_one_by_one() {
        preload();
        let errors = check(
            NtpSyncMode::Upstream,
            "pool.ntp.org [::1]:123",
            "64",
            "1024",
            "1000",
        );
        assert!(!errors.any());

        let errors = check(NtpSyncMode::Upstream, "host:notaport", "64", "1024", "1000");
        assert!(errors.upstreams.is_some());
    }

    #[test]
    fn poll_and_timeout_bounds_are_enforced() {
        preload();
        let errors = check(NtpSyncMode::Upstream, "1.2.3.4", "8", "1024", "1000");
        assert!(errors.poll.is_some());

        let errors = check(NtpSyncMode::Upstream, "1.2.3.4", "64", "32", "1000");
        assert!(errors.poll.is_some());

        let errors = check(NtpSyncMode::Upstream, "1.2.3.4", "64", "1024", "50");
        assert!(errors.timeout.is_some());
    }

    #[test]
    fn advertisement_and_limit_fields_are_checked() {
        preload();
        let errors = field_errors(
            "not-an-ip",
            "0",
            NtpSyncMode::Local,
            "",
            "64",
            "1024",
            "1000",
            "0",
            "LOCAL",
            "5",
            "0",
            "0",
            "0",
            "0",
            "0",
        );
        assert!(errors.bind.is_some());
        assert!(errors.port.is_some());
        assert!(errors.stratum.is_some());
        assert!(errors.reference_id.is_some());
        assert!(errors.precision.is_some());
        assert!(errors.rate_limit.is_some());
        assert!(errors.burst.is_some());
        assert!(errors.root_distance.is_some());
        assert!(errors.max_offset.is_some());
        assert!(errors.dispersion.is_some());
    }
}
