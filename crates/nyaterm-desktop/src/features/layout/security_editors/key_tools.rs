use gpui::{AnyElement, Context, Entity, Window, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_transport::ssh_keys::SshPrivateKeyFormat;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaDialogWindowExt as _, NyaInputShell, NyaInputState,
    NyaScrollable, NyaTabItem, NyaTabs,
};

use crate::features::NyaTermApp;

impl NyaTermApp {
    pub(in crate::features) fn key_tools_view(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(state) = self.security.key_tools.as_ref() else {
            return div().into_any_element();
        };
        let palette = self.theme_palette();
        let busy = state.busy;
        let field = |id: &'static str, label: String, input: &Entity<NyaInputState>| {
            div().w_full().flex().flex_col().gap_1().child(label).child(
                div()
                    .w_full()
                    .h(px(self.effective_ui_metrics().form_control_height()))
                    .child(
                        NyaInputShell::new(id, input)
                            .height(px(self.effective_ui_metrics().form_control_height())),
                    ),
            )
        };
        let formats = [
            (
                SshPrivateKeyFormat::Original,
                t!("securityAuth.originalKey").into_owned(),
            ),
            (SshPrivateKeyFormat::OpenSsh, "OpenSSH".to_string()),
            (SshPrivateKeyFormat::Pkcs8Pem, "PKCS#8 PEM".to_string()),
        ];
        let index = formats
            .iter()
            .position(|(f, _)| *f == state.format)
            .unwrap_or_default();
        let mut body = div()
            .id("ssh-key-tools")
            .flex()
            .flex_col()
            .w_full()
            .gap_2()
            .max_h(px(
                (f32::from(window.viewport_size().height) - 180.).clamp(120., 540.)
            ))
            .overflow_y_scrollbar()
            .text_xs()
            .text_color(rgb(palette.text))
            .child(state.target.name.clone())
            .child(t!("securityAuth.privateFormat"))
            .child(
                NyaTabs::new("ssh-format")
                    .items(
                        formats
                            .iter()
                            .map(|(_, s)| NyaTabItem::new(s.clone()).disabled(busy)),
                    )
                    .selected_index(index)
                    .on_select(cx.listener(move |app, index: &usize, _, cx| {
                        if let Some(s) = &mut app.security.key_tools {
                            s.format = formats[*index].0;
                            if s.retry.take().is_some() {
                                s.password.update(cx, |input, cx| input.discard_content(cx));
                            }
                            s.error = None;
                            s.exported = false;
                            cx.notify();
                        }
                    })),
            )
            .child(
                div()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("securityAuth.keyFileWarning")),
            );
        if state.retry.is_some() {
            body = body.child(field(
                "ssh-unlock",
                t!("securityAuth.passphrase").into_owned(),
                &state.password,
            ));
        }
        if let Some(error) = &state.error {
            body = body.child(div().text_color(rgb(palette.danger)).child(error.clone()));
        } else if state.exported {
            body = body.child(
                div()
                    .text_color(rgb(palette.success))
                    .child(t!("securityAuth.fileSaved")),
            );
        }
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .justify_end()
            .child(
                NyaButton::new("ssh-close", t!("common.close"))
                    .form_control()
                    .on_click(cx.listener(|app, _, window, cx| {
                        app.security.key_tools = None;
                        window.close_nya_dialog(cx);
                        cx.notify();
                    })),
            )
            .child(
                NyaButton::new("ssh-export-public", t!("securityAuth.exportPublic"))
                    .form_control()
                    .disabled(busy)
                    .on_click(
                        cx.listener(|app, _, window, cx| app.submit_key_tools(true, window, cx)),
                    ),
            )
            .child(
                NyaButton::new("ssh-submit", t!("securityAuth.exportPrivate"))
                    .form_control()
                    .variant(NyaButtonVariant::Primary)
                    .loading(busy)
                    .disabled(busy)
                    .on_click(
                        cx.listener(|app, _, window, cx| app.submit_key_tools(false, window, cx)),
                    ),
            );
        div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .child(body)
            .child(buttons)
            .into_any_element()
    }
}
