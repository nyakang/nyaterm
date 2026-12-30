use super::actions::{BrowserAction, BrowserPath, BrowserViewHost, middle_click_path};
use super::models::{InlineRename, RowDragDecorator, TransferTreePresentation, TransferTreeRow};
use gpui::{
    AnyElement, App, Bounds, BoxShadow, Context, IntoElement, KeyDownEvent, MouseButton, Pixels,
    Point, SharedString, UniformListDecoration, Window, div, prelude::*, px, rgb, svg,
};
use nyaterm_files::file_browser::{FileBrowserBackendKind, file_browser_parent};
use nyaterm_files::sftp::{SftpFileEntry, SftpFileType};
use nyaterm_i18n::t;
use nyaterm_ui::icons::transfer_entry_icon;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaHoverCard, ThemePalette};
use std::ops::Range;

pub struct TreeRowPresentation {
    pub row: TransferTreeRow,
    pub palette: ThemePalette,
    pub is_selected: bool,
    pub is_focused: bool,
    pub is_terminal_cwd: bool,
    pub cut: bool,
    pub rename: Option<InlineRename>,
    pub drag: Option<RowDragDecorator>,
}

pub fn transfer_tree_row<H: BrowserViewHost>(
    presentation: TreeRowPresentation,
    cx: &mut Context<H>,
) -> AnyElement {
    let TreeRowPresentation {
        row,
        palette,
        is_selected,
        is_focused,
        is_terminal_cwd,
        cut,
        rename,
        drag,
    } = presentation;
    let id = row.key.clone();
    let expand_id = row.key.clone();
    let context_id = row.key.clone();
    let context_is_root = row.root;
    let is_symlink = row
        .entry
        .as_ref()
        .is_some_and(|entry| entry.file_type == SftpFileType::Symlink);
    let hover_details = row.entry.as_ref().map(transfer_tree_hover_details);
    let is_renaming = rename.is_some();
    let rename_input = rename.and_then(|rename| rename.input);
    let row_group = SharedString::from(format!("transfer-tree-row:{}", row.key));
    let content = div()
        .opacity(if cut { 0.5 } else { 1.0 })
        .id(row_group.clone())
        .group(row_group.clone())
        .debug_selector({
            let key = row.key.clone();
            move || format!("transfer-tree-row:{key}")
        })
        .h(px(24.))
        .w_full()
        .min_w_0()
        .flex()
        .items_center()
        .gap_1()
        .pl(px((row.depth.min(8) * 12) as f32))
        .pr_1()
        .rounded_md()
        .border_l_2()
        .border_color(if is_terminal_cwd || is_focused {
            rgb(palette.primary)
        } else {
            gpui::rgba(0)
        })
        .bg(if is_selected {
            gpui::rgba((palette.primary << 8) | 0x30)
        } else if is_focused || is_terminal_cwd {
            gpui::rgba((palette.primary << 8) | 0x16)
        } else {
            gpui::rgba(0)
        })
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .text_color(if is_selected {
            rgb(palette.primary)
        } else {
            rgb(palette.text)
        })
        .cursor_default()
        .hover(|this| {
            this.bg(if is_selected {
                gpui::rgba((palette.primary << 8) | 0x38)
            } else {
                rgb(palette.surface_elevated).blend(rgb(palette.text).alpha(0.045))
            })
            // Keep hover neutral; the primary accent denotes selection and focus.
            .shadow(vec![
                BoxShadow::new(px(0.), px(0.), rgb(palette.text).alpha(0.08).into())
                    .spread_radius(px(1.)),
                BoxShadow::new(
                    px(0.),
                    px(2.),
                    gpui::rgba(palette.shadow).opacity(0.8).into(),
                )
                .blur_radius(px(8.)),
            ])
        })
        .when_some(drag, |this, decorate| decorate(this))
        .on_mouse_down(
            MouseButton::Middle,
            middle_click_path(
                (!is_renaming).then_some(BrowserPath::Entry(row.path.display_path)),
                cx,
            ),
        )
        .on_click(
            cx.listener(move |panel, event: &gpui::ClickEvent, window, cx| {
                cx.stop_propagation();
                panel.dispatch_browser(
                    BrowserAction::TreeClick { key: &id, event },
                    Some(window),
                    cx,
                );
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |panel, _, window, cx| {
                cx.stop_propagation();
                panel.dispatch_browser(
                    BrowserAction::TreeContext {
                        key: &context_id,
                        root: context_is_root,
                    },
                    Some(window),
                    cx,
                );
            }),
        )
        .child(
            div()
                .w(px(24.))
                .h(px(24.))
                .flex_none()
                .when(row.expandable, |this| {
                    this.child(
                        NyaButton::new(SharedString::from(format!("tree-expand:{}", row.key)), "")
                            .icon(if row.expanded {
                                "icons/chevron-down.svg"
                            } else {
                                "icons/menu/chevron-right.svg"
                            })
                            .small()
                            .compact()
                            .variant(NyaButtonVariant::Ghost)
                            .loading(row.loading)
                            .tooltip(if row.expanded {
                                t!("fileExplorer.collapseFolder")
                            } else {
                                t!("fileExplorer.expandFolder")
                            })
                            .on_click(cx.listener(move |panel, _, window, cx| {
                                cx.stop_propagation();
                                panel.dispatch_browser(
                                    BrowserAction::TreeExpand { key: &expand_id },
                                    Some(window),
                                    cx,
                                );
                            })),
                    )
                }),
        )
        .child(
            div()
                .size(px(20.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .group_hover(row_group, |this| {
                    this.bg(rgb(palette.text).alpha(0.08)).shadow(vec![
                        BoxShadow::new(
                            px(0.),
                            px(1.),
                            gpui::rgba(palette.shadow).opacity(0.45).into(),
                        )
                        .blur_radius(px(2.)),
                    ])
                })
                .child(transfer_entry_icon(
                    palette,
                    &row.label,
                    row.directory,
                    is_symlink,
                    is_selected,
                )),
        )
        .when(is_renaming, |this| {
            this.child(
                div()
                    .h(px(24.))
                    .min_w(px(80.))
                    .flex_1()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_key_down(cx.listener(|panel, event: &KeyDownEvent, window, cx| {
                        panel.dispatch_browser(BrowserAction::RenameKey(event), Some(window), cx);
                    }))
                    .children(rename_input),
            )
        })
        .when(!is_renaming, |this| {
            let label = div()
                .min_w_0()
                .flex_1()
                .overflow_hidden()
                .text_ellipsis()
                .child(row.label);
            // Action buttons and status markers keep their own
            // tooltips instead of also opening file details.
            let label = if let Some(details) = hover_details {
                NyaHoverCard::new(
                    format!("transfer-tree-entry-detail-{}", row.key),
                    label,
                    transfer_tree_hover_card(&details, palette),
                )
                .at_pointer()
                .flexible_trigger()
                .open_delay(std::time::Duration::from_millis(800))
                .close_delay(std::time::Duration::from_millis(250))
                .into_any_element()
            } else {
                label.into_any_element()
            };
            this.child(label)
        })
        .when(is_terminal_cwd, |this| {
            this.child(
                div()
                    .id(SharedString::from(format!("tree-terminal-cwd:{}", row.key)))
                    .debug_selector({
                        let key = row.key.clone();
                        move || format!("tree-terminal-cwd:{key}")
                    })
                    .flex_none()
                    .flex()
                    .items_center()
                    .px_1()
                    .text_color(rgb(palette.primary))
                    .child(svg().path("icons/conn/terminal.svg").size(px(14.)))
                    .tooltip(|window, cx| {
                        nyaterm_ui::NyaTooltip::new(
                            t!("fileExplorer.currentTerminalDirectory").to_string(),
                        )
                        .build(window, cx)
                    }),
            )
        })
        .when_some(row.error, |this, error| {
            this.child(
                div()
                    .id(SharedString::from(format!("tree-error:{}", row.key)))
                    .flex_none()
                    .text_color(rgb(palette.text_muted))
                    .child("!")
                    .tooltip(move |window, cx| {
                        nyaterm_ui::NyaTooltip::new(error.clone()).build(window, cx)
                    }),
            )
        });
    div()
        .h(px(28.))
        .w_full()
        .px(px(4.))
        .py(px(2.))
        .child(content)
        .into_any_element()
}

pub struct TreePositionHint {
    pub tree: TransferTreePresentation,
    pub local_backend: bool,
    pub palette: ThemePalette,
}

impl UniformListDecoration for TreePositionHint {
    fn compute(
        &self,
        visible_range: Range<usize>,
        bounds: Bounds<Pixels>,
        scroll_offset: Point<Pixels>,
        _item_height: Pixels,
        _item_count: usize,
        _window: &mut Window,
        _cx: &mut App,
    ) -> AnyElement {
        let Some(row) = self
            .tree
            .rows
            .get(visible_range.start)
            .filter(|_| visible_range.start > 0)
        else {
            return div().into_any_element();
        };
        let path = if row.directory {
            row.path.display_path.clone()
        } else {
            file_browser_parent(
                if self.local_backend {
                    FileBrowserBackendKind::Local
                } else {
                    FileBrowserBackendKind::Remote
                },
                &row.path.display_path,
            )
        };
        // Decorations use content coordinates; cancel the offset to pin this to the viewport.
        div()
            .relative()
            .size_full()
            .child(
                div()
                    .id("transfer-tree-position")
                    .debug_selector(|| "transfer-tree-position".to_string())
                    .absolute()
                    .left(-scroll_offset.x + px(8.))
                    .top(-scroll_offset.y + bounds.size.height - px(26.))
                    .h(px(20.))
                    .max_w((bounds.size.width - px(24.)).max(px(0.)))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded_sm()
                    .border_1()
                    .border_color(rgb(self.palette.border))
                    .bg(rgb(self.palette.surface))
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(self.palette.text_muted))
                    .child(
                        svg()
                            .path("icons/conn/folder.svg")
                            .size(px(12.))
                            .flex_none(),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .child(path),
                    ),
            )
            .into_any_element()
    }
}

#[derive(Clone)]
struct TransferTreeHoverDetails {
    name: String,
    kind: String,
    metadata: Vec<(String, String)>,
}

fn transfer_tree_hover_card(
    details: &TransferTreeHoverDetails,
    palette: ThemePalette,
) -> AnyElement {
    div()
        .id("transfer-tree-details")
        .debug_selector(|| "transfer-tree-details".to_string())
        .w(px(208.))
        .py_1()
        .flex()
        .flex_col()
        .gap_2()
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .text_color(rgb(palette.text))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .w_full()
                        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                        .font_weight(nyaterm_ui::typography::UI_WEIGHT_HEADING)
                        .child(details.name.clone()),
                )
                .child(
                    div().flex().child(
                        div()
                            .px_1()
                            .rounded_sm()
                            .bg(rgb(palette.hover))
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(details.kind.clone()),
                    ),
                ),
        )
        .when(!details.metadata.is_empty(), |this| {
            this.child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(rgb(palette.border))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children(details.metadata.iter().map(|(label, value)| {
                        div()
                            .flex()
                            .items_start()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(72.))
                                    .flex_none()
                                    .text_color(rgb(palette.text_muted))
                                    .child(label.clone()),
                            )
                            .child(div().min_w_0().flex_1().child(value.clone()))
                    })),
            )
        })
        .into_any_element()
}

fn transfer_tree_hover_details(entry: &SftpFileEntry) -> TransferTreeHoverDetails {
    let kind = match entry.file_type {
        SftpFileType::File => t!("fileExplorer.typeFile"),
        SftpFileType::Directory => t!("fileExplorer.typeDirectory"),
        SftpFileType::Symlink if entry.symlink_target_is_directory => {
            t!("fileExplorer.typeDirectorySymlink")
        }
        SftpFileType::Symlink => t!("fileExplorer.typeSymlink"),
        SftpFileType::Other => t!("fileExplorer.typeOther"),
    };
    let mut metadata = Vec::new();
    if let Some(size) = entry.size.filter(|_| !entry.is_directory()) {
        metadata.push((
            t!("fileExplorer.size").to_string(),
            nyaterm_ui::presentation::format_file_size(Some(size)),
        ));
    }
    if let Some(mode) = entry.permissions {
        metadata.push((
            t!("fileExplorer.permissions").to_string(),
            crate::formatting::format_permissions_octal(mode),
        ));
    }
    if !entry.owner.is_empty() || !entry.group.is_empty() {
        metadata.push((
            t!("fileExplorer.ownership").to_string(),
            format!("{}: {}", entry.owner, entry.group),
        ));
    }
    if entry.modified_at.is_some() {
        metadata.push((
            t!("fileExplorer.mtime").to_string(),
            crate::formatting::format_sftp_modified(entry.modified_at),
        ));
    }
    TransferTreeHoverDetails {
        name: entry.name.clone(),
        kind: kind.to_string(),
        metadata,
    }
}

#[cfg(test)]
mod tests {

    use super::transfer_tree_hover_details;
    use nyaterm_files::sftp::{SftpFileEntry, SftpFileType};

    #[test]
    fn hover_details_omit_unknown_metadata_and_directory_sizes() {
        let entry = SftpFileEntry {
            mtp_object: None,
            name: "folder".into(),
            path: "/folder".into(),
            file_type: SftpFileType::Directory,
            size: Some(4096),
            permissions: None,
            owner: String::new(),
            group: String::new(),
            modified_at: None,
            raw_path_token: None,
            symlink_target_is_directory: false,
        };
        let details = transfer_tree_hover_details(&entry);
        assert_eq!(details.name, "folder");
        assert!(!details.kind.is_empty());
        assert!(details.metadata.is_empty());
    }

    #[test]
    fn hover_details_use_only_cached_entry_metadata() {
        let entry = SftpFileEntry {
            mtp_object: None,
            name: "report.txt".into(),
            path: "/report.txt".into(),
            file_type: SftpFileType::File,
            size: Some(1536),
            permissions: Some(0o100640),
            owner: "alice".into(),
            group: "staff".into(),
            modified_at: Some(1_700_000_000),
            raw_path_token: None,
            symlink_target_is_directory: false,
        };
        let details = transfer_tree_hover_details(&entry);
        assert_eq!(details.name, "report.txt");
        assert!(!details.kind.is_empty());
        assert_eq!(details.metadata.len(), 4);
        assert_eq!(details.metadata[0].1, "1.5 KiB");
        assert_eq!(details.metadata[1].1, "0640");
        assert_eq!(details.metadata[2].1, "alice: staff");
        assert!(!details.metadata[3].1.is_empty());
    }
}
