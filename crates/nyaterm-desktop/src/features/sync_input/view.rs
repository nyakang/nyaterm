use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;

use super::panel::{GroupAction, SyncGroupsPanel, SyncGroupsRequest};
use gpui::{KeyDownEvent, Render, Window};
use nyaterm_ui::NyaDialogWindowExt as _;

use gpui::{Context, FontWeight, IntoElement, SharedString, div, prelude::*, px, rgb, rgba};
use nyaterm_core::truncate_preview;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaInputShell, NyaScrollable, NyaSearchInput, mode_button,
};

use crate::features::formatting::session_kind_label;
use crate::features::sync_input::SyncGroupSessionFilter;
use crate::features::text_inputs::TextInputSetup;
use crate::widgets::{small_button, status_pill};

impl Render for SyncGroupsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        let viewport_width = f32::from(window.viewport_size().width);
        let palette = self.appearance.palette;
        let row_fills = palette.row_style_on(palette.input);
        let groups_width = (viewport_width * 0.25).clamp(176., 224.);
        let selected_group = self.snapshot.selected_group();
        let selected_group_id = selected_group.as_ref().map(|group| group.id.clone());
        let selected_group_color = selected_group
            .as_ref()
            .map(|group| group.color)
            .unwrap_or(0x3b82f6);
        let group_name_input = selected_group.as_ref().map(|group| {
            let group_id = group.id.clone();
            self.form.input(
                format!("sync.group-name.{}", group.id).into(),
                &group.name,
                TextInputSetup::placeholder(t!("syncGroup.groupName")),
                move |_, text, cx| {
                    cx.emit(SyncGroupsRequest {
                        selected: Some(group_id.clone()),
                        action: GroupAction::Rename(text.into()),
                    })
                },
                cx,
            )
        });
        let search_input = self.form.input(
            "sync.groups.search".into(),
            &self.search,
            TextInputSetup::placeholder(t!("syncGroup.searchPlaceholder")),
            |panel: &mut Self, text, cx| {
                if panel.search != text {
                    panel.search = text.into();
                    cx.notify();
                }
            },
            cx,
        );
        let session_filter = self.filter;
        let groups_vec = &self.snapshot.groups;
        let groups_count = groups_vec.len();
        let mut group_list = div()
            .id(SharedString::from("sync-groups-list"))
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_1p5();
        if groups_vec.is_empty() {
            group_list = group_list.child(
                div()
                    .rounded(radius::SMALL)
                    .border_1()
                    .border_color(rgb(palette.border))
                    .bg(rgb(palette.input))
                    .p_3()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("syncGroup.noGroups")),
            );
        }
        for group in groups_vec {
            let selected = selected_group_id.as_deref() == Some(group.id.as_str());
            let session_count = group.members;
            let paused_count = group.paused;
            let display_name = if group.name.trim().is_empty() {
                t!("syncGroup.unnamedGroup").to_string()
            } else {
                group.name.clone()
            };
            let mut subtitle = t!("syncGroup.sessionCount", count = session_count).to_string();
            if paused_count > 0 {
                subtitle.push_str(&format!(
                    " · {}",
                    t!("syncGroup.pausedCount", count = paused_count)
                ));
            }
            if !group.enabled {
                subtitle.push_str(&format!(" · {}", t!("syncGroup.groupDisabled")));
            }
            group_list = group_list.child(
                div()
                    .id(SharedString::from(format!("sync-group-{}", group.id)))
                    .when(selected, |this| {
                        this.debug_selector(|| "sync-group-selected-row".to_string())
                    })
                    .flex_none()
                    .rounded(radius::SMALL)
                    .border_1()
                    .border_color(if selected {
                        rgb(group.color)
                    } else {
                        rgb(palette.border)
                    })
                    .bg(if selected {
                        rgb(row_fills.selected)
                    } else {
                        rgb(palette.input)
                    })
                    .px_2p5()
                    .py_2()
                    .cursor_pointer()
                    .hover(move |this| this.bg(rgb(row_fills.hover_for(selected))))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .w(px(5.))
                                            .h(px(28.))
                                            .rounded_full()
                                            .bg(rgb(group.color)),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(if selected {
                                                        row_fills.text
                                                    } else {
                                                        palette.text
                                                    }))
                                                    .child(truncate_preview(&display_name, 22)),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(if selected {
                                                        row_fills.muted
                                                    } else {
                                                        palette.text_muted
                                                    }))
                                                    .child(subtitle),
                                            ),
                                    ),
                            )
                            .child(div().size(px(8.)).rounded_full().bg(rgb(if group.enabled {
                                palette.success
                            } else {
                                palette.text_muted
                            }))),
                    )
                    .on_click(self.action(GroupAction::Select(group.id.clone()), cx)),
            );
        }

        let selected_count = selected_group.map_or(0, |group| group.members);
        let has_selected_ssh_host = self.snapshot.has_selected_ssh_host;
        let mut session_rows = div()
            .id(SharedString::from("sync-sessions-list"))
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_1p5();
        let query = self.search.trim().to_ascii_lowercase();
        let all_sessions = &self.snapshot.sessions;
        let total_sessions = all_sessions.len();
        let has_sessions = !all_sessions.is_empty();
        let sessions = all_sessions
            .iter()
            .filter(|session| {
                if !session.search.contains(&query) {
                    return false;
                }
                match session_filter {
                    SyncGroupSessionFilter::All => true,
                    SyncGroupSessionFilter::Selected => session.selected,
                    SyncGroupSessionFilter::Available => !session.selected,
                }
            })
            .collect::<Vec<_>>();
        let shown_sessions = sessions.len();
        if sessions.is_empty() {
            session_rows = session_rows.child(
                div()
                    .rounded(radius::SMALL)
                    .border_1()
                    .border_color(rgb(palette.border))
                    .bg(rgb(palette.input))
                    .p_3()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(t!(if has_sessions {
                        "syncGroup.noSessionMatches"
                    } else {
                        "syncGroup.noSessions"
                    })),
            );
        }
        for session in sessions {
            let session_id = session.id.clone();
            let in_group = session.selected;
            let paused = session.paused;
            let active = session.active;
            let title = &session.title;
            let other_groups = &session.other_groups;
            let mut meta_line = session_kind_label(session.kind).to_string();
            if active {
                meta_line.push_str(&format!(" · {}", t!("sessionQuickSwitcher.active")));
            }
            if !other_groups.is_empty() {
                meta_line.push_str(&format!(
                    " · {}",
                    t!(
                        "syncGroup.alsoInGroups",
                        names = truncate_preview(&other_groups.join(", "), 28)
                    )
                ));
            }
            let row_selector = format!("sync-session-{session_id}");
            session_rows = session_rows.child(
                div()
                    .id(SharedString::from(format!("sync-session-{session_id}")))
                    .debug_selector(move || row_selector.clone())
                    .flex_none()
                    .rounded(radius::SMALL)
                    .border_1()
                    .border_color(if in_group {
                        rgba((selected_group_color << 8) | 0x88)
                    } else {
                        rgb(palette.border)
                    })
                    .bg(if in_group {
                        rgb(row_fills.selected)
                    } else {
                        rgb(palette.input)
                    })
                    .px_3()
                    .py_2()
                    .cursor_pointer()
                    .hover(move |this| this.bg(rgb(row_fills.hover_for(in_group))))
                    .on_click(self.action(GroupAction::ToggleMember(session_id.clone()), cx))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .gap_2p5()
                                    .child(
                                        div()
                                            .size(px(16.))
                                            .flex_none()
                                            .rounded(radius::SMALL)
                                            .border_1()
                                            .border_color(if in_group {
                                                rgb(selected_group_color)
                                            } else {
                                                rgb(palette.border)
                                            })
                                            .bg(if in_group {
                                                rgb(selected_group_color)
                                            } else {
                                                rgba(0x00000000)
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(
                                                palette.text_on_fill(selected_group_color)
                                            ))
                                            .when(in_group, |this| this.child("✓")),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(if paused {
                                                        rgb(if in_group {
                                                            row_fills.muted
                                                        } else {
                                                            palette.text_muted
                                                        })
                                                    } else {
                                                        rgb(if in_group {
                                                            row_fills.text
                                                        } else {
                                                            palette.text
                                                        })
                                                    })
                                                    .child(truncate_preview(title, 46)),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(if in_group {
                                                        row_fills.muted
                                                    } else {
                                                        palette.text_muted
                                                    }))
                                                    .child(meta_line),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .when(in_group, |this| {
                                        this.child(status_pill(
                                            if paused {
                                                t!("syncGroup.paused")
                                            } else {
                                                t!("syncGroup.broadcastActive")
                                            },
                                            if paused {
                                                rgb(palette.warning)
                                            } else {
                                                rgb(palette.success)
                                            },
                                            if paused {
                                                rgba((palette.warning << 8) | 0x1a)
                                            } else {
                                                rgb(palette.hover)
                                            },
                                        ))
                                        .child(
                                            small_button(
                                                palette,
                                                format!("sync-session-pause-{session_id}"),
                                                if paused {
                                                    t!("syncGroup.resumeSync")
                                                } else {
                                                    t!("syncGroup.pauseSync")
                                                },
                                                self.action(
                                                    GroupAction::TogglePause(session_id.clone()),
                                                    cx,
                                                ),
                                            ),
                                        )
                                    })
                                    .child(small_button(
                                        palette,
                                        format!("sync-session-toggle-{session_id}"),
                                        if in_group {
                                            t!("common.remove")
                                        } else {
                                            t!("common.add")
                                        },
                                        self.action(
                                            GroupAction::ToggleMember(session_id.clone()),
                                            cx,
                                        ),
                                    )),
                            ),
                    ),
            );
        }

        let group_header_bar = selected_group.as_ref().map(|group| {
            div()
                .id("sync-group-header")
                .debug_selector(|| "sync-group-header".to_string())
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .id(SharedString::from("sync-group-color"))
                        .size(px(34.))
                        .flex_none()
                        .rounded(radius::SMALL)
                        .border_1()
                        .border_color(rgb(palette.border))
                        .bg(rgb(palette.input))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|this| this.bg(rgb(palette.hover)))
                        .on_click(self.action(GroupAction::Color, cx))
                        .child(div().size(px(16.)).rounded_full().bg(rgb(group.color))),
                )
                .child(
                    div()
                        .h(px(34.))
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .children(
                            group_name_input
                                .as_ref()
                                .map(|field| NyaInputShell::new("sync-group-name-input", field)),
                        ),
                )
                .child(
                    NyaButton::new(
                        "sync-group-toggle",
                        if group.enabled {
                            t!("syncGroup.groupEnabled")
                        } else {
                            t!("syncGroup.groupDisabled")
                        },
                    )
                    .variant(NyaButtonVariant::Secondary)
                    .selected(group.enabled)
                    .small()
                    .compact()
                    .on_click(self.action(GroupAction::Enable, cx)),
                )
                .child(
                    NyaButton::new("sync-group-delete", t!("syncGroup.deleteGroup"))
                        .variant(NyaButtonVariant::Danger)
                        .small()
                        .compact()
                        .on_click(self.action(GroupAction::Delete, cx)),
                )
        });

        div()
            .id("sync-groups-content")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|panel, event: &KeyDownEvent, window, cx| {
                if window.has_active_nya_dialog(cx) || !panel.focus.is_focused(window) {
                    return;
                }
                let action = match event.keystroke.key.as_str() {
                    "n" | "N" => GroupAction::Create,
                    "delete" => GroupAction::Delete,
                    _ => return,
                };
                cx.stop_propagation();
                panel.emit(action, cx);
            }))
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .flex_none()
                    .px_5()
                    .pt_3()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("syncGroup.description")),
            )
            .child(
                div()
                    .px_5()
                    .pt_3p5()
                    .pb_4()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap_0()
                    .child(
                        div()
                            .w(px(groups_width))
                            .debug_selector(|| "sync-groups-column".to_string())
                            .flex_none()
                            .min_h_0()
                            .pr_3()
                            .border_r_1()
                            .border_color(rgb(palette.border))
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .debug_selector(|| "sync-groups-heading".to_string())
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(rgb(palette.text_muted))
                                                    .child(t!("syncGroup.groups")),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(palette.text_muted))
                                                    .child(format!("({groups_count})")),
                                            ),
                                    )
                                    .child(
                                        NyaButton::new("sync-group-new", t!("syncGroup.newGroup"))
                                            .variant(NyaButtonVariant::Secondary)
                                            .small()
                                            .compact()
                                            .on_click(self.action(GroupAction::Create, cx)),
                                    ),
                            )
                            .child(
                                div()
                                    .debug_selector(|| "sync-groups-viewport".to_string())
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_hidden()
                                    .child(group_list),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            // Only the list clips its content; input focus rings paint
                            // outside their borders into the surrounding panel padding.
                            .pl_4()
                            .flex()
                            .flex_col()
                            .gap_2p5()
                            .children(group_header_bar)
                            .child(
                                div()
                                    .debug_selector(|| "sync-sessions-search".to_string())
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .child(div().flex_1().min_w(px(180.)).child(
                                        NyaSearchInput::new(
                                            "sync-group-search-input",
                                            &search_input,
                                        ),
                                    ))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child(mode_button(
                                                "sync-group-filter-all",
                                                t!("syncGroup.filterAll"),
                                                session_filter == SyncGroupSessionFilter::All,
                                                palette,
                                                cx.listener(|this, _, _, cx| {
                                                    this.set_sync_groups_session_filter(
                                                        SyncGroupSessionFilter::All,
                                                        cx,
                                                    );
                                                }),
                                            ))
                                            .child(mode_button(
                                                "sync-group-filter-selected",
                                                format!(
                                                    "{} ({})",
                                                    t!("syncGroup.filterSelected"),
                                                    selected_count
                                                ),
                                                session_filter == SyncGroupSessionFilter::Selected,
                                                palette,
                                                cx.listener(|this, _, _, cx| {
                                                    this.set_sync_groups_session_filter(
                                                        SyncGroupSessionFilter::Selected,
                                                        cx,
                                                    );
                                                }),
                                            ))
                                            .child(mode_button(
                                                "sync-group-filter-available",
                                                t!("syncGroup.filterAvailable"),
                                                session_filter == SyncGroupSessionFilter::Available,
                                                palette,
                                                cx.listener(|this, _, _, cx| {
                                                    this.set_sync_groups_session_filter(
                                                        SyncGroupSessionFilter::Available,
                                                        cx,
                                                    );
                                                }),
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .debug_selector(|| "sync-sessions-viewport".to_string())
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_hidden()
                                    .child(session_rows),
                            )
                            .child(
                                div()
                                    .debug_selector(|| "sync-sessions-footer".to_string())
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .flex_wrap()
                                    .gap_2()
                                    .pt_2()
                                    .border_t_1()
                                    .border_color(rgb(palette.border))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .flex_wrap()
                                            .gap_1p5()
                                            .child(small_button(
                                                palette,
                                                "sync-group-select-all",
                                                t!("syncGroup.selectAll"),
                                                self.action(GroupAction::SelectAll, cx),
                                            ))
                                            .child(
                                                NyaButton::new(
                                                    "sync-group-same-host",
                                                    t!("syncGroup.selectSameHost"),
                                                )
                                                .variant(NyaButtonVariant::Secondary)
                                                .small()
                                                .compact()
                                                .disabled(!has_selected_ssh_host)
                                                .tooltip(t!("syncGroup.selectSameHostTooltip"))
                                                .on_click(self.action(GroupAction::SameHost, cx)),
                                            )
                                            .when(!query.is_empty(), |this| {
                                                this.child(small_button(
                                                    palette,
                                                    "sync-group-add-filtered",
                                                    t!("syncGroup.addFiltered"),
                                                    self.action(GroupAction::AddMatches, cx),
                                                ))
                                                .child(small_button(
                                                    palette,
                                                    "sync-group-remove-filtered",
                                                    t!("syncGroup.removeFiltered"),
                                                    self.action(GroupAction::RemoveMatches, cx),
                                                ))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(rgb(palette.text_muted))
                                                    .child(
                                                        if !query.is_empty()
                                                            || session_filter
                                                                != SyncGroupSessionFilter::All
                                                        {
                                                            format!(
                                                                "{} · {}",
                                                                t!(
                                                                    "syncGroup.filteredCount",
                                                                    shown = shown_sessions,
                                                                    total = total_sessions
                                                                ),
                                                                t!(
                                                                    "syncGroup.selectedCount",
                                                                    selected = selected_count,
                                                                    total = total_sessions
                                                                )
                                                            )
                                                        } else {
                                                            t!(
                                                                "syncGroup.selectedCount",
                                                                selected = selected_count,
                                                                total = total_sessions
                                                            )
                                                            .to_string()
                                                        },
                                                    ),
                                            )
                                            .child(
                                                NyaButton::new(
                                                    "sync-group-clear-all",
                                                    t!("syncGroup.deselectAll"),
                                                )
                                                .variant(NyaButtonVariant::Secondary)
                                                .small()
                                                .compact()
                                                .disabled(selected_count == 0)
                                                .on_click(self.action(GroupAction::Clear, cx)),
                                            ),
                                    ),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use nyaterm_ui::APPEARANCE_THEME_IDS;
    use nyaterm_ui::theme_palette;

    use crate::features::sync_input::GROUP_COLORS;

    fn channel_delta(first: u32, second: u32) -> u32 {
        first
            .to_be_bytes()
            .into_iter()
            .zip(second.to_be_bytes())
            .map(|(a, b)| a.abs_diff(b) as u32)
            .max()
            .unwrap()
    }

    fn relative_luminance(color: u32) -> f32 {
        let channel = |value: u32| -> f32 {
            let value = (value & 0xff) as f32 / 255.0;
            if value <= 0.03928 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        let red = channel(color >> 16);
        let green = channel(color >> 8);
        let blue = channel(color);
        0.2126 * red + 0.7152 * green + 0.0722 * blue
    }

    fn contrast_ratio(first: u32, second: u32) -> f32 {
        let first = relative_luminance(first);
        let second = relative_luminance(second);
        let (lighter, darker) = if first > second {
            (first, second)
        } else {
            (second, first)
        };
        (lighter + 0.05) / (darker + 0.05)
    }

    /// A pair of surfaces reads as two different states when either the
    /// luminance step is measurable or the hue/channel shift is. A tinted
    /// selection can keep the same luminance as the neutral base (`windterm-dark`
    /// is such a theme), so contrast alone would reject a clearly different fill.
    fn fills_are_distinct(first: u32, second: u32) -> bool {
        contrast_ratio(first, second) >= 1.10 || channel_delta(first, second) >= 0x14
    }

    #[test]
    fn sync_row_fills_follow_theme_and_keep_states_distinct() {
        for theme in APPEARANCE_THEME_IDS {
            let palette = theme_palette(theme);
            let fills = palette.row_style_on(palette.input);
            let selected = fills.selected;
            assert_eq!(fills.hover_for(true), fills.selected_hover);
            assert_ne!(fills.hover_for(true), fills.hover_for(false));
            assert!(
                channel_delta(fills.hover, palette.input) >= 6,
                "{theme}: hover blends with input"
            );
            assert!(
                fills_are_distinct(selected, palette.input),
                "{theme}: selected {selected:06x} is too close to base {:06x}",
                palette.input
            );
            assert!(
                fills_are_distinct(selected, fills.hover),
                "{theme}: selected {selected:06x} is too close to hover {:06x}",
                fills.hover
            );
            for background in [selected, fills.selected_hover] {
                assert!(
                    contrast_ratio(fills.text, background) >= 4.5,
                    "{theme}: group title"
                );
                assert!(
                    contrast_ratio(fills.muted, background) >= 4.5,
                    "{theme}: group metadata"
                );
            }
        }
    }

    #[test]
    fn membership_checkmark_stays_readable_on_every_group_color() {
        for theme in APPEARANCE_THEME_IDS {
            let palette = theme_palette(theme);
            for color in GROUP_COLORS {
                let glyph = palette.text_on_fill(color);
                assert!(
                    contrast_ratio(glyph, color) >= 2.0,
                    "{theme}: checkmark {glyph:06x} is unreadable on group color {color:06x}"
                );
            }
        }
    }
}
