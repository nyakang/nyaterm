use gpui::{Context, FontWeight, IntoElement, MouseButton, SharedString, div, prelude::*, px, rgb};
use nyaterm_core::mac_address::{MacAddressCase, MacAddressFormat};
use nyaterm_core::truncate_preview;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaScrollable, NyaTooltip};

use crate::action_links::ActionLinkTarget;
use crate::features::NyaTermApp;

use super::helpers::{clamp_menu_position, terminal_ctx_item_with_icon};

/// The five MAC format samples run from 12 to 17 characters. At 12px mono the
/// longest natural button is 135px; pinning all rows to 144px keeps one hit
/// target and one hover surface, with slack for a different mono fallback.
const MAC_SAMPLE_WIDTH: f32 = 144.;

/// Pinned height of the menu header (match kind and value). A second-level
/// panel is anchored by row count, so the header must not resize with its text.
const MENU_HEADER_HEIGHT: f32 = 52.;

/// Row height shared by the menu items, so a submenu can be anchored to the row
/// that opened it without measuring anything at paint time.
const MENU_ROW_HEIGHT: f32 = 28.;

/// Width of a second-level panel: wide enough for `Host scan 192.168.255.0/24`.
const SUBMENU_WIDTH: f32 = 250.;

/// Menu padding above the first row.
const MENU_PADDING: f32 = 4.;

/// Split a MAC format sample into hex runs and separator runs so the
/// separators can be highlighted. Samples are pure ASCII, so byte offsets are
/// always char boundaries.
fn mac_sample_runs(sample: &str) -> Vec<(&str, bool)> {
    if sample.is_empty() {
        return Vec::new();
    }
    let mut runs = Vec::new();
    let mut start = 0;
    let mut is_separator = matches!(sample.as_bytes()[0], b'-' | b':' | b'.');
    for (index, byte) in sample.bytes().enumerate().skip(1) {
        let next_is_separator = matches!(byte, b'-' | b':' | b'.');
        if next_is_separator != is_separator {
            runs.push((&sample[start..index], is_separator));
            start = index;
            is_separator = next_is_separator;
        }
    }
    runs.push((&sample[start..], is_separator));
    runs
}

impl NyaTermApp {
    pub(in crate::features) fn action_link_menu_overlay(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let Some(menu) = self.terminal.menus.action_link_menu.clone() else {
            return div().into_any_element();
        };
        if !self.action_link_source_is_active(&menu.session_id) {
            return div().into_any_element();
        }
        let is_mac = menu
            .actions
            .iter()
            .any(|action| action.mac_format.is_some());
        // MAC rows fit the shared menu width: the long sample sits on the left
        // and only a single `aa` chip sits on the right.
        let menu_width = 260.;
        // The second level of a grouped menu, painted beside the menu itself.
        let mut submenu: Option<gpui::AnyElement> = None;
        let (viewport_w, viewport_h) = self.shell.viewport_size();
        let (menu_x, menu_y) = clamp_menu_position(
            f32::from(menu.x),
            f32::from(menu.y),
            menu_width,
            360.,
            viewport_w,
            viewport_h,
        );
        let mut items = div()
            .max_h(px(360.))
            .overflow_y_scrollbar()
            .py_1()
            .flex()
            .flex_col()
            .child(
                div()
                    .id(SharedString::from("action-link-menu-header"))
                    .h(px(MENU_HEADER_HEIGHT))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .px_3()
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(menu.kind_label.clone()),
                    )
                    .child(
                        div()
                            .mt_1()
                            .font_family(crate::features::shell::gpui_code_font_family())
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text))
                            .child(truncate_preview(&menu.value, 42)),
                    ),
            );
        if is_mac {
            let mono = crate::features::shell::gpui_code_font_family();
            for (index, format) in MacAddressFormat::ALL.into_iter().enumerate() {
                let actions = menu
                    .actions
                    .iter()
                    .filter(|action| action.mac_format == Some(format))
                    .collect::<Vec<_>>();
                let Some(upper) = actions
                    .iter()
                    .find(|action| action.mac_case == Some(MacAddressCase::Upper))
                else {
                    continue;
                };
                let Some(lower) = actions
                    .iter()
                    .find(|action| action.mac_case == Some(MacAddressCase::Lower))
                else {
                    continue;
                };
                // The sample is itself the uppercase copy button: a click on the
                // text writes exactly the characters shown on the text.
                let sample = upper.target.text().to_owned();
                // Hex digits keep the ordinary text color; separators are red
                // and bold so the five formats read apart at a glance. The
                // composed runs replace only the visible label, so the button
                // keeps its pinned width, hit target and accessible name.
                let mut sample_runs = div()
                    .flex()
                    .items_center()
                    .debug_selector(move || format!("mac-sample-runs-{index}"));
                for (chunk, is_separator) in mac_sample_runs(&sample) {
                    let run = div()
                        .font_family(mono)
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .when(is_separator, |run| {
                            run.text_color(rgb(palette.danger))
                                .font_weight(FontWeight(700.))
                        })
                        .when(!is_separator, |run| run.text_color(rgb(palette.text)))
                        .child(chunk.to_owned());
                    sample_runs = sample_runs.child(run);
                }
                let upper_target = upper.target.clone();
                let upper_origin = menu.clone();
                let upper_hint = format!("{} {}", upper.label, upper_target.text());
                let upper_selector = format!("action-link-menu-{}", upper.id);
                let upper_button = NyaButton::new(
                    SharedString::from(upper_selector.clone()),
                    SharedString::from(sample),
                )
                .small()
                .compact()
                .variant(NyaButtonVariant::Ghost)
                .width(px(MAC_SAMPLE_WIDTH))
                .label_left()
                .cursor_pointer()
                .font_family(mono)
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text))
                .rich_label(sample_runs)
                .accessibility_label(upper_hint.clone())
                .tooltip(upper_hint)
                .when(index == 0, |button| button.autofocus())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.execute_action_link_menu_action(
                        &upper_origin,
                        upper_target.clone(),
                        window,
                        cx,
                    );
                }));
                let lower_target = lower.target.clone();
                let lower_origin = menu.clone();
                let lower_hint = format!("{} {}", lower.label, lower_target.text());
                let lower_selector = format!("action-link-menu-{}", lower.id);
                // The chip carries a copy icon so a lone `aa` is not mistaken for
                // a case toggle; the hint names the exact lowercase string.
                let lower_button = NyaButton::new(SharedString::from(lower_selector.clone()), "aa")
                    .small()
                    .compact()
                    .variant(NyaButtonVariant::Ghost)
                    .icon("icons/copy.svg")
                    .cursor_pointer()
                    .font_family(mono)
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(palette.text_muted))
                    .accessibility_label(lower_hint.clone())
                    .tooltip(lower_hint)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.execute_action_link_menu_action(
                            &lower_origin,
                            lower_target.clone(),
                            window,
                            cx,
                        );
                    }));
                items = items.child(
                    div()
                        .px_3()
                        .py_1()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .flex_none()
                                .debug_selector(move || upper_selector.clone())
                                .child(upper_button),
                        )
                        // The click target hugs the sample; the gap stays inert.
                        .child(div().flex_1())
                        .child(
                            div()
                                .flex_none()
                                .debug_selector(move || lower_selector.clone())
                                .child(lower_button),
                        ),
                );
            }
        } else {
            // A bare address carries both groups, and folding them into second
            // levels is what keeps the menu short. A `host:port` menu has no
            // network tools, so its single connection row stays a plain row.
            let network_tools = menu
                .actions
                .iter()
                .filter(|action| action.id.starts_with("net-"))
                .collect::<Vec<_>>();
            let connections = menu
                .actions
                .iter()
                .filter(|action| action.id.starts_with("conn-"))
                .collect::<Vec<_>>();
            let grouped = !network_tools.is_empty();
            let expanded = self.terminal.menus.action_link_submenu.clone();
            if grouped {
                for (group, title, icon) in [
                    (
                        "network",
                        nyaterm_i18n::t!("terminal.actionLinkNetworkTools").to_string(),
                        "icons/network.svg",
                    ),
                    (
                        "connections",
                        nyaterm_i18n::t!("terminal.actionLinkConnections").to_string(),
                        "icons/conn/connect.svg",
                    ),
                ] {
                    let group_key = group.to_string();
                    let is_open = expanded.as_deref() == Some(group);
                    let row = terminal_ctx_item_with_icon(
                        palette,
                        format!("action-link-menu-group-{group}"),
                        title,
                        Some(nyaterm_ui::icons::IconDef::mono(icon, palette.text_muted)),
                        // The chevron marks a row that opens a second level
                        // instead of running anything itself.
                        Some("›".to_string()),
                        cx.listener(move |this, _, _, cx| {
                            this.toggle_action_link_submenu(&group_key, cx);
                        }),
                    );
                    // The open group stays tinted, so the second level it owns
                    // is attributable to its row.
                    let row = div()
                        .when(is_open, |row| row.bg(rgb(palette.hover)))
                        .child(row);
                    items = items.child(row);
                }
            }
            for action in &menu.actions {
                if grouped && (action.id.starts_with("net-") || action.id.starts_with("conn-")) {
                    continue;
                }
                let target = action.target.clone();
                let command_preview = match &target {
                    ActionLinkTarget::ExecuteCommand(command) => Some(command.clone()),
                    _ => None,
                };
                let origin = menu.clone();
                let label = if action.is_default {
                    format!("{} (default)", action.label)
                } else {
                    action.label.clone()
                };
                let row = terminal_ctx_item_with_icon(
                    palette,
                    format!("action-link-menu-{}", action.id),
                    label,
                    Some(nyaterm_ui::icons::IconDef::mono(
                        match &target {
                            ActionLinkTarget::OpenUrl(_) => "icons/conn/connect.svg",
                            ActionLinkTarget::OpenConnection { kind, .. } => {
                                crate::action_links::connection_action_icon(*kind)
                            }
                            ActionLinkTarget::OpenNetworkTool { .. } => "icons/network.svg",
                            _ => "icons/fe/forward.svg",
                        },
                        palette.text_muted,
                    )),
                    None,
                    cx.listener(move |this, _, window, cx| {
                        this.execute_action_link_menu_action(&origin, target.clone(), window, cx);
                    }),
                )
                .when_some(command_preview, |row, command| {
                    row.tooltip(move |window, cx| {
                        let command = command.clone();
                        NyaTooltip::element(move |window, _| {
                            div()
                                .max_w(px(
                                    (f32::from(window.viewport_size().width) - 48.).clamp(0., 420.)
                                ))
                                .font_family(crate::features::shell::gpui_code_font_family())
                                .whitespace_normal()
                                .child(command.clone())
                        })
                        .build(window, cx)
                    })
                });
                items = items.child(row);
            }

            // The second level sits beside the row that opened it, so it is a
            // sibling of the menu rather than a child: the scrolling list would
            // clip anything painted past its own edge.
            let submenu_entries = match expanded.as_deref() {
                Some("network") if grouped => Some((0., &network_tools)),
                Some("connections") if grouped => Some((1., &connections)),
                _ => None,
            };
            if let Some((row_index, entries)) = submenu_entries
                && !entries.is_empty()
            {
                let height = MENU_PADDING + entries.len() as f32 * MENU_ROW_HEIGHT + MENU_PADDING;
                let top =
                    (menu_y + MENU_PADDING + MENU_HEADER_HEIGHT + row_index * MENU_ROW_HEIGHT)
                        .min(viewport_h - height - 8.)
                        .max(8.);
                let left = if menu_x + menu_width + MENU_PADDING + SUBMENU_WIDTH > viewport_w - 8. {
                    (menu_x - SUBMENU_WIDTH - MENU_PADDING).max(8.)
                } else {
                    menu_x + menu_width + MENU_PADDING
                };
                let origin = menu.clone();
                let mut panel = div()
                    .id(SharedString::from("action-link-submenu"))
                    .debug_selector(|| "action-link-submenu".into())
                    .absolute()
                    .top(px(top))
                    .left(px(left))
                    .w(px(SUBMENU_WIDTH))
                    .rounded(radius::CONTROL)
                    .border_1()
                    .border_color(rgb(palette.border))
                    .bg(self.shell_surface_color(palette.surface))
                    .shadow_lg()
                    .py_1()
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .on_click(|_, _, cx| cx.stop_propagation());
                for action in entries {
                    let target = action.target.clone();
                    let origin = origin.clone();
                    let icon = match &target {
                        ActionLinkTarget::OpenConnection { kind, .. } => {
                            crate::action_links::connection_action_icon(*kind)
                        }
                        _ => "icons/network.svg",
                    };
                    panel = panel.child(terminal_ctx_item_with_icon(
                        palette,
                        format!("action-link-menu-{}", action.id),
                        action.label.clone(),
                        Some(nyaterm_ui::icons::IconDef::mono(icon, palette.text_muted)),
                        None,
                        cx.listener(move |this, _, window, cx| {
                            this.execute_action_link_menu_action(
                                &origin,
                                target.clone(),
                                window,
                                cx,
                            );
                        }),
                    ));
                }
                submenu = Some(panel.into_any_element());
            }
        }
        div()
            .id(SharedString::from("action-link-menu-overlay"))
            .absolute()
            .top_0()
            .bottom_0()
            .left_0()
            .right_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.dismiss_action_link_menu(window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, window, cx| {
                    this.dismiss_action_link_menu(window, cx);
                }),
            )
            .child(
                div()
                    .id(SharedString::from("action-link-menu"))
                    .debug_selector(|| "action-link-menu".into())
                    .absolute()
                    .top(px(menu_y))
                    .left(px(menu_x))
                    .w(px(menu_width))
                    .rounded(radius::CONTROL)
                    .border_1()
                    .border_color(rgb(palette.border))
                    .bg(self.shell_surface_color(palette.surface))
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(items),
            )
            .children(submenu)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::mac_sample_runs;

    #[test]
    fn mac_sample_runs_keep_every_character_and_mark_only_separators() {
        for sample in [
            "AA-BB-CC-DD-EE-FF",
            "AABB-CCDD-EEFF",
            "AABB.CCDD.EEFF",
            "AA:BB:CC:DD:EE:FF",
            "AABBCCDDEEFF",
        ] {
            let runs = mac_sample_runs(sample);
            assert_eq!(
                runs.iter().map(|(chunk, _)| *chunk).collect::<String>(),
                sample,
                "{sample}"
            );
            for (chunk, is_separator) in runs {
                let all_separators = chunk.bytes().all(|byte| matches!(byte, b'-' | b':' | b'.'));
                assert_eq!(is_separator, all_separators, "run {chunk:?} in {sample}");
            }
        }
        assert!(mac_sample_runs("").is_empty());
        assert_eq!(
            mac_sample_runs("AA-BB-CC-DD-EE-FF")
                .iter()
                .filter(|(_, is_separator)| *is_separator)
                .count(),
            5
        );
        assert_eq!(
            mac_sample_runs("AABBCCDDEEFF")
                .iter()
                .filter(|(_, is_separator)| *is_separator)
                .count(),
            0
        );
    }
}
