use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;

use gpui::{Context, FontWeight, div, prelude::*, px, rgb};
use nyaterm_core::truncate_preview;

use crate::features::NyaTermApp;
use crate::theme::ThemePalette;
use crate::widgets::empty_panel;

use super::security_auth_body_base;

impl NyaTermApp {
    pub(super) fn security_known_hosts_body(
        &mut self,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let compact = self.security_list_compact();
        let loading = self.security.known_hosts_loading();
        let busy = self.security.known_hosts_busy();
        let body = security_auth_body_base("security-known-hosts-body");
        let entries =
            self.filtered_security_entries(self.security.known_hosts(), cx, |entry, matches| {
                matches(&entry.host_identifier)
                    || entry.host_patterns.iter().any(|pattern| matches(pattern))
                    || matches(&entry.fingerprint)
                    || matches(&entry.key_type)
                    || entry.marker.as_deref().is_some_and(matches)
            });
        if entries.is_empty() {
            return body.child(empty_panel(
                if loading {
                    t!("common.loading")
                } else if self.security.known_hosts().is_empty() {
                    t!("securityAuth.noKnownHosts")
                } else {
                    t!("securityAuth.noMatches")
                },
                palette,
            ));
        }
        let entry_count = entries.len();
        let mut rows = div()
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(rgb(palette.border))
            .overflow_hidden();
        for (index, entry) in entries.into_iter().enumerate() {
            let id = entry.id.clone();
            let delete_id = entry.id.clone();
            let label = entry.host_identifier.clone();
            let patterns = if entry.host_patterns.is_empty() {
                entry.host_identifier.clone()
            } else {
                entry.host_patterns.join(", ")
            };
            let fingerprint = entry.fingerprint;
            let marker = entry.marker.unwrap_or_default();
            rows = rows.child(
                div()
                    .min_h(px(54.))
                    .when(index + 1 < entry_count, |this| {
                        this.border_b_1().border_color(rgb(palette.border))
                    })
                    .px_3()
                    .py_2()
                    .flex()
                    .when(compact, |this| this.flex_col().items_stretch())
                    .when(!compact, |this| this.items_center())
                    .gap_2()
                    .hover(|this| this.bg(rgb(palette.hover)))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight(600.))
                                    .text_color(rgb(palette.text))
                                    .child(truncate_preview(&patterns, 48)),
                            )
                            .child(
                                div()
                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                    .text_color(rgb(palette.text_muted))
                                    .child(truncate_preview(
                                        &format!("{} {}", marker, entry.key_type),
                                        48,
                                    )),
                            )
                            .child(
                                div()
                                    .font_family(crate::features::shell::gpui_code_font_family())
                                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                    .text_color(rgb(palette.text_muted))
                                    .child(truncate_preview(&fingerprint, 56)),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .when(compact, |this| this.w_full().justify_end().pt_1())
                            .child(
                                nyaterm_ui::NyaIconButton::new(
                                    format!("security-known-host-delete-{id}"),
                                    "icons/delete.svg",
                                )
                                .tooltip(t!("common.delete"))
                                .disabled(loading || busy)
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.request_delete_security_known_host(
                                            delete_id.clone(),
                                            label.clone(),
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                            ),
                    ),
            );
        }
        body.child(rows)
    }
}
