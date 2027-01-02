use super::panel::TransferPanel;
use gpui::{
    Context, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, SharedString, div, prelude::*,
    px, uniform_list,
};
use nyaterm_file_browser_gpui::transfer_view::actions::{BrowserPath, middle_click_path};
use nyaterm_file_browser_gpui::transfer_view::models::{InlineRename, RowDragDecorator};
use nyaterm_file_browser_gpui::transfer_view::tree::{
    TreePositionHint, TreeRowPresentation, transfer_tree_row,
};
use nyaterm_files::file_browser::{FileBrowserBackendKind, file_browser_path_eq};
use nyaterm_files::sftp::SftpFileType;
use nyaterm_ui::{NyaContextMenu, NyaUniformListScrollbar};

pub(super) fn transfer_tree_view(
    panel: &TransferPanel,
    cx: &mut Context<TransferPanel>,
) -> impl IntoElement {
    let snapshot = panel.snapshot().expect("transfer snapshot");
    let tree = &snapshot.browser.tree;
    let count = tree.rows.len();
    let scroll = tree.scroll.clone();
    let menu_app = panel.app_handle();
    let position_hint = TreePositionHint {
        tree: tree.clone(),
        local_backend: snapshot.browser.local_backend,
        palette: snapshot.chrome.palette,
    };
    div()
        .id("transfer-directory-tree")
        .w_full()
        .flex_1()
        .h_full()
        .min_h_0()
        .overflow_hidden()
        .track_focus(&snapshot.browser.tree_focus)
        .on_key_down(cx.listener(|panel, event: &KeyDownEvent, window, cx| {
            panel.with_app(cx, |app, cx| {
                app.handle_transfer_browser_key_down(event, window, cx)
            });
        }))
        .child(
            NyaContextMenu::new_dynamic(
                div()
                    .id("transfer-tree-viewport")
                    .debug_selector(|| "transfer-tree-viewport".to_string())
                    .relative()
                    .size_full()
                    .min_h_0()
                    .overflow_hidden()
                    .capture_any_mouse_down(panel.capture_browser_mouse_down(cx))
                    .on_mouse_down(
                        MouseButton::Middle,
                        middle_click_path(Some(BrowserPath::Current), cx),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|panel, _: &MouseDownEvent, window, cx| {
                            panel.with_app(cx, |app, cx| {
                                app.prepare_transfer_tree_current_context_menu(window, cx);
                            });
                        }),
                    )
                    .child(
                    uniform_list(
                        "transfer-tree-rows",
                        count,
                        cx.processor(|panel, range: std::ops::Range<usize>, window, cx| {
                            let Some(snapshot) = panel.snapshot() else {
                                return Vec::new();
                            };
                            #[cfg(test)]
                            panel.note_rows_built(range.len());
                            let palette = snapshot.chrome.palette;
                            let tree = &snapshot.browser.tree;
                            let rows = tree.rows.clone();
                            let selected = tree.selected.clone();
                            let focused = tree.focused.clone();
                            let active = snapshot.browser.tree_focus.contains_focused(window, cx);
                            let rename = snapshot.browser.rename.clone();
                            let rename_field = snapshot.browser.rename_field.clone();
                            range
                                .filter_map(|index| rows.get(index).cloned().map(|r| (index, r)))
                                .map(|(index, row)| {
                                    let is_selected = selected.contains(&row.key);
                                    let is_focused = active && focused.as_ref() == Some(&row.key);
                                    let is_terminal_cwd = row.directory
                                        && snapshot.browser.terminal_cwd.as_deref().is_some_and(|cwd| {
                                            file_browser_path_eq(
                                                if snapshot.browser.local_backend {
                                                    FileBrowserBackendKind::Local
                                                } else {
                                                    FileBrowserBackendKind::Remote
                                                },
                                                &row.path.display_path,
                                                cwd,
                                            )
                                        });
                                    let is_renaming = row.entry.as_ref().is_some_and(|entry| {
                                        rename
                                            .as_ref()
                                            .is_some_and(|state| state.old_path == entry.path)
                                    });
                                    let rename_input = is_renaming
                                        .then(|| rename_field.clone())
                                        .flatten()
                                        .map(|field| {
                                            nyaterm_ui::NyaInputShell::new(
                                                SharedString::from(format!(
                                                    "transfer.tree.rename.{}",
                                                    row.key
                                                )),
                                                &field,
                                            )
                                            .compact()
                                            .into_any_element()
                                        });
                                    let drag_app = panel.app_handle();
                                    let drag_name = row.label.clone();
                                    let drag_entry = row.entry.clone().filter(|_| !is_renaming && (cfg!(target_os = "linux") || crate::features::transfers::drag_export::transfer_drag_supported(snapshot.browser.local_backend, window.supports_virtual_file_drag(), window.supports_file_promise_drag()))).filter(|entry| matches!(entry.file_type, SftpFileType::File | SftpFileType::Directory));
                                    let cut = row.entry.as_ref().is_some_and(|entry| snapshot.browser.cut_paths.contains(&entry.identity_key()));
                                    let drag = drag_entry.map(|entry| {
                                        let payload = crate::features::transfers::drag_export::DraggedSelection::new_tree(entry);
                                        Box::new(move |element| super::drag_preview::with_transfer_drag(element, payload, drag_app, drag_name, palette)) as RowDragDecorator
                                    });
                                    let joins = |i: usize| rows.get(i).is_some_and(|other| {
                                        other.depth == row.depth && selected.contains(&other.key)
                                    });
                                    let position = if is_selected {
                                        nyaterm_ui::visual::SelectionPosition::adjacent(
                                            index > 0 && joins(index - 1),
                                            joins(index + 1),
                                        )
                                    } else {
                                        Default::default()
                                    };
                                    transfer_tree_row(TreeRowPresentation {
                                        position,
                                        metrics: snapshot.chrome.metrics,
                                        row,
                                        palette,
                                        is_selected,
                                        is_focused,
                                        inactive: !active,
                                        is_terminal_cwd,
                                        cut,
                                        rename: is_renaming.then_some(InlineRename {
                                            input: rename_input,
                                            invalid: false,
                                        }),
                                        drag,
                                    }, cx)
                                })
                                .collect()
                        }),
                    )
                    .size_full()
                    .with_decoration(position_hint)
                    .track_scroll(&scroll),
                )
                    .child(
                    div()
                        .absolute()
                        .inset_0()
                        .child(NyaUniformListScrollbar::new(
                            "transfer-tree-scrollbar",
                            &scroll,
                        )),
                ),
                move |_, cx| {
                    menu_app
                        .update(cx, |app, cx| app.transfer_browser_context_menu_items(cx))
                        .unwrap_or_default()
                },
            )
            .min_width(px(208.)),
        )
}
