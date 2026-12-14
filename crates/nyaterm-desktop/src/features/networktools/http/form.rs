//! The HTTP configuration window layout.
//!
//! Renders from draft snapshots only; the only IO is the deferred directory
//! picker (in the parent module) and the store save submitted on confirmation.

use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px, rgb};
use nyaterm_core::models::networktools::DEFAULT_HTTP_BIND_ADDRESS;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaScrollable, NyaSelectOption, NyaSwitch};
use rust_i18n::t;

use crate::features::NyaTermApp;
use crate::features::networktools::common::form::{
    caption_row, field_with_caption, field_with_error, plain_caption, section, switch_row,
};
use crate::features::networktools::common::ids;
use crate::features::text_inputs::TextInputSetup;

use super::{KIND, config_input_id, validation};

impl NyaTermApp {
    pub(in crate::features) fn http_config_window_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let draft = self.networktools.http_draft();
        let status_message = self.networktools.status_message(KIND).map(str::to_string);
        let port_value = self
            .http_config_input_value("port", cx)
            .unwrap_or_else(|| draft.port.to_string());
        let root_value = self
            .http_config_input_value("root", cx)
            .unwrap_or_else(|| draft.root_dir.clone());
        let timeout_value = self
            .http_config_input_value("timeout", cx)
            .unwrap_or_else(|| draft.io_timeout_secs.to_string());
        let idle_value = self
            .http_config_input_value("idle-timeout", cx)
            .unwrap_or_else(|| draft.idle_timeout_secs.to_string());
        let connections_value = self
            .http_config_input_value("connections", cx)
            .unwrap_or_else(|| draft.max_connections.to_string());
        let root_probe = self.networktools.root_dir_probe(KIND, root_value.trim());
        let errors = validation::field_errors(
            &draft.bind_address,
            &port_value,
            &root_value,
            &timeout_value,
            &idle_value,
            &connections_value,
            root_probe,
        );

        let bind_options = self.networktools.bind_options(KIND).to_vec();
        let selected_bind = if draft.bind_address.trim().is_empty() {
            DEFAULT_HTTP_BIND_ADDRESS.to_string()
        } else {
            draft.bind_address.trim().to_string()
        };
        let bind_select = self
            .form_select_control(
                config_input_id("bind"),
                bind_options
                    .iter()
                    .map(|option| {
                        NyaSelectOption::new(option.value.clone(), option.value.clone())
                            .subtitle(option.subtitle.clone())
                    })
                    .collect(),
                Some(selected_bind),
                false,
                cx,
            )
            .into_any_element();
        let port_input = self
            .text_input_box(
                config_input_id("port"),
                &draft.port.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();
        let root_input = self
            .text_input_box(
                config_input_id("root"),
                &draft.root_dir,
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();
        let timeout_input = self
            .text_input_field(
                config_input_id("timeout"),
                t!("networktools.common.field.timeout"),
                &draft.io_timeout_secs.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();
        let idle_input = self
            .text_input_field(
                config_input_id("idle-timeout"),
                t!("networktools.http.field.idleTimeout"),
                &draft.idle_timeout_secs.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();
        let connections_input = self
            .text_input_field(
                config_input_id("connections"),
                t!("networktools.http.field.connections"),
                &draft.max_connections.to_string(),
                TextInputSetup::default(),
                cx,
            )
            .into_any_element();

        let root_row = div()
            .flex()
            .items_end()
            .gap_2()
            .child(div().flex_1().min_w_0().child(root_input))
            .child(
                NyaButton::new(
                    ids::config_element(KIND, "browse"),
                    t!("networktools.common.action.browse"),
                )
                .form_control()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.prompt_http_root_dir(cx);
                })),
            );

        let address_row = div()
            .flex()
            .items_start()
            .gap_3()
            .child(div().flex_1().min_w_0().child(field_with_caption(
                plain_caption(
                    t!("networktools.common.field.bindAddress").to_string(),
                    palette,
                ),
                bind_select,
                errors.bind.clone(),
                palette,
            )))
            .child(div().w(px(120.)).flex_none().child(field_with_caption(
                caption_row(
                    t!("networktools.common.field.port").to_string(),
                    t!("networktools.http.hint.firewall").to_string(),
                    ids::config_element(KIND, "info.port"),
                    palette,
                ),
                port_input,
                errors.port.clone(),
                palette,
            )));

        let basic_section = section(
            t!("networktools.common.section.basic").to_string(),
            palette,
            vec![
                address_row.into_any_element(),
                field_with_caption(
                    caption_row(
                        t!("networktools.common.field.rootDir").to_string(),
                        t!("networktools.common.hint.security").to_string(),
                        ids::config_element(KIND, "info.root"),
                        palette,
                    ),
                    root_row.into_any_element(),
                    errors.root.clone(),
                    palette,
                ),
            ],
        );

        let limits_row = div()
            .flex()
            .items_start()
            .gap_3()
            .child(div().flex_1().min_w_0().child(field_with_error(
                timeout_input,
                errors.io_timeout.clone(),
                palette,
            )))
            .child(div().flex_1().min_w_0().child(field_with_error(
                idle_input,
                errors.idle_timeout.clone(),
                palette,
            )))
            .child(div().flex_1().min_w_0().child(field_with_error(
                connections_input,
                errors.connections.clone(),
                palette,
            )))
            .into_any_element();
        let limits_section = section(
            t!("networktools.common.section.limits").to_string(),
            palette,
            vec![limits_row],
        );

        let listing_label = div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette.text))
                    .child(t!("networktools.http.field.directoryListing").to_string()),
            )
            .child(
                div()
                    .min_w_0()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("networktools.http.hint.directoryListing").to_string()),
            )
            .into_any_element();
        let listing_row = switch_row(
            listing_label,
            NyaSwitch::new(ids::config_element(KIND, "directory-listing"))
                .checked(draft.directory_listing)
                .on_click(cx.listener(|this, value: &bool, _, cx| {
                    this.networktools.http_draft_mut().directory_listing = *value;
                    cx.notify();
                })),
        );
        let options_section = section(
            t!("networktools.http.section.options").to_string(),
            palette,
            vec![listing_row],
        );

        // The running state lives in the panel only; this window shows edits and
        // any validation or start error for this service.
        let mut body = Vec::new();
        if let Some(message) = status_message {
            body.push(
                div()
                    .text_xs()
                    .text_color(rgb(palette.danger))
                    .child(message)
                    .into_any_element(),
            );
        }
        body.push(basic_section);
        body.push(limits_section);
        body.push(options_section);

        let footer = div()
            .flex_none()
            .border_t_1()
            .border_color(rgb(palette.border))
            .p_3()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w(px(160.))
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("networktools.common.status.saveHint").to_string()),
            )
            .child(
                NyaButton::new(
                    ids::config_element(KIND, "reset"),
                    t!("networktools.common.action.reset"),
                )
                .form_control()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.reset_http_config_draft(cx);
                })),
            )
            .child(
                NyaButton::new(ids::config_element(KIND, "cancel"), t!("common.cancel"))
                    .form_control()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.end_networktools_config_session(KIND, true, cx);
                    })),
            )
            .child(
                NyaButton::new(
                    ids::config_element(KIND, "save"),
                    if self.networktools.is_running(KIND) {
                        t!("networktools.common.status.saveAndRestart")
                    } else {
                        t!("common.save")
                    },
                )
                .form_control()
                .variant(NyaButtonVariant::Primary)
                .disabled(errors.any() || self.networktools.is_busy(KIND))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.save_networktools_config(KIND, cx);
                })),
            );

        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div().flex_1().min_h_0().child(
                    div()
                        .id(ids::config_element(KIND, "scroll"))
                        .size_full()
                        .overflow_y_scrollbar()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .children(body),
                ),
            )
            .child(footer)
            .into_any_element()
    }
}
