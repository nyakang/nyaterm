//! Shared building blocks for the built-in network tools configuration windows.
//!
//! Everything here is service-neutral: form widgets, identifier generation,
//! and field rules that all services share. Service-specific layout, rules and
//! lifecycle live under `networktools::<service>`.

pub(in crate::features) mod form;
pub(in crate::features) mod ids;
pub(in crate::features) mod validation;

use nyaterm_transport::ping::TargetParseError;
use rust_i18n::t;

pub(super) type RowAction<T> = std::rc::Rc<dyn Fn(T, &mut gpui::App)>;

/// Worst case for `count` probes shared by `concurrency` workers: every probe
/// would burn a full timeout.
pub(super) fn worst_case_ms(count: usize, concurrency: u32, timeout_ms: u64) -> u64 {
    let workers = u64::from(concurrency.max(1));
    (count as u64).div_ceil(workers) * timeout_ms
}

/// Why the target list a scan window was given cannot be scanned.
pub(super) fn target_error_message(error: &TargetParseError) -> String {
    match error {
        TargetParseError::TooMany { limit } => {
            t!("networktools.common.targetsTooMany", limit = limit).to_string()
        }
        TargetParseError::Invalid { line } => {
            t!("networktools.common.targetsInvalid", line = line).to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::worst_case_ms;

    #[test]
    fn the_worst_case_estimate_assumes_every_probe_burns_its_timeout() {
        assert_eq!(worst_case_ms(65_535, 256, 300), 256 * 300);
        assert_eq!(worst_case_ms(10, 4, 500), 3 * 500);
        assert_eq!(worst_case_ms(0, 4, 500), 0);
        assert_eq!(
            worst_case_ms(1, 0, 500),
            500,
            "zero concurrency cannot divide"
        );
    }
}
