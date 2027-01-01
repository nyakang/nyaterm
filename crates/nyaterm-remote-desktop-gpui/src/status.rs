use gpui::{App, FontWeight, SharedString, Window, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_remote_desktop::{
    CertificatePromptReason, RdpCertificateRequest, RdpCertificateResponse,
};
use nyaterm_ui::{ThemePalette, small_button};
pub fn certificate(
    palette: ThemePalette,
    session_id: &str,
    request: &RdpCertificateRequest,
    reason: &CertificatePromptReason,
    listener: impl Fn(&RdpCertificateResponse, &mut Window, &mut App) + 'static,
) -> gpui::Div {
    let listener = std::rc::Rc::new(listener);
    let button = |response| {
        let listener = listener.clone();
        move |_: &gpui::ClickEvent, w: &mut Window, cx: &mut App| listener(&response, w, cx)
    };
    let changed = matches!(reason, CertificatePromptReason::Changed { .. });
    let title = if changed {
        t!("remoteDesktop.certificateChangedTitle")
    } else {
        t!("remoteDesktop.certificateTitle")
    };
    let remember_label = if changed {
        t!("remoteDesktop.replaceCertificate")
    } else {
        t!("remoteDesktop.trustAndRemember")
    };
    let risk_detail = match reason {
        CertificatePromptReason::FirstUse => String::new(),
        CertificatePromptReason::Changed {
            previous_fingerprint,
            presented_fingerprint,
        } => format!(
            "{}\n{}: {}\n{}: {}",
            t!("remoteDesktop.certificateChangedWarning"),
            t!("remoteDesktop.previousFingerprint"),
            previous_fingerprint,
            t!("remoteDesktop.presentedFingerprint"),
            presented_fingerprint,
        ),
    };

    let certificate_detail = format!(
        "{}:{}\nSHA-256 {}\nSubject: {}\nIssuer: {}\nValid: {} to {}",
        request.host,
        request.port,
        request.sha256_fingerprint,
        request.subject.as_deref().unwrap_or("unknown"),
        request.issuer.as_deref().unwrap_or("unknown"),
        request.valid_from.as_deref().unwrap_or("unknown"),
        request.valid_to.as_deref().unwrap_or("unknown")
    );
    let detail = if risk_detail.is_empty() {
        certificate_detail
    } else {
        format!("{risk_detail}\n\n{certificate_detail}")
    };
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_3()
        .px_6()
        .bg(rgb(0x000000))
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_SUBTITLE_REMS)
                .font_weight(FontWeight(600.))
                .text_color(rgb(palette.warning))
                .child(title),
        )
        .child(
            div()
                .max_w(px(620.))
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_dimmed))
                .child(detail),
        )
        .child(
            div()
                .flex()
                .gap_2()
                .child(small_button(
                    palette,
                    format!("rdp-cert-reject-{session_id}"),
                    t!("remoteDesktop.reject"),
                    button(RdpCertificateResponse::Reject),
                ))
                .when(!changed, |this| {
                    this.child(small_button(
                        palette,
                        format!("rdp-cert-once-{session_id}"),
                        t!("remoteDesktop.trustOnce"),
                        button(RdpCertificateResponse::TrustOnce),
                    ))
                })
                .child(small_button(
                    palette,
                    format!("rdp-cert-remember-{session_id}"),
                    remember_label,
                    button(RdpCertificateResponse::TrustAndRemember),
                )),
        )
}

pub fn status(
    palette: ThemePalette,
    title: &'static str,
    detail: impl Into<SharedString>,
) -> impl IntoElement {
    let detail: SharedString = detail.into();

    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .bg(rgb(0x000000))
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                .font_weight(FontWeight(600.))
                .text_color(rgb(palette.text))
                .child(title),
        )
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_dimmed))
                .child(detail),
        )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerKeyAction {
    Reject,
    TrustOnce,
    Remember,
}

impl ServerKeyAction {
    fn choices(changed: bool) -> &'static [Self] {
        if changed {
            &[Self::Reject, Self::Remember]
        } else {
            &[Self::Reject, Self::TrustOnce, Self::Remember]
        }
    }
}

pub fn server_key(
    palette: ThemePalette,
    session_id: &str,
    request: &nyaterm_remote_desktop::VncServerKeyRequest,
    previous: Option<&str>,
    listener: impl Fn(&ServerKeyAction, &mut Window, &mut App) + 'static,
) -> gpui::AnyElement {
    let listener = std::rc::Rc::new(listener);
    let changed = previous.is_some();
    let detail = format!(
        "{}:{}\nRSA {} bits\n{}\n{}",
        request.host,
        request.port,
        request.key_bits,
        request.sha256_fingerprint,
        previous
            .map(|key| format!("{}: {key}", t!("remoteDesktop.previousFingerprint")))
            .unwrap_or_default()
    );
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_3()
        .px_6()
        .bg(rgb(palette.surface))
        .child(div().text_color(rgb(palette.warning)).child(if changed {
            t!("remoteDesktop.certificateChangedWarning")
        } else {
            t!("remoteDesktop.vncServerKeyVerify")
        }))
        .child(
            div()
                .max_w(px(620.))
                .text_color(rgb(palette.text_dimmed))
                .child(detail),
        )
        .child(
            div()
                .flex()
                .gap_2()
                .children(ServerKeyAction::choices(changed).iter().map(|action| {
                    let (suffix, label) = match action {
                        ServerKeyAction::Reject => ("reject", t!("remoteDesktop.reject")),
                        ServerKeyAction::TrustOnce => ("once", t!("remoteDesktop.trustOnce")),
                        ServerKeyAction::Remember => {
                            ("remember", t!("remoteDesktop.vncTrustAndRemember"))
                        }
                    };
                    let listener = listener.clone();
                    let id = format!("vnc-key-{suffix}-{session_id}");
                    div().debug_selector(|| id.clone()).child(small_button(
                        palette,
                        id,
                        label,
                        move |_, window, cx| listener(action, window, cx),
                    ))
                })),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::ServerKeyAction::{self, Reject, Remember, TrustOnce};

    #[test]
    fn changed_vnc_keys_require_explicit_replacement_or_rejection() {
        assert_eq!(
            ServerKeyAction::choices(false),
            &[Reject, TrustOnce, Remember]
        );
        assert_eq!(ServerKeyAction::choices(true), &[Reject, Remember]);
    }
}
