use crate::formatting::format_browser_file_size;
use gpui::{
    AnyElement, App, IntoElement, MouseButton, MouseDownEvent, Pixels, ScrollHandle, SharedString,
    UniformListScrollHandle, Window, div, prelude::*, px, rgb, rgba, svg,
};
use nyaterm_core::truncate_preview;
use nyaterm_files::sftp::{SftpFileEntry, SftpFileType};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaHorizontalScrollbar, NyaUniformListScrollbar, ThemePalette};
use std::collections::HashSet;
const FILE_BROWSER_SCROLLBAR_SIZE_PX: f32 = 16.;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferBrowserAvailability {
    NoSession,
    UnsupportedSession,
    DisconnectedSession,
    Browsable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransferBrowserFooterStats {
    pub selected_file_size: u64,
    pub selected_item_count: usize,
    pub total_file_size: u64,
    pub total_item_count: usize,
}

pub fn transfer_browser_footer_stats(
    all_entries: &[SftpFileEntry],
    visible_entries: &[SftpFileEntry],
    selected_path: Option<&str>,
    selected_paths: &HashSet<String>,
    show_hidden_files: bool,
) -> TransferBrowserFooterStats {
    let totals = all_entries
        .iter()
        .filter(|entry| show_hidden_files || !entry.name.starts_with('.'));
    let mut total_item_count = 0;
    let mut total_file_size = 0u64;
    for entry in totals {
        total_item_count += 1;
        if entry.file_type != SftpFileType::Directory {
            total_file_size = total_file_size.saturating_add(entry.size.unwrap_or(0));
        }
    }

    let is_selected = |entry: &SftpFileEntry| {
        if selected_paths.is_empty() {
            selected_path == Some(entry.identity_key().as_str())
        } else {
            selected_paths.contains(&entry.identity_key())
        }
    };
    let mut selected_item_count = 0;
    let mut selected_file_size = 0u64;
    for entry in visible_entries.iter().filter(|entry| is_selected(entry)) {
        selected_item_count += 1;
        if entry.file_type != SftpFileType::Directory {
            selected_file_size = selected_file_size.saturating_add(entry.size.unwrap_or(0));
        }
    }

    TransferBrowserFooterStats {
        selected_file_size,
        selected_item_count,
        total_file_size,
        total_item_count,
    }
}

pub fn unavailable(
    availability: TransferBrowserAvailability,
    palette: ThemePalette,
    transparent_surface: gpui::Rgba,
) -> gpui::Stateful<gpui::Div> {
    let (title, description) = match availability {
        TransferBrowserAvailability::UnsupportedSession => (
            t!("fileExplorer.unsupportedSession"),
            Some(t!("fileExplorer.unsupportedSessionDesc")),
        ),
        TransferBrowserAvailability::NoSession
        | TransferBrowserAvailability::DisconnectedSession => {
            (t!("fileExplorer.connectToSession"), None)
        }
        TransferBrowserAvailability::Browsable => unreachable!(),
    };

    div()
        .id(SharedString::from("transfer-browser-panel"))
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .bg(transparent_surface)
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .px_4()
                .gap_1()
                .text_center()
                .child(
                    svg()
                        .size(px(28.))
                        .flex_none()
                        .path("icons/fe/folder-off.svg")
                        .text_color(rgb(palette.text_dimmed)),
                )
                .child(
                    div()
                        .mt_1()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(title),
                )
                .when_some(description, |this, description| {
                    this.child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_dimmed))
                            .child(description),
                    )
                }),
        )
}

pub fn loading(palette: ThemePalette) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .px_4()
                .py_8()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_dimmed))
                .child(t!("fileExplorer.loading")),
        )
        .into_any_element()
}
pub fn empty(palette: ThemePalette, error: Option<&str>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .px_4()
                .py_8()
                .gap_1()
                .child(if let Some(error) = error {
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.danger))
                        .child(truncate_preview(error, 120))
                } else {
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(t!("fileExplorer.emptyDirectory"))
                }),
        )
        .into_any_element()
}
pub fn no_results(palette: ThemePalette) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .px_4()
                .py_8()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_dimmed))
                .child(t!("fileExplorer.noSearchResults")),
        )
        .into_any_element()
}
pub struct BrowserTable<'a> {
    pub table_width: Pixels,
    pub header_height: f32,
    pub horizontal: &'a ScrollHandle,
    pub vertical: &'a UniformListScrollHandle,
    pub show_list_scrollbar: bool,
    pub rows: AnyElement,
    pub header: AnyElement,
}
pub fn table(
    view: BrowserTable<'_>,
    capture: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    context: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    middle: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let BrowserTable {
        table_width,
        header_height,
        horizontal,
        vertical,
        show_list_scrollbar,
        rows,
        header,
    } = view;
    div()
        .id(SharedString::from("transfer-browser-table-viewport"))
        .relative()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .overflow_hidden()
        .capture_any_mouse_down(capture)
        .on_mouse_down(MouseButton::Right, context)
        .child(
            div()
                .id(SharedString::from("transfer-browser-table-scroll"))
                .debug_selector(|| "transfer-browser-table-scroll".into())
                .size_full()
                .min_w_0()
                .overflow_x_scroll()
                .overflow_y_hidden()
                .restrict_scroll_to_axis()
                .track_scroll(horizontal)
                .child(
                    div()
                        .min_w(table_width)
                        .h_full()
                        .flex()
                        .flex_col()
                        .child(header)
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_h_0()
                                .on_mouse_down(MouseButton::Middle, middle)
                                .child(rows),
                        ),
                ),
        )
        .when(show_list_scrollbar, |this| {
            this.child(
                // Spans the row viewport rather than just the track strip:
                // the bar's hitbox is what hover-to-reveal watches, and it
                // also makes the thumb proportional to the real viewport.
                // `Scrollbar::vertical` still lays its track at the right edge.
                div()
                    .absolute()
                    .top(px(header_height))
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .child(NyaUniformListScrollbar::new(
                        "transfer-browser-vertical-scrollbar",
                        vertical,
                    )),
            )
        })
        .child(
            // Also viewport-spanning, and it keeps the header so hovering the
            // column titles reveals the bar too. Inset by a full track width
            // on the right: the two axes are independent `Scrollbar` elements,
            // so the vendor's own corner-avoidance does not apply.
            div()
                .absolute()
                .inset_0()
                .right(px(FILE_BROWSER_SCROLLBAR_SIZE_PX))
                .child(NyaHorizontalScrollbar::new(
                    "transfer-browser-horizontal-scrollbar",
                    horizontal,
                )),
        )
}
pub fn footer(
    palette: ThemePalette,
    transparent_surface: gpui::Rgba,
    loading: bool,
    count: usize,
    error: Option<&str>,
    footer_stats: TransferBrowserFooterStats,
    actions: AnyElement,
) -> gpui::Div {
    let footer_size_text =
        if footer_stats.selected_item_count > 0 && footer_stats.selected_file_size > 0 {
            format!(
                "{}/{}",
                format_browser_file_size(Some(footer_stats.selected_file_size)),
                format_browser_file_size(Some(footer_stats.total_file_size))
            )
        } else {
            format_browser_file_size(Some(footer_stats.total_file_size))
        };
    div()
        .h(px(28.))
        .flex_none()
        .px_2()
        .border_t_1()
        .border_color(rgba(palette.divider_border_rgba()))
        .bg(transparent_surface)
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            div()
                .min_w_0()
                .flex()
                .items_center()
                .gap_3()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .when(loading, |this| {
                    this.child(format!("{} · {}", t!("fileExplorer.loading"), count))
                })
                .when_some(error, |this, error| {
                    this.child(truncate_preview(error, 120))
                })
                .when(
                    !loading && error.is_none() && footer_stats.total_item_count > 0,
                    |this| {
                        this.child(if footer_stats.selected_item_count > 0 {
                            t!(
                                "fileExplorer.selectedItems",
                                selected = footer_stats.selected_item_count.to_string(),
                                total = footer_stats.total_item_count.to_string()
                            )
                        } else {
                            t!(
                                "fileExplorer.totalItems",
                                count = footer_stats.total_item_count.to_string(),
                            )
                        })
                        .child(footer_size_text)
                    },
                ),
        )
        .child(actions)
}
pub fn external_drop(palette: ThemePalette, local_backend: bool) -> gpui::Div {
    div()
        .absolute()
        .inset_2()
        .rounded_lg()
        .border_2()
        .border_color(rgb(palette.link))
        .bg(rgba(0x3b82f624))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .max_w(px(340.))
                .rounded_lg()
                .border_1()
                .border_color(rgb(palette.link))
                .bg(rgb(palette.surface))
                .px_6()
                .py_4()
                .shadow_lg()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight(700.))
                        .text_color(rgb(palette.text))
                        .child(t!("fileExplorer.externalDropOverlayTitle")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!(if local_backend {
                            "fileExplorer.externalDropLocalCopyHint"
                        } else {
                            "fileExplorer.externalDropOverlayHint"
                        })),
                ),
        )
}
pub fn favorites_menu_width(label_width: f32, viewport_width: f32) -> f32 {
    let available_width = (viewport_width - 16.).max(1.);
    // Preserve the normal minimum whenever it fits; containment takes priority
    // in windows narrower than 260px plus the two 8px margins.
    let min_width = 260_f32.min(available_width);
    let max_width = 400_f32.min(available_width);
    // Menu border/padding, row padding, 18px icon, gap, and the always-reserved
    // remove button plus clearance for the overlay scrollbar.
    (label_width.ceil() + 88.).clamp(min_width, max_width)
}
