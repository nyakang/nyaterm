use super::super::panel::{TransferBrowserPresentation, TransferPanel};
use super::helpers::{
    compact_transfer_toolbar_button, compact_transfer_toolbar_button_active,
    compact_transfer_toolbar_button_enabled, compact_transfer_upload_menu_button,
};
use crate::features::NyaTermApp;
use crate::models::TransferPathPromptKind;
use crate::shortcuts::format_label_with_shortcut;
use gpui::{
    AnyElement, Context, IntoElement, KeyDownEvent, SharedString, Window, div, prelude::*, px, rgb,
    svg,
};
use nyaterm_core::TransferBrowserViewMode;
use nyaterm_core::models::settings::action_layout::ActionSurface;
use nyaterm_ui::{NyaDropdownMenu, NyaMenuItem, NyaSearchInput};
use rust_i18n::t;
use std::collections::HashSet;

/// An open menu must not operate on a newly selected session, directory or file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::features) struct ToolbarTarget {
    pub session: Option<String>,
    pub path: String,
    pub raw_path: Option<String>,
    pub selected: Option<String>,
    pub selection: HashSet<String>,
    pub tree_selection: std::sync::Arc<HashSet<String>>,
    pub view_mode: TransferBrowserViewMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    NewFile,
    NewFolder,
    Upload,
    Download,
    Delete,
    GoUp,
    Refresh,
    Reveal,
    View,
    Search,
    HiddenFiles,
}
impl Action {
    fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "new_file" => Self::NewFile,
            "new_folder" => Self::NewFolder,
            "upload" => Self::Upload,
            "download" => Self::Download,
            "delete" => Self::Delete,
            "go_up" => Self::GoUp,
            "refresh" => Self::Refresh,
            "reveal" => Self::Reveal,
            "view" => Self::View,
            "search" => Self::Search,
            "hidden_files" => Self::HiddenFiles,
            _ => return None,
        })
    }
    fn applicable(self, local: bool, tree: bool) -> bool {
        match self {
            Self::Upload | Self::Download => !local,
            Self::GoUp | Self::Search => !tree,
            Self::Reveal => tree,
            _ => true,
        }
    }
    fn presentation(
        self,
        browser: &TransferBrowserPresentation,
        selected: bool,
    ) -> (&'static str, &'static str, String, bool, Option<bool>) {
        let tree = browser.view_mode == TransferBrowserViewMode::Tree;
        match self {
            Self::NewFile => (
                "new-file",
                "icons/fe/new-file.svg",
                t!("fileExplorer.newFile").into(),
                true,
                None,
            ),
            Self::NewFolder => (
                "new-folder",
                "icons/fe/new-folder.svg",
                t!("fileExplorer.newFolder").into(),
                true,
                None,
            ),
            Self::Upload => (
                "upload",
                "icons/fe/upload.svg",
                format_label_with_shortcut(&t!("fileExplorer.upload"), &browser.upload_shortcut),
                true,
                None,
            ),
            Self::Download => (
                "download-selected",
                "icons/fe/download.svg",
                format_label_with_shortcut(
                    &t!("fileExplorer.downloadSelected"),
                    &browser.download_shortcut,
                ),
                selected,
                None,
            ),
            Self::Delete => (
                "delete-selected",
                "icons/fe/delete.svg",
                t!("fileExplorer.delete").into(),
                selected,
                None,
            ),
            Self::GoUp => (
                "go-up",
                "icons/fe/up.svg",
                t!("fileExplorer.goUp").into(),
                true,
                None,
            ),
            Self::Refresh => (
                "refresh",
                "icons/fe/refresh.svg",
                t!("fileExplorer.refresh").into(),
                true,
                None,
            ),
            Self::Reveal => (
                "reveal-tree-path",
                "icons/fe/locate.svg",
                t!("fileExplorer.revealCurrentPath").into(),
                true,
                None,
            ),
            Self::View => (
                "toggle-view-mode",
                if tree {
                    "icons/view-list.svg"
                } else {
                    "icons/view-tree.svg"
                },
                t!(if tree {
                    "fileExplorer.switchToListView"
                } else {
                    "fileExplorer.switchToTreeView"
                })
                .into(),
                true,
                None,
            ),
            Self::Search => (
                "expand-search",
                "icons/fe/search.svg",
                t!("fileExplorer.search").into(),
                true,
                Some(browser.search_expanded || !browser.search.is_empty()),
            ),
            Self::HiddenFiles => (
                "toggle-hidden-files",
                "icons/eye.svg",
                t!(if browser.show_hidden_files {
                    "fileExplorer.hideHiddenFiles"
                } else {
                    "fileExplorer.showHiddenFiles"
                })
                .into(),
                true,
                Some(browser.show_hidden_files),
            ),
        }
    }
}

fn capacity(width: f32) -> usize {
    // 8px horizontal padding, 28px reserved for More; each button is 26px + 2px gap.
    ((width - 36.).max(0.) / 28.).floor() as usize
}

pub(super) fn toolbar(
    panel: &TransferPanel,
    selected: bool,
    cx: &mut Context<TransferPanel>,
) -> impl IntoElement {
    let snapshot = panel.snapshot().expect("browser snapshot");
    let browser = &snapshot.browser;
    let palette = snapshot.chrome.palette;
    let tree = browser.view_mode == TransferBrowserViewMode::Tree;
    let applicable: Vec<_> = ActionSurface::FileBrowserToolbar
        .catalog()
        .iter()
        .copied()
        .filter(|id| {
            Action::from_id(id).is_some_and(|action| action.applicable(browser.local_backend, tree))
        })
        .collect();
    let (pinned, overflow) = browser
        .toolbar_layout
        .toolbar(&applicable, capacity(snapshot.chrome.panel_width));
    let mut bar = div()
        .size_full()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(2.));
    for id in pinned {
        let action = Action::from_id(id).expect("catalog action");
        let (suffix, icon, label, enabled, active) = action.presentation(browser, selected);
        let button_id = format!("transfer-browser-{suffix}");
        if action == Action::Upload {
            bar = bar.child(compact_transfer_upload_menu_button(palette, label, cx));
            continue;
        }
        let target = browser.toolbar_target.clone();
        let click = cx.listener(move |panel, _, window, cx| {
            panel.with_app(cx, |app, cx| {
                app.run_file_toolbar_action(action, &target, window, cx);
            })
        });
        bar = if let Some(active) = active {
            bar.child(compact_transfer_toolbar_button_active(
                palette, button_id, icon, label, active, click,
            ))
        } else if enabled {
            bar.child(compact_transfer_toolbar_button(
                palette, button_id, icon, label, click,
            ))
        } else {
            bar.child(compact_transfer_toolbar_button_enabled(
                palette, button_id, icon, label, enabled, click,
            ))
        };
    }
    let overflow: Vec<_> = overflow.into_iter().filter_map(Action::from_id).collect();
    let owner = cx.weak_entity();
    bar.child(div().flex_1()).child(
        div()
            .size(px(26.))
            .flex_none()
            .debug_selector(|| "transfer-browser-more".into())
            .child(
                NyaDropdownMenu::new("transfer-browser-more")
                    .icon("icons/conn/more.svg")
                    .icon_size(px(16.))
                    .tooltip(t!("common.more"))
                    .items_dynamic(move |_, cx| {
                        owner
                            .update(cx, |panel, cx| overflow_items(panel, &overflow, cx))
                            .unwrap_or_default()
                    }),
            ),
    )
}

fn upload_items(panel: &TransferPanel, cx: &mut Context<TransferPanel>) -> Vec<NyaMenuItem> {
    let Some(snapshot) = panel.snapshot() else {
        return Vec::new();
    };
    if snapshot.browser.local_backend {
        return Vec::new();
    }
    let target = snapshot.browser.toolbar_target.clone();
    [
        ("fileExplorer.upload", TransferPathPromptKind::UploadFile),
        (
            "fileExplorer.uploadFolder",
            TransferPathPromptKind::UploadDirectory,
        ),
        (
            "fileExplorer.uploadFolderContents",
            TransferPathPromptKind::UploadDirectoryContents,
        ),
    ]
    .into_iter()
    .map(|(key, kind)| {
        let target = target.clone();
        NyaMenuItem::action(t!(key))
            .icon("icons/fe/upload.svg")
            .on_click(cx.listener(move |panel, _, _, cx| {
                panel.with_app(cx, |app, cx| {
                    if app.file_toolbar_target_is_current(&target) {
                        app.prompt_transfer_browser_upload_path(kind, cx);
                    }
                });
            }))
    })
    .collect()
}

fn overflow_items(
    panel: &TransferPanel,
    overflow: &[Action],
    cx: &mut Context<TransferPanel>,
) -> Vec<NyaMenuItem> {
    let Some(snapshot) = panel.snapshot() else {
        return Vec::new();
    };
    let browser = &snapshot.browser;
    let tree = browser.view_mode == TransferBrowserViewMode::Tree;
    let selected = if tree {
        browser
            .tree
            .rows
            .iter()
            .any(|row| !row.root && browser.tree.selected.contains(&row.key))
    } else {
        browser.visible_entries.iter().any(|entry| {
            if browser.selected_remote_paths.is_empty() {
                browser.selected_remote_path.as_deref() == Some(entry.identity_key().as_str())
            } else {
                browser
                    .selected_remote_paths
                    .contains(&entry.identity_key())
            }
        })
    };
    let mut items = Vec::new();
    for &action in overflow {
        if !action.applicable(browser.local_backend, tree) {
            continue;
        }
        let (_, icon, label, enabled, active) = action.presentation(browser, selected);
        if action == Action::Upload {
            items.push(NyaMenuItem::submenu(label, upload_items(panel, cx)).icon(icon));
        } else {
            let target = browser.toolbar_target.clone();
            items.push(
                NyaMenuItem::action(label)
                    .icon(icon)
                    .disabled(!enabled)
                    .checked(active.unwrap_or(false))
                    .on_click(cx.listener(move |panel, _, window, cx| {
                        panel.with_app(cx, |app, cx| {
                            app.run_file_toolbar_action(action, &target, window, cx)
                        })
                    })),
            );
        }
    }
    if !items.is_empty() {
        items.push(NyaMenuItem::separator());
    }
    items.push(
        NyaMenuItem::action(t!("settings.customizeActions"))
            .icon("icons/settings.svg")
            .on_click(cx.listener(|panel, _, _, cx| {
                panel.with_app(cx, |app, cx| {
                    app.open_action_layout_settings(ActionSurface::FileBrowserToolbar, cx)
                })
            })),
    );
    items
}

impl NyaTermApp {
    pub(in crate::features) fn transfer_browser_header_search_active(
        &self,
        cx: &gpui::App,
    ) -> bool {
        let Some(snapshot) = self.transfer_panel.read(cx).snapshot() else {
            return false;
        };
        let browser = &snapshot.browser;
        browser
            .toolbar_layout
            .header_ordered(ActionSurface::FileBrowserToolbar.catalog())
            .contains(&"search")
            && (browser.search_expanded || !browser.search.is_empty())
            && browser.search_field.is_some()
    }

    pub(in crate::features) fn transfer_browser_header_actions(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let panel = self.transfer_panel.clone();
        let panel_snapshot = panel.read(cx).snapshot()?;
        let browser = &panel_snapshot.browser;
        let chrome = panel_snapshot.chrome;
        let tree = browser.view_mode == TransferBrowserViewMode::Tree;
        let applicable: Vec<_> = ActionSurface::FileBrowserToolbar
            .catalog()
            .iter()
            .copied()
            .filter(|id| {
                Action::from_id(id)
                    .is_some_and(|action| action.applicable(browser.local_backend, tree))
            })
            .collect();
        let (pinned, overflow_ids) = browser.toolbar_layout.header_toolbar(
            &applicable,
            transfer_header_capacity(chrome.panel_width, chrome.metrics),
        );
        let search_in_header = browser
            .toolbar_layout
            .header_ordered(ActionSurface::FileBrowserToolbar.catalog())
            .contains(&"search");
        let show_header_search = search_in_header
            && (browser.search_expanded || !browser.search.is_empty())
            && browser.search_field.is_some();
        let mut header_search_input = show_header_search.then(|| {
            let field = browser
                .search_field
                .clone()
                .expect("header search is shown only with an input field");
            let close = div()
                .id(SharedString::from("transfer-browser-header-clear-search"))
                .size(px(20.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(chrome.palette.text_muted))
                .cursor_pointer()
                .hover(|this| {
                    this.bg(rgb(chrome.palette.surface_elevated))
                        .text_color(rgb(chrome.palette.text))
                })
                .child(
                    svg()
                        .size(px(13.))
                        .path("icons/window/close.svg")
                        .text_color(rgb(chrome.palette.text_muted)),
                )
                .on_click(cx.listener(|panel, _, window, cx| {
                    cx.stop_propagation();
                    panel.clear_or_close_transfer_browser_search(window, cx);
                }));
            let input = NyaSearchInput::new("transfer-browser-header-search", &field)
                .metrics(chrome.metrics)
                .compact()
                .bare()
                .trailing(close)
                .on_key_down(cx.listener(|panel, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        panel.clear_or_close_transfer_browser_search(window, cx);
                    }
                }));
            div()
                .id(SharedString::from("transfer-browser-header-search-field"))
                .size_full()
                .min_w_0()
                .flex()
                .items_center()
                .child(input)
                .into_any_element()
        });
        if show_header_search {
            return header_search_input.map(|input| {
                div()
                    .id(SharedString::from("transfer-browser-header-search-overlay"))
                    .absolute()
                    .top(px(3.))
                    .bottom(px(3.))
                    .left(px(8.))
                    .right(px(8.))
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(chrome.palette.primary))
                    .bg(rgb(chrome.palette.surface))
                    .shadow_lg()
                    .occlude()
                    .flex()
                    .items_center()
                    .child(input)
                    .into_any_element()
            });
        }
        let overflow: Vec<_> = overflow_ids
            .into_iter()
            .filter_map(Action::from_id)
            .filter(|action| !(show_header_search && *action == Action::Search))
            .collect();
        if pinned.is_empty() && overflow.is_empty() && header_search_input.is_none() {
            return None;
        }
        let palette = chrome.palette;
        let mut bar = div().flex().items_center().gap_1().flex_none();
        let target = browser.toolbar_target.clone();
        for id in pinned {
            let action = Action::from_id(id).expect("catalog action");
            if action == Action::Search && show_header_search {
                if let Some(input) = header_search_input.take() {
                    bar = bar.child(input);
                }
                continue;
            }
            let selected = if tree {
                browser
                    .tree
                    .rows
                    .iter()
                    .any(|row| !row.root && browser.tree.selected.contains(&row.key))
            } else if browser.selected_remote_paths.is_empty() {
                browser.selected_remote_path.is_some()
            } else {
                !browser.selected_remote_paths.is_empty()
            };
            let (_, icon, label, enabled, active) = action.presentation(browser, selected);
            if action == Action::Upload {
                let owner = panel.downgrade();
                bar = bar.child(
                    NyaDropdownMenu::new("transfer-browser-header-upload")
                        .icon(icon)
                        .icon_size(px(16.))
                        .tooltip(label)
                        .items_dynamic(move |_, cx| {
                            owner
                                .update(cx, |panel, cx| upload_items(panel, cx))
                                .unwrap_or_default()
                        }),
                );
                continue;
            }
            let action_target = target.clone();
            let click = cx.listener(move |app, _, window, cx| {
                app.run_file_toolbar_action(action, &action_target, window, cx);
            });
            bar = bar.child(
                nyaterm_ui::presentation::panel_header_icon_button_with_metrics(
                    palette,
                    format!("transfer-browser-header-{}", action_id_suffix(action)),
                    icon,
                    label,
                    active.filter(|active| *active).map(|_| palette.primary),
                    enabled,
                    chrome.metrics,
                    click,
                ),
            );
        }
        if let Some(input) = header_search_input {
            bar = bar.child(input);
        }
        if !overflow.is_empty() {
            let owner = panel.downgrade();
            bar = bar.child(
                NyaDropdownMenu::new("transfer-browser-header-more")
                    .icon("icons/conn/more.svg")
                    .icon_size(px(16.))
                    .tooltip(t!("common.more"))
                    .items_dynamic(move |_, cx| {
                        owner
                            .update(cx, |panel, cx| overflow_items(panel, &overflow, cx))
                            .unwrap_or_default()
                    }),
            );
        }
        Some(bar.into_any_element())
    }

    pub(in crate::features::pages::transfers) fn file_toolbar_target_is_current(
        &self,
        target: &ToolbarTarget,
    ) -> bool {
        let browser = self.transfer.browser_view();
        target.view_mode == self.settings.summary().ui_file_explorer_view_mode
            && (target.view_mode != TransferBrowserViewMode::Tree
                || target.session.as_deref().is_some_and(|session| {
                    self.transfer
                        .tree_selection_matches(session, &target.tree_selection)
                }))
            && target.session.as_deref() == self.session.active_id()
            && &target.path == browser.path
            && &target.raw_path == browser.raw_path_token
            && &target.selected == browser.selected_remote_path
            && &target.selection == browser.selected_remote_paths
    }
    fn run_file_toolbar_action(
        &mut self,
        action: Action,
        target: &ToolbarTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.file_toolbar_target_is_current(target) {
            return;
        }
        match action {
            Action::NewFile => self.open_transfer_new_file_dialog(window, cx),
            Action::NewFolder => self.open_transfer_new_folder_dialog(window, cx),
            Action::Download => self.start_selected_sftp_download_jobs(window, cx),
            Action::Delete => self.open_selected_transfer_delete_dialog(window, cx),
            Action::GoUp => self.open_transfer_parent_directory(window, cx),
            Action::Refresh => self.refresh_transfer_browser(window, cx),
            Action::Reveal => self.reveal_transfer_tree_current_path(cx),
            Action::View => self.toggle_transfer_browser_view_mode(cx),
            Action::Search => self.focus_transfer_browser_search(None, window, cx),
            Action::HiddenFiles => self.toggle_transfer_browser_hidden_files(cx),
            Action::Upload => {} // Upload is always a submenu.
        }
    }
}

fn transfer_header_capacity(width: f32, metrics: nyaterm_ui::sizing::UiMetrics) -> usize {
    let slot = metrics.panel_action_size() + 4.;
    ((width - 124.).max(0.) / slot).floor().min(4.) as usize
}

fn action_id_suffix(action: Action) -> &'static str {
    match action {
        Action::NewFile => "new-file",
        Action::NewFolder => "new-folder",
        Action::Upload => "upload",
        Action::Download => "download-selected",
        Action::Delete => "delete-selected",
        Action::GoUp => "go-up",
        Action::Refresh => "refresh",
        Action::Reveal => "reveal-tree-path",
        Action::View => "toggle-view-mode",
        Action::Search => "expand-search",
        Action::HiddenFiles => "toggle-hidden-files",
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, capacity};
    use nyaterm_core::models::settings::action_layout::{ActionLayout, ActionSurface};
    #[test]
    fn action_layout_overflow_rejects_changed_session_directory_or_selection() {
        use crate::features::test_support::app_with_visible_local_session;
        let mut cx = gpui::TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let root = nyaterm_core::test_support::TestTempDir::new("nyaterm-toolbar-target");
        let app = app_with_visible_local_session(&mut cx, root.path(), "local");
        app.update(&mut cx, |app, cx| {
            app.flush_transfer_panel_snapshot(cx);
            let target = app
                .transfer_panel
                .read(cx)
                .snapshot()
                .unwrap()
                .browser
                .toolbar_target
                .as_ref()
                .clone();
            assert!(app.file_toolbar_target_is_current(&target));
            let mut stale = target.clone();
            stale.session = Some("other".into());
            assert!(!app.file_toolbar_target_is_current(&stale));
            let mut stale = target.clone();
            stale.path.push_str("/other");
            assert!(!app.file_toolbar_target_is_current(&stale));
            let mut stale = target.clone();
            stale.raw_path = Some("other-raw-path".into());
            assert!(!app.file_toolbar_target_is_current(&stale));
            let mut stale = target;
            stale.selection.insert("other-file".into());
            assert!(!app.file_toolbar_target_is_current(&stale));
        });
    }

    #[test]
    fn action_layout_overflow_keeps_upload_choices_and_selection_disabled_state() {
        use crate::features::test_support::app_with_visible_ssh_session;
        let mut cx = gpui::TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let root = nyaterm_core::test_support::TestTempDir::new("nyaterm-toolbar-overflow");
        let app = app_with_visible_ssh_session(&mut cx, root.path(), "remote");
        app.update(&mut cx, |app, cx| app.flush_transfer_panel_snapshot(cx));
        let panel = app.read_with(&cx, |app, _| app.transfer_panel.clone());
        panel.update(&mut cx, |panel, cx| {
            let items = super::overflow_items(
                panel,
                &[
                    Action::Upload,
                    Action::Download,
                    Action::Delete,
                    Action::HiddenFiles,
                ],
                cx,
            );
            let upload = items[0].children().expect("upload remains a submenu");
            assert_eq!(upload.len(), 3);
            assert_eq!(
                upload[2].test_label(),
                rust_i18n::t!("fileExplorer.uploadFolderContents")
            );
            assert!(items[1].test_presentation().3, "download needs a selection");
            assert!(items[2].test_presentation().3, "delete needs a selection");
            assert_eq!(
                items[3].test_checked(),
                panel.snapshot().unwrap().browser.show_hidden_files
            );
            assert_eq!(
                items.last().unwrap().test_label(),
                rust_i18n::t!("settings.customizeActions")
            );
        });
        app.update(&mut cx, |app, cx| {
            let entry = crate::features::pages::transfers::tests_support::browser_entry(0);
            app.transfer
                .replace_browser_entries_for_test(vec![entry.clone()]);
            app.transfer.replace_browser_selection(
                std::collections::HashSet::from([entry.identity_key()]),
                Some(entry.identity_key()),
            );
            app.flush_transfer_panel_snapshot(cx);
        });
        panel.update(&mut cx, |panel, cx| {
            let items = super::overflow_items(panel, &[Action::Download, Action::Delete], cx);
            assert!(items[..2].iter().all(|item| !item.test_presentation().3));
        });
    }

    #[test]
    fn narrow_toolbar_preserves_more_and_overflow_matches_backend_and_view() {
        assert_eq!(capacity(20.), 0);
        assert_eq!(capacity(120.), 3);
        for (local, tree) in [(false, false), (true, false), (false, true), (true, true)] {
            let catalog: Vec<_> = ActionSurface::FileBrowserToolbar
                .catalog()
                .iter()
                .copied()
                .filter(|id| Action::from_id(id).unwrap().applicable(local, tree))
                .collect();
            let (pinned, overflow) = ActionLayout::default().toolbar(&catalog, capacity(160.));
            assert_eq!(pinned.len(), 4);
            assert_eq!(pinned.len() + overflow.len(), catalog.len());
            assert_eq!(catalog.contains(&"upload"), !local);
            assert_eq!(catalog.contains(&"search"), !tree);
            assert_eq!(catalog.contains(&"reveal"), tree);
        }
    }
}
