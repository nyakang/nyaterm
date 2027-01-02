use super::super::browser_filter::{TransferBrowserFooterStats, transfer_browser_footer_stats};
use nyaterm_ui::visual::radius;

use super::super::panel::TransferPanel;
use super::super::{
    TransferBrowserAvailability, TransferBrowserEntryRowPresentation,
    TransferBrowserSortHeaderState, normalized_transfer_browser_path, sort_header_cell,
    transfer_browser_entry_row, transfer_browser_parent_entry_row, transfer_browser_path_is_root,
    transfer_browser_table_width,
};
use super::helpers::{compact_transfer_footer_button, compact_transfer_footer_button_active};
use gpui::{
    AnyElement, Context, IntoElement, KeyDownEvent, ListHorizontalSizingBehavior, MouseDownEvent,
    SharedString, div, prelude::*, px, rgb, svg, uniform_list,
};
use nyaterm_core::truncate_preview;
use nyaterm_file_browser_gpui::transfer_view::actions::{BrowserPath, middle_click_path};
use nyaterm_file_browser_gpui::transfer_view::browser as view;
use nyaterm_files::file_browser::listing::FileBrowserSortColumn;
use nyaterm_i18n::t;
use nyaterm_ui::{NyaContextMenu, NyaSearchInput};

/// The SFTP browser.
///
/// Takes no `NyaTermApp`, including inside the `uniform_list` processor: that runs
/// during the draw, so an app read there is recorded exactly like one in `render`.
pub(in crate::features::pages::transfers) fn transfer_browser_view(
    panel: &TransferPanel,
    window: &mut gpui::Window,
    cx: &mut Context<TransferPanel>,
) -> impl IntoElement {
    {
        let snapshot = panel
            .snapshot()
            .expect("the caller returns early without a snapshot");
        let chrome = snapshot.chrome;
        let browser = &snapshot.browser;
        let availability = snapshot.availability;
        let palette = chrome.palette;
        let transparent_surface = chrome.transparent_surface;
        let section_header = chrome.transparent_section_header;
        if availability != TransferBrowserAvailability::Browsable {
            return view::unavailable(availability, palette, transparent_surface);
        }

        let can_transfer = availability == TransferBrowserAvailability::Browsable;
        let tree_mode = browser.view_mode == nyaterm_core::TransferBrowserViewMode::Tree;
        let _selected = browser
            .selected_remote_path
            .as_deref()
            .map(|path| truncate_preview(path, 56))
            .unwrap_or_else(|| "none".to_string());
        let visible_entries = browser.visible_entries.clone();
        let column_widths =
            browser
                .column_widths
                .fitted(window, &browser.manual_columns, |column| {
                    let key = match column {
                        FileBrowserSortColumn::Name => "fileExplorer.name",
                        FileBrowserSortColumn::Modified => "fileExplorer.mtime",
                        FileBrowserSortColumn::Size => "fileExplorer.size",
                        FileBrowserSortColumn::Permissions => "fileExplorer.permissions",
                        FileBrowserSortColumn::Owner => "fileExplorer.owner",
                        FileBrowserSortColumn::Group => "fileExplorer.group",
                    };
                    t!(key).to_uppercase()
                });
        let table_width = transfer_browser_table_width(column_widths);
        let resizing_column = browser.column_resize.map(|state| state.column);
        let sort_header_state = TransferBrowserSortHeaderState {
            name_inset: chrome.metrics.row_inset() + nyaterm_ui::visual::space::LABEL,
            header_height: chrome.metrics.table_header_height(),
            header_bg: section_header,
            active_column: browser.sort_column,
            direction: browser.sort_direction,
            resizing_column,
        };
        let footer_stats = if tree_mode {
            let mut stats = TransferBrowserFooterStats {
                selected_file_size: 0,
                selected_item_count: 0,
                total_file_size: 0,
                total_item_count: 0,
            };
            for row in browser.tree.rows.iter().filter(|row| !row.root) {
                stats.total_item_count += 1;
                if let Some(entry) = row.entry.as_ref()
                    && entry.file_type != nyaterm_files::sftp::SftpFileType::Directory
                {
                    stats.total_file_size = stats
                        .total_file_size
                        .saturating_add(entry.size.unwrap_or(0));
                    if browser.tree.selected.contains(&row.key) {
                        stats.selected_file_size = stats
                            .selected_file_size
                            .saturating_add(entry.size.unwrap_or(0));
                    }
                }
                if browser.tree.selected.contains(&row.key) {
                    stats.selected_item_count += 1;
                }
            }
            stats
        } else {
            transfer_browser_footer_stats(
                &browser.all_entries,
                &visible_entries,
                browser.selected_remote_path.as_deref(),
                &browser.selected_remote_paths,
                browser.show_hidden_files,
            )
        };
        let search_active = !browser.search.trim().is_empty();
        let search_expanded = browser.search_expanded || search_active;
        let search_in_header = browser
            .toolbar_layout
            .header_ordered(
                nyaterm_core::models::settings::action_layout::ActionSurface::FileBrowserToolbar
                    .catalog(),
            )
            .contains(&"search");
        let menu_app = panel.app_handle();
        // The field is built where the search is revealed, not here: this is a
        // render path, and `text_input` would create it on the first frame.
        let search_input = search_expanded
            .then(|| browser.search_field.clone())
            .flatten()
            .map(|field| {
                let close = div()
                    .id(SharedString::from("transfer-browser-clear-search"))
                    .size(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(radius::SMALL)
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .cursor_pointer()
                    .hover(move |this| {
                        this.bg(rgb(palette.surface_elevated))
                            .text_color(rgb(palette.text))
                    })
                    .child(
                        svg()
                            .size(px(13.))
                            .path("icons/window/close.svg")
                            .text_color(rgb(palette.text_muted)),
                    )
                    .on_click(cx.listener(|panel, _, window, cx| {
                        cx.stop_propagation();
                        panel.with_app(cx, |this, cx| {
                            this.clear_or_close_transfer_browser_search(window, cx);
                        })
                    }));
                div()
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .child(
                        NyaSearchInput::new("transfer-browser-search", &field)
                            .metrics(chrome.metrics)
                            .compact()
                            .bare()
                            .trailing(close)
                            .on_key_down(cx.listener(|panel, event: &KeyDownEvent, window, cx| {
                                panel.with_app(cx, |this, cx| {
                                    if event.keystroke.key == "escape" {
                                        cx.stop_propagation();
                                        this.clear_or_close_transfer_browser_search(window, cx);
                                    }
                                })
                            })),
                    )
                    .into_any_element()
            });
        let current_browser_path = normalized_transfer_browser_path(&browser.path);
        let has_parent_entry =
            can_transfer && !transfer_browser_path_is_root(&current_browser_path);
        let show_list_scrollbar = can_transfer && !visible_entries.is_empty();
        let auto_sync_cwd = browser.auto_sync_cwd_enabled;
        let auto_cwd_tracking_available = can_transfer
            && browser.connection_id.is_some()
            && (browser.cwd_tracking.can_follow() || auto_sync_cwd);
        let external_drop_hover = browser.external_drop_hover;
        let show_parent_only = browser.all_entries.is_empty()
            && !browser.loading
            && has_parent_entry
            && browser.error.is_none();
        let message = if browser.loading && browser.all_entries.is_empty() {
            Some(view::loading(palette))
        } else if browser.all_entries.is_empty() {
            Some(view::empty(palette, browser.error.as_deref()))
        } else if visible_entries.is_empty() {
            Some(view::no_results(
                palette,
                nyaterm_ui::NyaButton::new(
                    "file-clear-filter",
                    nyaterm_i18n::t!("fileExplorer.clearSearch"),
                )
                .small()
                .on_click(cx.listener(|panel, _, window, cx| {
                    cx.stop_propagation();
                    panel.with_app(cx, |app, cx| {
                        app.clear_or_close_transfer_browser_search(window, cx)
                    });
                })),
            ))
        } else {
            None
        };
        let rows: AnyElement = if show_parent_only {
            transfer_browser_parent_entry_row(palette, column_widths, chrome.metrics, cx)
                .into_any_element()
        } else if message.is_some() {
            div().into_any_element()
        } else {
            let parent_count = usize::from(has_parent_entry);
            let total_entries = visible_entries.len() + parent_count;
            let _name_placeholder = t!("fileExplorer.name");
            let mut list = uniform_list(
                "transfer-browser-rows",
                total_entries,
                // Still only the visible range, and now built from the snapshot
                // rather than by re-entering the app for every row on screen.
                cx.processor(move |panel, range: std::ops::Range<usize>, window, cx| {
                    let mut items = Vec::with_capacity(range.len());
                    let Some(snapshot) = panel.snapshot() else {
                        return items;
                    };
                    let browser = &snapshot.browser;
                    let renaming = browser.rename.clone();
                    let focused = browser.focus.contains_focused(window, cx);
                    let selected = |id: &String| browser.selected_remote_path.as_ref() == Some(id)
                        || browser.selected_remote_paths.contains(id);
                    let joins = |index: usize| index.checked_sub(parent_count)
                        .and_then(|i| browser.visible_entries.get(i))
                        .is_some_and(|entry| selected(&entry.identity_key()));
                    let row_style = palette.row_style_on(if chrome.modern {
                        palette.modern_island_surface()
                    } else {
                        palette.surface
                    });
                    let visible_entries = browser.visible_entries.clone();
                    for index in range {
                        if has_parent_entry && index == 0 {
                            items.push(
                                transfer_browser_parent_entry_row(palette, column_widths, chrome.metrics, cx)
                                    .into_any_element(),
                            );
                            continue;
                        }
                        let Some(entry) = visible_entries
                            .get(index.saturating_sub(parent_count))
                            .cloned()
                        else {
                            continue;
                        };
                        let rename_input = renaming
                            .as_ref()
                            .filter(|state| state.old_path == entry.path)
                            // The field is built where the rename opens, not here.
                            .zip(browser.rename_field.clone())
                            .map(|(state, field)| {
                                nyaterm_ui::NyaInputShell::new(
                                    SharedString::from(format!(
                                        "transfer.rename.{}",
                                        state.old_path
                                    )),
                                    &field,
                                )
                                .metrics(chrome.metrics)
                                .compact()
                                .into_any_element()
                            });
                        let id = entry.identity_key();
                        let is_selected = selected(&id);
                        items.push(
                            transfer_browser_entry_row(
                                TransferBrowserEntryRowPresentation {
                                    palette,
                                    metrics: chrome.metrics,
                                    cut: browser.cut_paths.contains(&id),
                                    entry,
                                    row_style,
                                    viewport: &browser.horizontal_scroll,
                                    panel_width: chrome.panel_width,
                                    row_state: nyaterm_ui::visual::RowVisualState {
                                        selected: is_selected,
                                        inactive: !focused,
                                        position: if is_selected {
                                            nyaterm_ui::visual::SelectionPosition::adjacent(
                                                index > 0 && joins(index - 1), joins(index + 1))
                                        } else { Default::default() },
                                        ..Default::default()
                                    },
                                    column_widths,
                                    rename_state: renaming.clone(),
                                    rename_input,
                                    local_backend: browser.local_backend,
                                    virtual_drag_supported: crate::features::transfers::drag_export::transfer_drag_supported(false, window.supports_virtual_file_drag(), window.supports_file_promise_drag()),
                                    app_handle: panel.app_handle(),
                                },
                                cx,
                            )
                            .into_any_element(),
                        );
                    }
                    #[cfg(test)]
                    panel.note_rows_built(items.len());
                    items
                }),
            );
            list.style().restrict_scroll_to_axis = Some(true);
            list.h_full()
                .min_h_0()
                .min_w(table_width)
                .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::FitList)
                .track_scroll(&browser.list_scroll)
                .into_any_element()
        };

        div()
            .id(SharedString::from("transfer-browser-panel"))
            .key_context(crate::shortcuts::FILE_EXPLORER_KEY_CONTEXT)
            .size_full()
            .flex()
            .flex_col()
            .relative()
            .overflow_hidden()
            .bg(transparent_surface)
            .track_focus(&browser.focus)
            .can_drop({
                let ordinary_transfer = browser.ordinary_transfer;
                move |drag, _, _| ordinary_transfer && drag.is::<gpui::ExternalPaths>()
            })
            .on_drag_move(cx.listener(
                |panel, event: &gpui::DragMoveEvent<gpui::ExternalPaths>, _, cx| {
                    panel.with_app(cx, |this, cx| {
                        this.set_transfer_browser_external_drop_hover(
                            event.bounds.contains(&event.event.position),
                            cx,
                        );
                    })
                },
            ))
            .on_drop(cx.listener(|panel, paths: &gpui::ExternalPaths, _, cx| {
                panel.with_app(cx, |this, cx| {
                    this.handle_transfer_browser_external_file_drop(paths.paths().to_vec(), cx);
                })
            }))
            .on_key_down(cx.listener(|panel, event: &KeyDownEvent, window, cx| {
                panel.with_app(cx, |this, cx| {
                    this.handle_transfer_browser_key_down(event, window, cx);
                })
            }))
            .when(can_transfer, |this| {
                this.child(
                    div()
                        .relative()
                        .h(px(chrome.metrics.panel_header_height()))
                        .px_1()
                        .border_b_1()
                        .border_color(if chrome.modern {
                            gpui::rgba(palette.divider_border_rgba())
                        } else {
                            rgb(palette.border)
                        })
                        .bg(section_header)
                        .flex()
                        .items_center()
                        .child(super::toolbar::toolbar(
                            panel,
                            footer_stats.selected_item_count > 0,
                            cx,
                        ))
                        .when(
                            search_expanded && !tree_mode && !search_in_header,
                            |toolbar| {
                                toolbar.child(
                                    nyaterm_ui::file_navigation::search_overlay(
                                        palette,
                                        div()
                                            .h_full()
                                            .min_w_0()
                                            .flex_1()
                                            .flex()
                                            .children(search_input),
                                    )
                                    .id(SharedString::from("transfer-browser-search-overlay"))
                                    .on_click(|_, _, cx| cx.stop_propagation()),
                                )
                            },
                        ),
                )
                .when(!tree_mode || browser.path_editing, |this| {
                    this.child(super::super::path_bar::transfer_browser_path_row(
                        panel,
                        current_browser_path.clone(),
                        cx,
                    ))
                })
            })
            .child(if tree_mode {
                super::super::tree::transfer_tree_view(panel, cx).into_any_element()
            } else {
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(
                        NyaContextMenu::new_dynamic(
                            view::table(
                                view::BrowserTable {
                                    table_width,
                                    header_height: sort_header_state.header_height,
                                    horizontal: &browser.horizontal_scroll,
                                    vertical: &browser.list_scroll,
                                    show_list_scrollbar,
                                    message: message.map(|element| {
                                        (
                                            if show_parent_only {
                                                chrome.metrics.file_row_height()
                                            } else {
                                                0.
                                            },
                                            element,
                                        )
                                    }),
                                    rows,
                                    header: div()
                                        .flex()
                                        .items_center()
                                        .gap_0()
                                        .child(sort_header_cell(
                                            palette,
                                            FileBrowserSortColumn::Name,
                                            t!("fileExplorer.name"),
                                            column_widths.name,
                                            sort_header_state,
                                            cx,
                                        ))
                                        .child(sort_header_cell(
                                            palette,
                                            FileBrowserSortColumn::Modified,
                                            t!("fileExplorer.mtime"),
                                            column_widths.modified,
                                            sort_header_state,
                                            cx,
                                        ))
                                        .child(sort_header_cell(
                                            palette,
                                            FileBrowserSortColumn::Size,
                                            t!("fileExplorer.size"),
                                            column_widths.size,
                                            sort_header_state,
                                            cx,
                                        ))
                                        .child(sort_header_cell(
                                            palette,
                                            FileBrowserSortColumn::Permissions,
                                            t!("fileExplorer.permissions"),
                                            column_widths.permissions,
                                            sort_header_state,
                                            cx,
                                        ))
                                        .child(sort_header_cell(
                                            palette,
                                            FileBrowserSortColumn::Owner,
                                            t!("fileExplorer.owner"),
                                            column_widths.owner,
                                            sort_header_state,
                                            cx,
                                        ))
                                        .child(sort_header_cell(
                                            palette,
                                            FileBrowserSortColumn::Group,
                                            t!("fileExplorer.group"),
                                            column_widths.group,
                                            sort_header_state,
                                            cx,
                                        ))
                                        .into_any_element(),
                                },
                                panel.capture_browser_mouse_down(cx),
                                cx.listener(|panel, _: &MouseDownEvent, window, cx| {
                                    panel.with_app(cx, |this, cx| {
                                        this.prepare_transfer_browser_current_context_menu(
                                            window, cx,
                                        );
                                    })
                                }),
                                middle_click_path(Some(BrowserPath::Current), cx),
                            ),
                            // Items are still built on the app, and still only when the menu
                            // opens, reached weakly rather than held.
                            move |_, cx| {
                                menu_app
                                    .update(cx, |this, cx| {
                                        this.transfer_browser_context_menu_items(cx)
                                    })
                                    .unwrap_or_default()
                            },
                        )
                        // Match the Tauri file-explorer menu width (w-52 / min-w-[200px]);
                        // 208px is the 13rem (w-52) equivalent so labels and shortcuts do not
                        // reflow between items when the menu opens.
                        .min_width(px(208.)),
                    )
                    .into_any_element()
            })
            // Tauri FileExplorer footer: totals left, cwd sync / send icons right.
            .child(view::footer(
                palette,
                transparent_surface,
                browser.loading,
                browser.all_entries.len(),
                browser.error.as_deref(),
                footer_stats,
                div()
                    .flex()
                    .items_center()
                    .gap_0()
                    .child(compact_transfer_footer_button(
                        palette,
                        "transfer-browser-footer-sync-cwd",
                        "icons/fe/folder-sync.svg",
                        t!(browser.cwd_tracking.hint_key()),
                        can_transfer
                            && browser.cwd_tracking
                                == crate::models::transfer_ui::TransferCwdTracking::Ready,
                        cx.listener(|panel, _, _window, cx| {
                            panel.with_app(cx, |this, cx| {
                                this.start_transfer_sync_cwd_job(cx);
                            })
                        }),
                    ))
                    .child(compact_transfer_footer_button_active(
                        palette,
                        "transfer-browser-footer-auto-sync",
                        "icons/fe/sync.svg",
                        if browser.cwd_tracking.can_follow() && browser.connection_id.is_some() {
                            t!("fileExplorer.autoSyncTerminalPath")
                        } else if browser.connection_id.is_some() {
                            t!(browser.cwd_tracking.hint_key())
                        } else {
                            t!("fileExplorer.cwdTrackingUnavailable")
                        },
                        auto_sync_cwd,
                        auto_cwd_tracking_available,
                        cx.listener(|panel, _, _window, cx| {
                            panel.with_app(cx, |this, cx| {
                                this.toggle_transfer_browser_auto_sync_cwd(cx);
                            })
                        }),
                    ))
                    .child(compact_transfer_footer_button(
                        palette,
                        "transfer-browser-footer-send-path",
                        "icons/fe/send-path.svg",
                        t!("fileExplorer.sendToTerminal"),
                        true,
                        cx.listener(|panel, _, window, cx| {
                            panel.with_app(cx, |this, cx| {
                                this.send_current_transfer_browser_path_to_terminal(window, cx);
                            })
                        }),
                    ))
                    .into_any_element(),
            ))
            .when(external_drop_hover, |this| {
                this.child(view::external_drop(palette, browser.local_backend))
            })
    }
}
