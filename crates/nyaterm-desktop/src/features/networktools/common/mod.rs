//! Shared building blocks for the built-in network tools configuration windows.

pub(in crate::features) mod form;
pub(in crate::features) mod ids;

use nyaterm_i18n::t;
pub(super) use nyaterm_networktools_gpui::common::worst_case_ms;
use nyaterm_transport::ping::TargetParseError;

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
