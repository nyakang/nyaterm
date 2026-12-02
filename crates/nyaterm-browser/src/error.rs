//! Stable browser error vocabulary shared with the independent helper.
pub use nyaterm_native_protocol::browser::error::{
    ALL_CODES, AUTHENTICATION_REQUIRED, BROWSER_PROCESS_EXITED, CERTIFICATE_INVALID,
    CERTIFICATE_STATUSES, GPU_PROCESS_EXITED, PLUGIN_PROCESS_EXITED, PROCESS_FAILURE_CODES,
    RENDER_PROCESS_EXITED, RENDER_PROCESS_UNRESPONSIVE, SANDBOX_HELPER_EXITED, TRANSIENT_STATUSES,
    UNKNOWN, UNKNOWN_PROCESS_EXITED, UTILITY_PROCESS_EXITED, is_certificate_error,
    is_fatal_process_failure, is_known_code, is_process_failure, is_transient_failure,
    process_failed_code, web_error_code,
};
