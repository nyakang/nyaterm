use gpui::{Context, IntoElement, div, prelude::*, px, rgb, svg};
use nyaterm_core::models::workspace_layout::BaseLayoutMode;
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaSelectOption};

use crate::features::pages::settings::global_search::item as settings_search_item;
use crate::features::pages::settings::panel::SettingsPanel;
use crate::features::pages::settings::{
    settings_preference_row, settings_preference_rows, settings_preference_section,
};
use crate::theme::ThemePalette;

impl SettingsPanel {
    pub(in crate::features::pages::settings) fn workspace_layout_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let Some(draft) = self.settings.workspace_layout.clone() else {
            return div().into_any_element();
        };
        let palette = self.theme_palette();
        let focus = self.settings.workspace_focus_active;
        let mut cards = div()
            .flex()
            .gap_3()
            .when(self.content_width < 620., |this| this.flex_col());
        for (id, mode, title, description) in [
            (
                "workspace-layout-standard",
                Some(BaseLayoutMode::Standard),
                t!("workspaceLayout.standard"),
                t!("workspaceLayout.standardDesc"),
            ),
            (
                "workspace-layout-compact",
                Some(BaseLayoutMode::Compact),
                t!("workspaceLayout.compact"),
                t!("workspaceLayout.compactDesc"),
            ),
            (
                "workspace-layout-focus",
                None,
                t!("workspaceLayout.focus"),
                t!("workspaceLayout.focusDesc"),
            ),
        ] {
            let selected = mode.as_ref().map_or(focus, |mode| {
                !focus && *mode == self.settings.workspace_layout_mode
            });
            let compact = mode != Some(BaseLayoutMode::Standard);
            let is_focus = mode.is_none();
            let preview = layout_preview(palette, compact, is_focus);
            cards = cards.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div().w_full().debug_selector(move || id.into()).child(
                            NyaButton::new(id, title.clone())
                                .full_width()
                                .height(px(112.))
                                .selected(selected)
                                .selected_colors(
                                    rgb(palette.surface_elevated)
                                        .blend(rgb(palette.primary).opacity(0.12)),
                                    rgb(palette.primary),
                                )
                                .rich_label(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .gap_2()
                                        .child(preview)
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(div().size(px(16.)))
                                                .child(div().child(title))
                                                .child(div().size(px(16.)).when(
                                                    selected,
                                                    |this| {
                                                        this.child(
                                                            svg()
                                                                .path("icons/check.svg")
                                                                .size(px(16.))
                                                                .text_color(rgb(palette.primary)),
                                                        )
                                                    },
                                                )),
                                        ),
                                )
                                .on_click(cx.listener(move |panel, _, _, cx| {
                                    panel.with_app(cx, |app, cx| {
                                        if let Some(mode) = &mode {
                                            app.set_workspace_layout_mode(mode.clone(), cx);
                                        } else {
                                            app.enter_workspace_focus(cx);
                                        }
                                    });
                                })),
                        ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(description),
                    ),
            );
        }
        let selected = draft.profile(&self.settings.workspace_layout_mode);
        let mut rows = settings_preference_rows(palette);
        for (id, key, choices, value) in [
            (
                "workspace-layout-activity",
                "workspaceLayout.activityBars",
                vec![
                    NyaSelectOption::new("auto", t!("workspaceLayout.followMode")),
                    NyaSelectOption::new("both", t!("workspaceLayout.bothSides")),
                    NyaSelectOption::new("left", t!("workspaceLayout.leftSide")),
                    NyaSelectOption::new("right", t!("workspaceLayout.rightSide")),
                ],
                selected.overrides.activity_bars.as_str(),
            ),
            (
                "workspace-layout-titlebar",
                "workspaceLayout.titleBar",
                vec![
                    NyaSelectOption::new("auto", t!("workspaceLayout.followMode")),
                    NyaSelectOption::new("separate", t!("workspaceLayout.separate")),
                    NyaSelectOption::new("integrated", t!("workspaceLayout.integrated")),
                ],
                selected.overrides.title_bar.as_str(),
            ),
            (
                "workspace-layout-panels",
                "workspaceLayout.panels",
                vec![
                    NyaSelectOption::new("docked", t!("workspaceLayout.docked")),
                    NyaSelectOption::new("floating", t!("workspaceLayout.floating")),
                ],
                selected.panel_open_mode.as_str(),
            ),
            (
                "workspace-layout-bottom",
                "workspaceLayout.bottomPanel",
                vec![
                    NyaSelectOption::new("auto", t!("workspaceLayout.followMode")),
                    NyaSelectOption::new("visible", t!("workspaceLayout.visible")),
                    NyaSelectOption::new("hidden", t!("workspaceLayout.hidden")),
                ],
                selected.overrides.bottom_panel.as_str(),
            ),
        ] {
            let control = self.settings_select_control(id, choices, value.to_owned(), false, cx);
            rows = rows.child(settings_search_item(
                key,
                settings_preference_row(palette, self.content_width, t!(key), None, control)
                    .into_any_element(),
                cx,
            ));
        }
        settings_search_item(
            "workspaceLayout.title",
            settings_preference_section(
                palette,
                Some(t!("workspaceLayout.title")),
                Some(t!("workspaceLayout.description")),
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(cards)
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(t!("workspaceLayout.focusHint")),
                    )
                    .child(rows)
                    .child(
                        div().flex().justify_end().child(
                            NyaButton::new("workspace-layout-reset", t!("workspaceLayout.reset"))
                                .form_control()
                                .on_click(cx.listener(|panel, _, _, cx| {
                                    panel.with_app(cx, |app, cx| {
                                        app.reset_workspace_layout_draft(cx)
                                    });
                                })),
                        ),
                    ),
            )
            .into_any_element(),
            cx,
        )
        .into_any_element()
    }
}

fn layout_preview(palette: ThemePalette, compact: bool, focus: bool) -> impl IntoElement {
    let title = div().h(px(9.)).w_full().bg(rgb(palette.hover));
    let tabs = div().h(px(6.)).w_full().bg(rgb(palette.border));
    div()
        .w(px(120.))
        .h(px(66.))
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded_sm()
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.bg))
        .child(title)
        .when(!compact, |this| this.child(tabs))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .when(!focus, |this| {
                    this.child(
                        div()
                            .w(px(if compact { 6. } else { 9. }))
                            .bg(rgb(palette.surface)),
                    )
                })
                .when(!focus, |this| {
                    this.child(
                        div()
                            .w(px(if compact { 15. } else { 22. }))
                            .bg(rgb(palette.hover)),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.))
                        .p_2()
                        .children(
                            [30., 37., 24.].into_iter().map(|width| {
                                div().w(px(width)).h(px(2.)).bg(rgb(palette.text_muted))
                            }),
                        ),
                )
                .when(!focus, |this| {
                    this.child(
                        div()
                            .w(px(if compact { 6. } else { 9. }))
                            .bg(rgb(palette.surface)),
                    )
                }),
        )
}
