use crate::features::NyaTermApp;
use crate::features::terminal::command_suggestions::{
    SUGGESTION_OVERLAY_FOOTER_HEIGHT, SUGGESTION_OVERLAY_HEADER_HEIGHT, SuggestionOverlayPolicy,
    SuggestionOverlayTarget, suggestion_overlay_desired_height,
};
use crate::models::{
    CredentialAutofillTarget, credential_autofill_target_display_name,
    credential_autofill_target_subtitle,
};
use gpui::prelude::*;
use gpui::{
    Bounds, Context, FontWeight, IntoElement, Pixels, SharedString, anchored, div, point, px, rgb,
    rgba, svg,
};
use nyaterm_core::{CredentialPromptKind, truncate_preview};
use nyaterm_ui::NyaScrollable;
use rust_i18n::t;

impl NyaTermApp {
    pub(in crate::features) fn credential_suggestions_overlay(
        &self,
        viewport_bounds: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let Some(state) = self.terminal.assist.credential_suggestions.as_ref() else {
            return div().into_any_element();
        };
        if state.matches.is_empty() {
            return div().into_any_element();
        }

        let Some((cursor_row, cursor_col)) =
            self.suggestion_cursor_cell_for_session(&state.session_id, cx)
        else {
            return div().into_any_element();
        };
        let menu_w = 340.0_f32;
        let menu_h = suggestion_overlay_desired_height(state.matches.len(), 36.0);
        let Some(placement) = self.suggestion_overlay_position_for_session_in_bounds(
            Some(&state.session_id),
            SuggestionOverlayTarget {
                cursor: (cursor_row, cursor_col),
                menu_size: (menu_w, menu_h),
            },
            viewport_bounds,
            SuggestionOverlayPolicy::Adaptive {
                minimum_height: suggestion_overlay_desired_height(1, 36.0),
            },
        ) else {
            return div().into_any_element();
        };

        let title = t!(match state.kind {
            CredentialPromptKind::Password => "credentialAutofill.passwordTitle",
            CredentialPromptKind::Username => "credentialAutofill.usernameTitle",
        });
        let kind_icon = match state.kind {
            CredentialPromptKind::Password => "icons/auth.svg",
            CredentialPromptKind::Username => "icons/sessions.svg",
        };
        let footer = format!(
            "↑↓ {} · Enter {} · Esc {}",
            t!("credentialAutofill.select"),
            t!("credentialAutofill.fill"),
            t!("credentialAutofill.dismiss")
        );

        let mut list = div()
            .id(SharedString::from("credential-suggestions-list"))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar();

        for (index, credential) in state.matches.iter().enumerate() {
            let selected = state.selected_index == Some(index);
            let clicked_candidate = credential.clone();
            let row_key = match credential {
                CredentialAutofillTarget::Vault(candidate) => {
                    format!("vault:{}", candidate.candidate_key().ui_key())
                }
                CredentialAutofillTarget::Otp(otp) => format!("otp:{}", otp.id),
            };
            list = list.child(
                div()
                    .id(SharedString::from(format!(
                        "credential-suggestion-{row_key}"
                    )))
                    .h(px(36.))
                    .flex_none()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_l_2()
                    .border_color(rgb(if selected {
                        palette.primary
                    } else {
                        palette.surface
                    }))
                    .bg(rgb(if selected {
                        palette.hover
                    } else {
                        palette.surface
                    }))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_credential_suggestion(clicked_candidate.clone(), cx);
                    }))
                    .child(svg().size(px(14.)).flex_none().path(kind_icon).text_color(
                        if selected {
                            rgb(palette.accent)
                        } else {
                            rgb(palette.text_dimmed)
                        },
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                            .text_color(rgb(palette.text))
                                            .child(truncate_preview(
                                                &credential_autofill_target_display_name(
                                                    credential,
                                                ),
                                                36,
                                            )),
                                    )
                                    .when(credential.is_otp(), |row| {
                                        row.child(
                                            div()
                                                .flex_none()
                                                .px(px(4.))
                                                .rounded(px(3.))
                                                .bg(rgb(palette.hover))
                                                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                                .text_color(rgb(palette.accent))
                                                .child(t!("credentialAutofill.otpBadge")),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                    .text_color(rgb(palette.text_dimmed))
                                    .child(truncate_preview(
                                        credential_autofill_target_subtitle(credential),
                                        40,
                                    )),
                            ),
                    ),
            );
        }

        let menu = div()
            .id(SharedString::from("credential-suggestions-overlay"))
            .debug_selector(|| "credential-suggestions-overlay".into())
            .relative()
            .occlude()
            .w(px(placement.width))
            .h(px(placement.height))
            .flex()
            .flex_col()
            .rounded_lg()
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgba((palette.surface << 8) | 0xf2))
            .shadow_lg()
            .overflow_hidden()
            .child(
                div()
                    .h(px(SUGGESTION_OVERLAY_HEADER_HEIGHT))
                    .flex_none()
                    .px_2()
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .font_weight(FontWeight(600.))
                            .text_color(rgb(palette.text_dimmed))
                            .child(
                                svg()
                                    .size(px(12.))
                                    .path(kind_icon)
                                    .text_color(rgb(palette.text_dimmed)),
                            )
                            .child(title),
                    )
                    .child(
                        div()
                            .ml_auto()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_dimmed))
                            .child(format!("{}", state.matches.len())),
                    ),
            )
            .child(list)
            .child(
                div()
                    .h(px(SUGGESTION_OVERLAY_FOOTER_HEIGHT))
                    .flex_none()
                    .px_2()
                    .border_t_1()
                    .border_color(rgb(palette.border))
                    .flex()
                    .items_center()
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(palette.text_dimmed))
                    .child(footer),
            )
            .into_any_element();
        anchored()
            .position(point(px(placement.x), px(placement.y)))
            .snap_to_window()
            .child(menu)
            .into_any_element()
    }
}
