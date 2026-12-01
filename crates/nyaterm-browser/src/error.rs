//! Names for the page-load failures a webview reports.
//!
//! WebView2 answers a failed navigation with a numeric
//! `COREWEBVIEW2_WEB_ERROR_STATUS`, and the helper used to forward that number's
//! debug form. A user who is told `COREWEBVIEW2_WEB_ERROR_STATUS(5)` learns
//! nothing, and the application cannot localize a number either. The helper
//! therefore sends one of these identifiers instead, and the application turns
//! the identifier into a sentence in the user's language.
//!
//! The mapping lives here, in the crate both sides depend on, so the vocabulary
//! has exactly one definition. Numbers rather than the platform enum keep this
//! module free of Windows types and testable everywhere.

/// Status meaning "the platform refused the server certificate".
pub const CERTIFICATE_INVALID: &str = "certificate_invalid";

/// Status meaning "the server wants HTTP authentication and the request
/// carried none".
///
/// This is what a device console behind a password prompt reports when the
/// host does not answer the challenge.
pub const AUTHENTICATION_REQUIRED: &str = "authentication_credentials_required";

/// Certificate statuses, grouped because one answer covers them all for the
/// user: the page is not trusted and needs an explicit decision.
pub const CERTIFICATE_STATUSES: [&str; 5] = [
    CERTIFICATE_INVALID,
    "certificate_expired",
    "certificate_common_name_is_incorrect",
    "certificate_revoked",
    "client_certificate_contains_errors",
];

/// Network failures that a second attempt can genuinely fix.
///
/// An embedded console often starts its web service on demand, so the first
/// request after a quiet period is reset while the second one lands. A DNS
/// failure, a timeout and a certificate rejection are not in this list: they
/// either do not change on retry, or need a decision the user has to make.
pub const TRANSIENT_STATUSES: [&str; 5] = [
    "server_unreachable",
    "connection_aborted",
    "connection_reset",
    "disconnected",
    "cannot_connect",
];

/// Whether a failure is worth one more attempt without telling the user.
pub fn is_transient_failure(code: &str) -> bool {
    TRANSIENT_STATUSES.contains(&code)
}

/// Whether a status code is a certificate failure.
pub fn is_certificate_error(code: &str) -> bool {
    CERTIFICATE_STATUSES.contains(&code)
}

/// Stable identifier for one `COREWEBVIEW2_WEB_ERROR_STATUS` value.
///
/// Unknown numbers become [`UNKNOWN`] rather than a number, because the value
/// comes from the runtime and a newer runtime may add one; the caller should
/// still be able to say "the page did not load".
pub fn web_error_code(status: i32) -> &'static str {
    match status {
        1 => "certificate_common_name_is_incorrect",
        2 => "certificate_expired",
        3 => "client_certificate_contains_errors",
        4 => "certificate_revoked",
        5 => CERTIFICATE_INVALID,
        6 => "server_unreachable",
        7 => "timeout",
        8 => "http_invalid_server_response",
        9 => "connection_aborted",
        10 => "connection_reset",
        11 => "disconnected",
        12 => "cannot_connect",
        13 => "host_name_not_resolved",
        14 => "operation_canceled",
        15 => "redirect_failed",
        16 => "unexpected_error",
        17 => AUTHENTICATION_REQUIRED,
        18 => "proxy_authentication_required",
        _ => UNKNOWN,
    }
}

/// Fallback identifier: the runtime reported a failure this build has no name
/// for.
pub const UNKNOWN: &str = "unknown";

/// Every name [`web_error_code`] can produce.
///
/// Exported so the application can tell "this is a failure code, explain it"
/// from "this is already a sentence, show it as it is" without matching on the
/// shape of the string.
pub const ALL_CODES: [&str; 19] = [
    UNKNOWN,
    "certificate_common_name_is_incorrect",
    "certificate_expired",
    "client_certificate_contains_errors",
    "certificate_revoked",
    CERTIFICATE_INVALID,
    "server_unreachable",
    "timeout",
    "http_invalid_server_response",
    "connection_aborted",
    "connection_reset",
    "disconnected",
    "cannot_connect",
    "host_name_not_resolved",
    "operation_canceled",
    "redirect_failed",
    "unexpected_error",
    AUTHENTICATION_REQUIRED,
    "proxy_authentication_required",
];

/// Whether this string is one of the names above.
pub fn is_known_code(code: &str) -> bool {
    ALL_CODES.contains(&code)
}

/// Names for `COREWEBVIEW2_PROCESS_FAILED_KIND`, the other vocabulary the
/// runtime uses.
///
/// A page does not only fail to load: the process behind it can die too. That
/// event carries its own enum, and forwarding its debug form is how a user ends
/// up reading `COREWEBVIEW2_PROCESS_FAILED_KIND(0)` instead of being told the
/// page's browser process exited. These identifiers name what died, and the
/// application turns them into a sentence like every other failure.
pub const BROWSER_PROCESS_EXITED: &str = "browser_process_exited";
pub const RENDER_PROCESS_EXITED: &str = "render_process_exited";
pub const RENDER_PROCESS_UNRESPONSIVE: &str = "render_process_unresponsive";
pub const UTILITY_PROCESS_EXITED: &str = "utility_process_exited";
pub const SANDBOX_HELPER_EXITED: &str = "sandbox_helper_exited";
pub const GPU_PROCESS_EXITED: &str = "gpu_process_exited";
pub const PLUGIN_PROCESS_EXITED: &str = "plugin_process_exited";
pub const UNKNOWN_PROCESS_EXITED: &str = "unknown_process_exited";

/// Every name [`process_failed_code`] can produce.
pub const PROCESS_FAILURE_CODES: [&str; 8] = [
    BROWSER_PROCESS_EXITED,
    RENDER_PROCESS_EXITED,
    RENDER_PROCESS_UNRESPONSIVE,
    UTILITY_PROCESS_EXITED,
    SANDBOX_HELPER_EXITED,
    GPU_PROCESS_EXITED,
    PLUGIN_PROCESS_EXITED,
    UNKNOWN_PROCESS_EXITED,
];

/// Stable identifier for one `COREWEBVIEW2_PROCESS_FAILED_KIND` value.
pub fn process_failed_code(kind: i32) -> &'static str {
    match kind {
        0 => BROWSER_PROCESS_EXITED,
        1 => RENDER_PROCESS_EXITED,
        2 => RENDER_PROCESS_UNRESPONSIVE,
        // `FRAME_RENDER_PROCESS_EXITED` is deprecated and reported as a
        // renderer failure; the user's answer is the same either way.
        3 => RENDER_PROCESS_EXITED,
        4 => UTILITY_PROCESS_EXITED,
        5 => SANDBOX_HELPER_EXITED,
        6 => GPU_PROCESS_EXITED,
        7 => PLUGIN_PROCESS_EXITED,
        _ => UNKNOWN_PROCESS_EXITED,
    }
}

/// Whether a failure came from the process that was hosting the page.
pub fn is_process_failure(code: &str) -> bool {
    PROCESS_FAILURE_CODES.contains(&code)
}

/// Whether the webview is gone for good.
///
/// A dead browser process or sandbox helper cannot be revived from the outside:
/// the whole WebView2 environment has to be created again, which means a new
/// helper. A renderer, utility, GPU or plugin process, by contrast, is restarted
/// by the runtime itself, so the page can simply be asked for again. Anything
/// unidentified is treated as fatal — leaving a tab pointing at a webview that
/// may never paint again is worse than one restart.
pub fn is_fatal_process_failure(code: &str) -> bool {
    matches!(
        code,
        BROWSER_PROCESS_EXITED | SANDBOX_HELPER_EXITED | UNKNOWN_PROCESS_EXITED
    )
}

#[cfg(test)]
mod tests {
    use super::{CERTIFICATE_INVALID, is_certificate_error, web_error_code};

    #[test]
    fn the_certificate_status_a_self_signed_console_produces_has_a_name() {
        // 5 is what a switch or BMC with a self-signed certificate reports, and
        // the number the user saw before it was named.
        assert_eq!(web_error_code(5), CERTIFICATE_INVALID);
        assert!(is_certificate_error(CERTIFICATE_INVALID));
        assert!(is_certificate_error(&web_error_code(1).to_string()));
        assert!(is_certificate_error(&web_error_code(2).to_string()));
        assert!(!is_certificate_error(web_error_code(12)));
    }

    #[test]
    fn only_failures_a_retry_can_fix_are_transient() {
        // A console whose web service starts on demand answers the first
        // request with a reset and the second one normally.
        assert!(super::is_transient_failure(&web_error_code(12)));
        assert!(super::is_transient_failure(&web_error_code(10)));
        assert!(super::is_transient_failure("server_unreachable"));
        // Retrying these is either pointless or harmful: the name will not
        // resolve by waiting, a timeout already waited, and a certificate needs
        // a decision.
        assert!(!super::is_transient_failure(&web_error_code(13)));
        assert!(!super::is_transient_failure(&web_error_code(7)));
        assert!(!super::is_transient_failure(&web_error_code(5)));
        assert!(!super::is_transient_failure("a sentence, not a code"));
    }

    #[test]
    fn a_status_this_build_does_not_know_still_gets_an_answer() {
        assert_eq!(web_error_code(9_999), super::UNKNOWN);
        assert_eq!(web_error_code(-1), super::UNKNOWN);
    }

    #[test]
    fn a_crashed_page_reads_as_a_name_not_a_debug_printed_enum() {
        // 0 is what a user sees when the browser process of a tab exits; the
        // debug form of that number is what used to reach the interface.
        assert_eq!(super::process_failed_code(0), super::BROWSER_PROCESS_EXITED);
        assert!(super::is_process_failure(super::process_failed_code(1)));
        // A dead browser process needs a new helper; a dead renderer does not.
        assert!(super::is_fatal_process_failure(super::process_failed_code(0)));
        assert!(!super::is_fatal_process_failure(super::process_failed_code(1)));
        assert!(!super::is_fatal_process_failure(super::process_failed_code(6)));
        // Enum values this build has no name for are not treated as harmless.
        assert_eq!(
            super::process_failed_code(42),
            super::UNKNOWN_PROCESS_EXITED
        );
        assert!(super::is_fatal_process_failure(
            super::process_failed_code(42)
        ));
        // A load failure is not a process failure, and the reverse.
        assert!(!super::is_process_failure(super::AUTHENTICATION_REQUIRED));
        assert!(!super::is_fatal_process_failure(&web_error_code(5)));
    }

    #[test]
    fn every_status_maps_to_a_listed_code() {
        for status in 0..=18 {
            let code = web_error_code(status);
            assert!(
                super::is_known_code(code),
                "{status} produced `{code}`, which the list does not contain"
            );
        }
        // A sentence is not a code, and the application relies on that to show
        // its own messages verbatim.
        assert!(!super::is_known_code("the helper exited"));
    }
}
