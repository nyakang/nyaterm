use super::actions::{BrowserAction, BrowserPath, BrowserViewHost, middle_click_path};
use super::models::{InlineRename, RowDragDecorator, TransferBrowserColumnWidths};
use crate::formatting::{format_browser_file_size, format_permissions_octal, format_sftp_modified};
use gpui::{
    ClickEvent, Context, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, SharedString, div, prelude::*, px, rgb,
};
use nyaterm_files::sftp::{SftpFileEntry, SftpFileType};
use nyaterm_ui::icons::transfer_entry_icon;
use nyaterm_ui::presentation::gpui_code_font_family;
use nyaterm_ui::{NyaHoverCard, ThemePalette};
use std::collections::HashSet;

pub struct EntryPresentation<'a> {
    pub cut: bool,
    pub palette: ThemePalette,
    pub metrics: nyaterm_ui::sizing::UiMetrics,
    pub entry: SftpFileEntry,
    pub selected_remote_path: Option<String>,
    pub selected_remote_paths: &'a HashSet<String>,
    pub column_widths: TransferBrowserColumnWidths,
    pub rename: Option<InlineRename>,
    pub drag: Option<RowDragDecorator>,
}

pub fn transfer_browser_parent_entry_row<H: BrowserViewHost>(
    palette: ThemePalette,
    column_widths: TransferBrowserColumnWidths,
    metrics: nyaterm_ui::sizing::UiMetrics,
    cx: &mut Context<H>,
) -> impl IntoElement {
    let row_group = SharedString::from("transfer-browser-entry-parent-group");
    div()
        .id(SharedString::from("transfer-browser-entry-parent"))
        .group(row_group.clone())
        .debug_selector(|| "transfer-browser-entry-parent".into())
        .on_mouse_down(
            MouseButton::Middle,
            middle_click_path(Some(BrowserPath::Parent), cx),
        )
        .relative()
        .h(px(metrics.file_row_height()))
        .flex()
        .items_center()
        .bg(gpui::rgba(0x00000000))
        .cursor_default()
        .child(
            div()
                .absolute()
                .top(px(1.))
                .bottom(px(1.))
                .left(px(4.))
                .right(px(4.))
                .rounded(px(nyaterm_ui::tokens::RADIUS_CONTROL))
                .group_hover(row_group, move |this| this.bg(rgb(palette.hover))),
        )
        .on_click(cx.listener(|panel, event: &ClickEvent, window, cx| {
            if event.click_count() >= 2 && !event.modifiers().modified() {
                panel.dispatch_browser(BrowserAction::ParentOpen, Some(window), cx);
            }
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |panel, _: &MouseDownEvent, window, cx| {
                panel.dispatch_browser(BrowserAction::ParentContext, Some(window), cx)
            }),
        )
        .child(
            div()
                .min_w_0()
                .w(column_widths.name)
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                .text_color(rgb(palette.text))
                .child(transfer_entry_icon(palette, "..", true, false, false))
                .child(".."),
        )
        .child(transfer_browser_text_cell(
            palette,
            column_widths.modified,
            "",
        ))
        .child(transfer_browser_text_cell(palette, column_widths.size, "-"))
        .child(transfer_browser_text_cell(
            palette,
            column_widths.permissions,
            "",
        ))
        .child(transfer_browser_text_cell(palette, column_widths.owner, ""))
        .child(transfer_browser_text_cell(palette, column_widths.group, ""))
}

fn transfer_browser_text_cell(
    palette: ThemePalette,
    width: Pixels,
    value: &'static str,
) -> impl IntoElement {
    div()
        .w(width)
        .flex_none()
        .px_2()
        .truncate()
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .text_color(rgb(palette.text_muted))
        .child(value)
}

fn transfer_browser_detail_row(
    palette: ThemePalette,
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
) -> impl IntoElement {
    div()
        .flex()
        .items_start()
        .gap_3()
        .child(
            div()
                .w(px(88.))
                .flex_none()
                .text_color(rgb(palette.text_muted))
                .child(label.into()),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .whitespace_normal()
                .child(value.into()),
        )
}

pub fn transfer_browser_entry_row<H: BrowserViewHost>(
    presentation: EntryPresentation<'_>,
    cx: &mut Context<H>,
) -> impl IntoElement {
    let EntryPresentation {
        cut,
        palette,
        metrics,
        entry,
        selected_remote_path,
        selected_remote_paths,
        column_widths,
        rename,
        drag,
    } = presentation;
    let entry_identity = entry.identity_key();
    let mouse_down_path = entry_identity.clone();
    let mouse_move_path = entry_identity.clone();
    let mouse_up_out_path = entry_identity.clone();
    let context_path = entry_identity.clone();
    let is_selected = selected_remote_path.as_deref() == Some(entry_identity.as_str());
    let is_marked = selected_remote_paths.contains(&entry_identity);
    let is_renaming = rename.is_some();
    let name_click_path = entry_identity.clone();
    let rename_double_click_path = entry_identity.clone();
    let rename_input_path = entry.path.clone();
    let rename_has_error = rename.as_ref().is_some_and(|rename| rename.invalid);
    let mut rename_input = rename.and_then(|rename| rename.input);
    let is_directory = entry.is_directory();
    let is_marked_or_selected = is_selected || is_marked;
    let size_display = if is_directory {
        "-".to_string()
    } else {
        format_browser_file_size(entry.size)
    };
    let modified_display = format_sftp_modified(entry.modified_at);
    let permissions_display = entry
        .permissions
        .map(format_permissions_octal)
        .unwrap_or_else(|| "-".to_string());
    let detail = div()
        .id("transfer-browser-entry-details")
        .debug_selector(|| "transfer-browser-entry-details".to_string())
        .w(px(296.))
        .max_w(px(296.))
        .flex()
        .flex_col()
        .gap_2()
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .line_height(gpui::rems(1.125))
        .text_color(rgb(palette.text))
        .child(
            div()
                .w_full()
                .pb_2()
                .border_b_1()
                .border_color(rgb(palette.border))
                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                .font_weight(nyaterm_ui::typography::UI_WEIGHT_HEADING)
                .whitespace_normal()
                .child(entry.name.clone()),
        )
        .child(transfer_browser_detail_row(
            palette,
            nyaterm_i18n::t!("fileExplorer.mtime").to_string(),
            modified_display.clone(),
        ))
        .child(transfer_browser_detail_row(
            palette,
            nyaterm_i18n::t!("fileExplorer.size").to_string(),
            size_display.clone(),
        ))
        .child(transfer_browser_detail_row(
            palette,
            nyaterm_i18n::t!("fileExplorer.permissions").to_string(),
            permissions_display.clone(),
        ))
        .child(transfer_browser_detail_row(
            palette,
            nyaterm_i18n::t!("fileExplorer.owner").to_string(),
            if entry.owner.is_empty() {
                "-".to_string()
            } else {
                entry.owner.clone()
            },
        ))
        .child(transfer_browser_detail_row(
            palette,
            nyaterm_i18n::t!("fileExplorer.group").to_string(),
            if entry.group.is_empty() {
                "-".to_string()
            } else {
                entry.group.clone()
            },
        ));
    let row_group = SharedString::from(format!("transfer-browser-entry-group-{entry_identity}"));
    div()
        .opacity(if cut { 0.5 } else { 1.0 })
        .id(SharedString::from(format!(
            "transfer-browser-entry-{entry_identity}"
        )))
        .group(row_group.clone())
        .debug_selector({
            let entry_identity = entry_identity.clone();
            move || format!("transfer-browser-entry-{entry_identity}")
        })
        .relative()
        .h(px(metrics.file_row_height()))
        .flex()
        .items_center()
        .cursor_default()
        .child(
            div()
                .absolute()
                .top(px(1.))
                .bottom(px(1.))
                .left(px(4.))
                .right(px(4.))
                .rounded(px(nyaterm_ui::tokens::RADIUS_CONTROL))
                .bg(if is_marked_or_selected {
                    gpui::rgba(palette.selection_bg_rgba())
                } else {
                    gpui::rgba(0x00000000)
                })
                .group_hover(row_group, move |this| {
                    this.bg(if is_marked_or_selected {
                        gpui::rgba(palette.selection_hover_rgba())
                    } else {
                        rgb(palette.hover)
                    })
                }),
        )
        .when_some(drag, |this, decorate| decorate(this))
        .on_mouse_down(
            MouseButton::Middle,
            middle_click_path((!is_renaming).then_some(BrowserPath::Entry(entry.path)), cx),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |panel, event: &MouseDownEvent, window, cx| {
                if !is_renaming {
                    panel.dispatch_browser(
                        BrowserAction::EntryMouseDown {
                            key: &mouse_down_path,
                            event,
                        },
                        Some(window),
                        cx,
                    );
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |panel, _: &MouseDownEvent, window, cx| {
                panel.dispatch_browser(
                    BrowserAction::EntryContext { key: &context_path },
                    Some(window),
                    cx,
                )
            }),
        )
        .on_mouse_move(cx.listener(move |panel, event: &MouseMoveEvent, _, cx| {
            if !is_renaming {
                panel.dispatch_browser(
                    BrowserAction::EntryMouseMove {
                        key: &mouse_move_path,
                        event,
                    },
                    None,
                    cx,
                );
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|panel, event: &MouseUpEvent, _, cx| {
                panel.dispatch_browser(BrowserAction::EntryMouseUp(event), None, cx)
            }),
        )
        .on_click(cx.listener(move |panel, event: &ClickEvent, window, cx| {
            if !is_renaming {
                panel.dispatch_browser(
                    BrowserAction::EntryClick {
                        key: &entry_identity,
                        event,
                    },
                    Some(window),
                    cx,
                );
            }
        }))
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(move |panel, _, _, cx| {
                panel.dispatch_browser(
                    BrowserAction::EntryMouseUpOutside {
                        key: &mouse_up_out_path,
                    },
                    None,
                    cx,
                );
            }),
        )
        .child(
            div()
                .min_w_0()
                .w(column_widths.name)
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                .font_weight(if is_marked_or_selected {
                    nyaterm_ui::typography::UI_WEIGHT_ACTIVE
                } else {
                    gpui::FontWeight::NORMAL
                })
                .text_color(if is_marked_or_selected {
                    rgb(palette.selection_foreground(palette.modern_island_surface()))
                } else {
                    rgb(palette.text)
                })
                .child(transfer_entry_icon(
                    palette,
                    &entry.name,
                    is_directory,
                    entry.file_type == SftpFileType::Symlink,
                    is_marked_or_selected,
                ))
                .when(is_renaming, |this| {
                    this.child(
                        div()
                            .id(SharedString::from(format!(
                                "transfer-browser-rename-input-{rename_input_path}"
                            )))
                            .min_w_0()
                            .flex_1()
                            .font_family(gpui_code_font_family())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |panel, event: &MouseDownEvent, window, cx| {
                                    if event.click_count >= 2 && !event.modifiers.modified() {
                                        panel.dispatch_browser(
                                            BrowserAction::RenameDoubleClick {
                                                key: &rename_double_click_path,
                                            },
                                            Some(window),
                                            cx,
                                        );
                                    };
                                    cx.stop_propagation();
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(|panel, _, _, cx| {
                                    panel.dispatch_browser(
                                        BrowserAction::SuppressContext,
                                        None,
                                        cx,
                                    );
                                    cx.stop_propagation();
                                }),
                            )
                            .on_click(|_, _, cx| {
                                cx.stop_propagation();
                            })
                            // A name that cannot be saved reddens the box.
                            .when(rename_has_error, |this| {
                                this.rounded_sm().border_1().border_color(rgb(0x7f1d1d))
                            })
                            // Escape and Enter belong to the row, which the box
                            // leaves unconsumed.
                            .on_key_down(cx.listener(|panel, event: &KeyDownEvent, window, cx| {
                                panel.dispatch_browser(
                                    BrowserAction::RenameKey(event),
                                    Some(window),
                                    cx,
                                )
                            }))
                            .children(rename_input.take()),
                    )
                })
                .when(!is_renaming, |this| {
                    this.child(
                        NyaHoverCard::new(
                            format!("transfer-browser-entry-detail-{name_click_path}"),
                            div()
                                .id(SharedString::from(format!(
                                    "transfer-browser-entry-name-{name_click_path}"
                                )))
                                .min_w_0()
                                .flex_1()
                                .on_click(cx.listener(move |panel, event: &ClickEvent, _, cx| {
                                    panel.dispatch_browser(
                                        BrowserAction::NameClick {
                                            key: &name_click_path,
                                            event,
                                        },
                                        None,
                                        cx,
                                    )
                                }))
                                .truncate()
                                .child(entry.name.clone()),
                            detail,
                        )
                        .at_pointer()
                        .flexible_trigger()
                        .open_delay(std::time::Duration::from_millis(800))
                        .close_delay(std::time::Duration::from_millis(250)),
                    )
                }),
        )
        .child(
            div()
                .w(column_widths.modified)
                .flex_none()
                .px_2()
                .truncate()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .font_family(gpui_code_font_family())
                .text_color(rgb(palette.text_muted))
                .child(modified_display),
        )
        .child(
            div()
                .w(column_widths.size)
                .flex_none()
                .px_2()
                .truncate()
                .text_right()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(size_display),
        )
        .child(
            div()
                .w(column_widths.permissions)
                .flex_none()
                .px_2()
                .truncate()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .font_family(gpui_code_font_family())
                .text_color(rgb(palette.text_muted))
                .child(permissions_display),
        )
        .child(
            div()
                .w(column_widths.owner)
                .flex_none()
                .px_2()
                .truncate()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(if entry.owner.is_empty() {
                    "-".to_string()
                } else {
                    entry.owner.clone()
                }),
        )
        .child(
            div()
                .w(column_widths.group)
                .flex_none()
                .px_2()
                .truncate()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(if entry.group.is_empty() {
                    "-".to_string()
                } else {
                    entry.group.clone()
                }),
        )
}

#[cfg(test)]
mod format_tests {
    use super::format_browser_file_size;

    #[test]
    fn browser_sizes_follow_tauri_labels_without_changing_transfer_progress() {
        assert_eq!(format_browser_file_size(None), "-");
        assert_eq!(format_browser_file_size(Some(0)), "-");
        assert_eq!(format_browser_file_size(Some(512)), "512 B");
        assert_eq!(format_browser_file_size(Some(1536)), "1.5 KiB");
        assert_eq!(format_browser_file_size(Some(1024 * 1024)), "1.0 MiB");
    }

    #[test]
    fn browser_sizes_promote_units_at_each_binary_threshold() {
        for (exponent, unit, previous_unit) in [
            (1, "KiB", "B"),
            (2, "MiB", "KiB"),
            (3, "GiB", "MiB"),
            (4, "TiB", "GiB"),
            (5, "PiB", "TiB"),
            (6, "EiB", "PiB"),
        ] {
            let threshold = 1024_u64.pow(exponent);
            let below_threshold = if exponent == 1 {
                "1023 B".to_string()
            } else {
                format!("1024.0 {previous_unit}")
            };
            assert_eq!(
                format_browser_file_size(Some(threshold - 1)),
                below_threshold
            );
            assert_eq!(
                format_browser_file_size(Some(threshold)),
                format!("1.0 {unit}")
            );
            assert_eq!(
                format_browser_file_size(Some(threshold + threshold / 2)),
                format!("1.5 {unit}")
            );
        }
    }

    #[test]
    fn browser_sizes_handle_the_largest_byte_count() {
        assert_eq!(format_browser_file_size(Some(u64::MAX)), "16.0 EiB");
    }
}
