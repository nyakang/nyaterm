use nyaterm_i18n::t;

use nyaterm_remote_desktop::{RdpError, RdpErrorKind, RemoteDesktopError};

/// Render an RDP error for the status bar.
///
/// `auth_disabled` is true when the source connection uses "No authentication":
/// those sessions deliberately skip NLA, so the generic "enable NLA" advice
/// would tell the user to flip a switch the app ignores for that connection.
pub(in crate::features::remote_desktop) fn format_rdp_error(
    error: &RdpError,
    auth_disabled: bool,
) -> String {
    if let Some(guidance) = rdp_error_guidance(&error.message, auth_disabled) {
        return guidance;
    }
    let category = match error.kind {
        RdpErrorKind::ResourceExhausted => "Remote desktop resources exhausted",
        RdpErrorKind::Authentication => "Authentication failed",
        RdpErrorKind::CertificateRejected => "Certificate rejected",
        RdpErrorKind::Timeout => "Connection timed out",
        RdpErrorKind::ConnectionRefused => "Connection refused",
        RdpErrorKind::Tls => "RDP TLS connection failed",
        RdpErrorKind::Transport => "RDP transport interrupted",
        RdpErrorKind::Session => "RDP session terminated",
        RdpErrorKind::Clipboard => "RDP clipboard failed",
        RdpErrorKind::Negotiation => "RDP negotiation failed",
        RdpErrorKind::HelperMissing => "RDP helper is missing",
        RdpErrorKind::HelperCrashed => "RDP helper crashed",
        RdpErrorKind::Ipc => "RDP helper communication failed",
        RdpErrorKind::Protocol => "RDP protocol error",
        RdpErrorKind::Unsupported => "RDP feature is unsupported",
    };
    format!("{category}: {}", sanitize_error_message(&error.message))
}

/// True when the helper reported the server refusing a non-CredSSP negotiation.
///
/// IronRDP renders `HYBRID_REQUIRED_BY_SERVER` as "server requires Enhanced RDP
/// Security with CredSSP", which contains the word CredSSP even though no
/// authentication was attempted. Both the status text and the automatic NLA
/// retry must key off the stable server-side signal, not the error category.
pub(in crate::features::remote_desktop) fn rdp_error_requires_nla(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("hybrid_required_by_server")
        || lower.contains("enhanced rdp security with credssp")
}

/// Only the server's selected protocol determines this mismatch. The client's
/// HYBRID advertisement alone says nothing about the server's capabilities.
fn server_selected_protocol(message: &str, protocol: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower
        .split_once("server selected ")
        .is_some_and(|(_, selected)| {
            selected
                .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
                .next()
                == Some(protocol)
        })
}

pub(in crate::features::remote_desktop) fn rdp_error_standard_security_selected(
    message: &str,
) -> bool {
    server_selected_protocol(message, "standard_rdp_security")
}

fn rdp_error_tls_selected(message: &str) -> bool {
    server_selected_protocol(message, "ssl")
}

/// Upgrade only a server's explicit NLA requirement; never change a configured
/// security policy in response to a different selected protocol.
pub(in crate::features::remote_desktop) fn rdp_error_should_retry_with_nla(message: &str) -> bool {
    rdp_error_requires_nla(message)
        && !rdp_error_standard_security_selected(message)
        && !rdp_error_tls_selected(message)
}

pub(in crate::features::remote_desktop) fn rdp_error_is_logon_failure(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("status_logon_failure") || lower.contains("0xc000006d")
}

/// Actionable, localized text for the handful of errors users actually hit.
/// Returns `None` for everything else so the raw category/message still shows.
pub(in crate::features::remote_desktop) fn rdp_error_guidance(
    message: &str,
    auth_disabled: bool,
) -> Option<String> {
    if rdp_error_standard_security_selected(message) {
        return Some(t!("remoteDesktop.rdpStandardSecurityUnsupported").to_string());
    }
    if rdp_error_tls_selected(message) {
        return Some(t!("remoteDesktop.rdpTlsSelected").to_string());
    }
    if rdp_error_requires_nla(message) {
        return Some(if auth_disabled {
            t!("remoteDesktop.rdpNlaRequiredNoAuth").to_string()
        } else {
            t!("remoteDesktop.rdpNlaRequired").to_string()
        });
    }
    if rdp_error_is_logon_failure(message) {
        return Some(t!("remoteDesktop.rdpLogonFailed").to_string());
    }
    None
}

/// Remove the two duplication patterns in the helper's error chain:
/// ironrdp's `[context] context: ...` Display, and `error_chain()` appending a
/// `caused by` whose text is already present in the top-level message.
fn sanitize_error_message(message: &str) -> String {
    let mut text = message.trim().to_string();
    if let Some((context, rest)) = text
        .strip_prefix('[')
        .and_then(|text| text.split_once("] "))
        && let Some((repeated, detail)) = rest.split_once(": ")
        && repeated == context
    {
        text = detail.to_string();
    }
    const CAUSED_BY: &str = ", caused by: ";
    if let Some(pos) = text.find(CAUSED_BY) {
        let cause = text[pos + CAUSED_BY.len()..].to_string();
        let head = text[..pos].to_string();
        if !cause.is_empty() && head.contains(&cause) {
            text = head;
        }
    }
    text
}

/// Return the panel summary and the selectable technical detail.
pub(in crate::features::remote_desktop) fn format_remote_desktop_error(
    error: &RemoteDesktopError,
    auth_disabled: bool,
    native_backend: bool,
) -> (String, String) {
    use nyaterm_remote_desktop::RemoteDesktopErrorCategory::{Session, Timeout, Transport};

    let detail = sanitize_error_message(&error.message);
    if let Some(guidance) = rdp_error_guidance(&error.message, auth_disabled) {
        return (guidance, detail);
    }
    let categorized = format!("{:?}: {detail}", error.category);
    // Native disconnect messages already explain the failure in the UI language.
    if native_backend
        && matches!(error.category, Session | Timeout | Transport)
        && !detail.is_empty()
    {
        (detail, categorized)
    } else {
        (categorized, detail)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        format_rdp_error, format_remote_desktop_error, rdp_error_requires_nla,
        rdp_error_should_retry_with_nla, rdp_error_standard_security_selected,
        sanitize_error_message,
    };
    use nyaterm_remote_desktop::{RdpError, RdpErrorKind, RemoteDesktopError};

    #[test]
    fn native_disconnect_categories_stay_in_technical_details() {
        for kind in [
            RdpErrorKind::Session,
            RdpErrorKind::Timeout,
            RdpErrorKind::Transport,
        ] {
            let message = "远程会话已结束。";
            let error = RemoteDesktopError::from(RdpError::new(kind, message.to_string()));
            let (summary, detail) = format_remote_desktop_error(&error, false, true);
            assert_eq!(summary, message);
            assert_eq!(detail, format!("{kind:?}: {message}"));
            assert_eq!(
                format_remote_desktop_error(&error, false, false),
                (detail, summary)
            );
        }
    }

    #[test]
    fn negotiation_rejection_is_recognized_despite_credssp_wording() {
        nyaterm_i18n::preload().expect("catalog");
        let message = "[negotiation failure] negotiation failure: server requires Enhanced RDP Security with CredSSP, caused by: negotiation failure";
        assert!(rdp_error_requires_nla(message));
        let error = RdpError::new(RdpErrorKind::Authentication, message.to_string());
        assert!(format_rdp_error(&error, false).contains("NLA"));
    }

    #[test]
    fn standard_security_negotiation_explains_backend_limit() {
        nyaterm_i18n::preload().expect("catalog");
        let message = "Negotiation: [Initiation] reason: client advertised HYBRID | HYBRID_EX, but server selected STANDARD_RDP_SECURITY";
        assert!(rdp_error_standard_security_selected(message));
        assert!(!rdp_error_requires_nla(message));
        let (rendered, _) = format_remote_desktop_error(
            &RemoteDesktopError::from(RdpError::new(
                RdpErrorKind::Negotiation,
                message.to_string(),
            )),
            false,
            false,
        );
        assert!(
            rendered.contains("TLS"),
            "guidance should explain the TLS requirement: {rendered}"
        );
        // Neither NLA setting enables standard RDP security in the helper.
        assert!(!rendered.contains("启用 NLA") && !rendered.contains("Enable NLA"));
    }

    #[test]
    fn standard_security_error_does_not_trigger_nla_flip() {
        // The exact #1451 message: NLA is advertised but the server only offers
        // standard security. Enabling NLA here would replay the failed handshake.
        let mismatch = "Negotiation: [Initiation] reason: client advertised HYBRID | HYBRID_EX, but server selected STANDARD_RDP_SECURITY";
        assert!(!rdp_error_requires_nla(mismatch));
        assert!(rdp_error_standard_security_selected(mismatch));
        assert!(!rdp_error_should_retry_with_nla(mismatch));

        // The reverse signal (server demands CredSSP) must still auto-retry.
        let demands_nla = "server requires Enhanced RDP Security with CredSSP";
        assert!(rdp_error_should_retry_with_nla(demands_nla));
    }

    #[test]
    fn tls_and_other_selections_do_not_claim_standard_security_or_change_nla() {
        let tls = "client advertised HYBRID | HYBRID_EX, but server selected SSL";
        assert!(super::rdp_error_tls_selected(tls));
        assert!(!rdp_error_standard_security_selected(tls));
        assert!(!rdp_error_should_retry_with_nla(tls));
        for selected in [
            "HYBRID",
            "SSL_WITH_UNKNOWN_SUFFIX",
            "STANDARD_RDP_SECURITY_OTHER",
            "RDSAAD",
        ] {
            let message = format!("client advertised HYBRID, but server selected {selected}");
            assert!(!rdp_error_standard_security_selected(&message));
            assert!(!super::rdp_error_tls_selected(&message));
        }
        assert!(!rdp_error_standard_security_selected(
            "client advertised HYBRID"
        ));
    }

    #[test]
    fn mutual_nla_signals_do_not_cross_classify() {
        // A server-demanding-NLA message must not be read as standard-only.
        assert!(!rdp_error_standard_security_selected(
            "server requires Enhanced RDP Security with CredSSP"
        ));
        // Plain TLS requirements must not trigger the disable-NLA guidance.
        assert!(!rdp_error_standard_security_selected(
            "SSL_REQUIRED_BY_SERVER"
        ));
        // An unrelated HYBRID mention without an advertisement is not enough.
        assert!(!rdp_error_standard_security_selected(
            "HYBRID_REQUIRED_BY_SERVER"
        ));
    }

    #[test]
    fn tls_only_negotiation_requirements_do_not_trigger_nla_recovery() {
        for message in [
            "SSL_REQUIRED_BY_SERVER",
            "server requires Enhanced RDP Security with TLS",
            "NLA negotiation: STATUS_LOGON_FAILURE",
        ] {
            assert!(!rdp_error_requires_nla(message));
        }
    }

    #[test]
    fn no_auth_negotiation_rejection_gets_dedicated_guidance() {
        nyaterm_i18n::preload().expect("catalog");
        let message = "server requires Enhanced RDP Security with CredSSP";
        let generic = format_rdp_error(
            &RdpError::new(RdpErrorKind::Authentication, message.to_string()),
            false,
        );
        let no_auth = format_rdp_error(
            &RdpError::new(RdpErrorKind::Authentication, message.to_string()),
            true,
        );
        assert_ne!(generic, no_auth);
        // Both are guidance, not the raw "Authentication failed: ..." fallback.
        assert!(!generic.starts_with("Authentication failed:"));
        assert!(!no_auth.starts_with("Authentication failed:"));
    }

    #[test]
    fn logon_failure_is_reported_as_bad_credentials() {
        nyaterm_i18n::preload().expect("catalog");
        let message = "[CredSSP] STATUS_LOGON_FAILURE [0xc000006d]";
        assert!(!rdp_error_requires_nla(message));
        let error = RdpError::new(RdpErrorKind::Authentication, message.to_string());
        let rendered = format_rdp_error(&error, false);
        assert!(!rendered.starts_with("Authentication failed:"));
        assert_ne!(rendered, sanitize_error_message(message));
    }

    #[test]
    fn error_chain_duplication_is_collapsed() {
        let message = "[negotiation failure] negotiation failure: server requires Enhanced RDP Security with CredSSP, caused by: server requires Enhanced RDP Security with CredSSP";
        assert_eq!(
            sanitize_error_message(message),
            "server requires Enhanced RDP Security with CredSSP"
        );
    }

    #[test]
    fn arbitrary_error_text_is_preserved_without_invalid_byte_slices() {
        for message in [
            "",
            "] transport error",
            "连接失败 [0x123] detail",
            "é] detail",
            "[上下文] different: detail",
            "[context] context",
            "[context]",
            "failure, caused by: a different cause",
        ] {
            assert_eq!(sanitize_error_message(message), message);
        }
        assert_eq!(sanitize_error_message("[上下文] 上下文: 原因"), "原因");
    }

    #[test]
    fn unrelated_errors_keep_the_category_prefix() {
        let error = RdpError::new(RdpErrorKind::Transport, "interrupted".to_string());
        assert_eq!(
            format_rdp_error(&error, false),
            "RDP transport interrupted: interrupted"
        );
    }
}
