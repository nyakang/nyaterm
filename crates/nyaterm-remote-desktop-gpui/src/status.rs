use gpui::{App, FontWeight, SharedString, Window, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_remote_desktop::{
    CertificatePromptReason, RdpCertificateRequest, RdpCertificateResponse,
};
use nyaterm_ui::{ThemePalette, small_button};
pub fn certificate(
    palette: ThemePalette,
    session_id: &str,
    request: RdpCertificateRequest,
    reason: CertificatePromptReason,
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
    let risk_detail = match &reason {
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
