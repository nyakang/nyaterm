use gpui::{Context, KeyDownEvent, div, prelude::*, px, rgb};
use nyaterm_core::models::credentials::CredentialAuthSource;
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaButton, NyaCheckbox, NyaInput, NyaPopover, NyaPopoverAlign, NyaPopoverPlacement,
    NyaScrollable,
};

use crate::features::{NyaTermApp, text_inputs::TextInputSetup};
use crate::models::SecurityCredentialEditorState;

impl NyaTermApp {
    pub(super) fn credential_account_picker(
        &mut self,
        editor: &SecurityCredentialEditorState,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let palette = self.theme_palette();
        let busy = self.security.editor_busy();
        let unsupported = matches!(editor.auth_source, CredentialAuthSource::Unsupported(_));
        let search = self.text_input(
            "security.editor.cred-account-search",
            &editor.account_search,
            TextInputSetup {
                placeholder: t!("credentialManager.searchAccounts").to_string().into(),
                ..Default::default()
            },
            cx,
        );
        search.update(cx, |input, cx| input.set_disabled(busy || unsupported, cx));
        let query = editor.account_search.trim().to_lowercase();
        let mut rows = div().flex().flex_col().gap_1();
        let accounts = self.security.passwords();
        let mut count = 0;
        for account in accounts {
            if !query.is_empty()
                && !account.name.to_lowercase().contains(&query)
                && !account.username.to_lowercase().contains(&query)
            {
                continue;
            }
            count += 1;
            let id = account.id.clone();
            let selector = format!("credential-account-row-{id}");
            let checkbox = NyaCheckbox::new(format!("credential-account-{id}"))
                .menu_row()
                .label(format!("{} · {}", account.name, account.username))
                .checked(editor.account_ids.contains(&id))
                .disabled(busy || unsupported)
                .detail(if account.has_password {
                    String::new()
                } else {
                    t!("credentialManager.accountNoPassword").to_string()
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.security.toggle_credential_account(&id);
                    cx.notify();
                }));
            rows = rows.child(
                div()
                    .debug_selector(move || selector.clone())
                    .child(checkbox),
            );
        }
        // Missing selections remain visible and removable, even while filtering.
        for id in &editor.account_ids {
            if accounts.iter().any(|account| &account.id == id) {
                continue;
            }
            count += 1;
            let id = id.clone();
            let selector = format!("credential-account-row-{id}");
            let checkbox = NyaCheckbox::new(format!("credential-account-missing-{id}"))
                .menu_row()
                .label(format!(
                    "{} · {}",
                    t!("credentialManager.accountMissing"),
                    id
                ))
                .checked(true)
                .disabled(busy || unsupported)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.security.toggle_credential_account(&id);
                    cx.notify();
                }));
            rows = rows.child(
                div()
                    .debug_selector(move || selector.clone())
                    .child(checkbox),
            );
        }
        if count == 0 {
            rows = rows.child(
                div()
                    .text_xs()
                    .child(t!("credentialManager.noMatchingAccounts")),
            );
        }
        let content = div()
            .key_context("CredentialAccountPickerMenu")
            .w(px(400.))
            .flex()
            .flex_col()
            .gap_2()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    if let Some(editor) = this.security.credential_editor_mut() {
                        editor.account_picker_open = false;
                    }
                    window.focus(this.security.credential_account_trigger_focus(), cx);
                    cx.notify();
                }
                // Enter belongs to the search/checkbox, never to the enclosing Save button.
                if matches!(event.keystroke.key.as_str(), "enter" | "escape") {
                    cx.stop_propagation();
                }
            }))
            .child(
                div()
                    .w_full()
                    .h(px(self.effective_ui_metrics().form_control_height()))
                    .child(
                        NyaInput::new(&search).text_size(nyaterm_ui::typography::UI_COMPACT_REMS),
                    ),
            )
            .child(div().max_h(px(240.)).overflow_y_scrollbar().child(rows));
        let summary = t!(
            "credentialManager.selectedAccounts",
            count = editor.account_ids.len()
        )
        .to_string();
        let trigger = NyaButton::new("credential-accounts-trigger", summary)
            .input_surface()
            .full_width()
            .label_left()
            .height(px(self.effective_ui_metrics().form_control_height()))
            .track_focus(self.security.credential_account_trigger_focus())
            .disabled(busy || unsupported)
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(editor) = this.security.credential_editor_mut() {
                    editor.account_picker_open = !editor.account_picker_open;
                    if editor.account_picker_open {
                        window.focus(&search.read(cx).component_focus_handle(cx), cx);
                    } else {
                        window.focus(this.security.credential_account_trigger_focus(), cx);
                    }
                }
                cx.notify();
            }));
        div()
            .key_context("CredentialAccountPicker")
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .child(t!("credentialManager.linkedAccounts")),
            )
            .child(
                NyaPopover::new("credential-accounts-popover", trigger, content)
                    .placement(NyaPopoverPlacement::Bottom)
                    .align(NyaPopoverAlign::Start)
                    .trigger_click(false)
                    .open(editor.account_picker_open)
                    .on_open_change(cx.listener(|this, open, window, cx| {
                        if let Some(editor) = this.security.credential_editor_mut() {
                            editor.account_picker_open = *open;
                        }
                        if !open {
                            window.focus(this.security.credential_account_trigger_focus(), cx);
                        }
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(if unsupported {
                        t!("credentialManager.sourceUnsupported")
                    } else {
                        t!("credentialManager.groupFollows")
                    }),
            )
    }
}
