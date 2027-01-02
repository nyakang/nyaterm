use super::actions::{BrowserAction, BrowserViewHost};
use gpui::{Context, IntoElement, SharedString, Window, div, prelude::*, px, rgb, svg};
use nyaterm_core::truncate_preview;
use nyaterm_files::{
    file_browser::navigation::normalize_browser_path as normalized_transfer_browser_path,
    sftp::SftpFileEntry,
};
use nyaterm_i18n::t;
use nyaterm_ui::NyaScrollable;
use nyaterm_ui::file_navigation::PathMetrics as TransferBrowserPathMetrics;
use nyaterm_ui::visual::radius;

use std::path::Path;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferBrowserBreadcrumbSegment {
    pub label: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferBrowserPathMenuKind {
    Overflow {
        segments: Vec<TransferBrowserBreadcrumbSegment>,
    },
    Children {
        path: String,
        branch_child_path: Option<String>,
        request_id: Option<String>,
        status: TransferBrowserChildrenMenuStatus,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferBrowserChildrenMenuStatus {
    Loading,
    Ready(Vec<SftpFileEntry>),
    Error(String),
}

pub fn remote_child_path(parent: &str, child_name: &str) -> String {
    if looks_like_native_path(parent) {
        return Path::new(parent)
            .join(child_name)
            .to_string_lossy()
            .into_owned();
    }
    let trimmed = parent.trim_end_matches('/');
    match trimmed {
        "" if parent.starts_with('/') => format!("/{child_name}"),
        "" | "." => child_name.to_string(),
        parent => format!("{parent}/{child_name}"),
    }
}

fn looks_like_native_path(path: &str) -> bool {
    path.contains('\\')
        || path.as_bytes().get(1) == Some(&b':')
        || (path.starts_with("//") && !path.starts_with("///"))
}

pub fn transfer_browser_breadcrumb_row<H: BrowserViewHost>(
    presentation: TransferBrowserBreadcrumbRowPresentation,
    cx: &mut Context<H>,
) -> impl IntoElement {
    use nyaterm_ui::file_navigation::{Breadcrumb, BreadcrumbMenu, BreadcrumbRow, breadcrumb_row};
    let TransferBrowserBreadcrumbRowPresentation {
        palette,
        display_path,
        expanded_children_path,
        all_segments,
        overflow_label,
        available_width,
        metrics,
    } = presentation;
    let overflow_segments = all_segments.clone();
    div()
        .min_w_0()
        .flex_1()
        .flex()
        .font_family(nyaterm_ui::presentation::gpui_code_font_family())
        .child(breadcrumb_row(
            BreadcrumbRow {
                prefix: "transfer-browser".into(),
                palette,
                display_path,
                segments: all_segments
                    .into_iter()
                    .map(|segment| Breadcrumb {
                        children_tooltip: t!(
                            "fileExplorer.showChildDirectories",
                            path = segment.path
                        )
                        .to_string(),
                        id: segment.path.clone(),
                        key: segment.path,
                        label: segment.label,
                    })
                    .collect(),
                expanded: expanded_children_path,
                overflow_label,
                width: available_width,
                metrics,
            },
            |panel: &mut H, window, cx| {
                panel.dispatch_browser(BrowserAction::EditPath, Some(window), cx)
            },
            |panel, path, window, cx| {
                panel.dispatch_browser(BrowserAction::OpenPath(path), Some(window), cx)
            },
            move |panel, action, event, window, cx| {
                let action = match action {
                    BreadcrumbMenu::Children(path, branch) => {
                        BrowserAction::Children(path, branch, event)
                    }
                    BreadcrumbMenu::Overflow(paths) => BrowserAction::Overflow(
                        overflow_segments
                            .iter()
                            .filter(|s| paths.contains(&s.path))
                            .cloned()
                            .collect(),
                        event,
                    ),
                };
                panel.dispatch_browser(action, Some(window), cx)
            },
            cx,
        ))
}

pub struct TransferBrowserBreadcrumbRowPresentation {
    pub palette: nyaterm_ui::ThemePalette,
    pub display_path: String,
    pub expanded_children_path: Option<String>,
    pub all_segments: Vec<TransferBrowserBreadcrumbSegment>,
    pub overflow_label: String,
    pub available_width: f32,
    pub metrics: TransferBrowserPathMetrics,
}

pub fn transfer_browser_path_menu_label(label: &str) -> String {
    // POSIX names can contain line breaks. Only normalize the presentation;
    // selection and navigation keep the original path.
    label.replace(['\r', '\n'], " ")
}

pub fn transfer_browser_path_menu_width(
    kind: &TransferBrowserPathMenuKind,
    font: &gpui::Font,
    scrollbar_clearance: f32,
    window: &Window,
) -> f32 {
    let padding = f32::from(window.rem_size()) / 4.;
    let measure = |label: &str| {
        let label = transfer_browser_path_menu_label(label);
        let mut run = window.text_style().to_run(label.len());
        run.font = font.clone();
        f32::from(
            window
                .text_system()
                .shape_line(label.into(), window.rem_size() * 0.75, &[run], None)
                .width,
        )
    };
    let content_width = match kind {
        TransferBrowserPathMenuKind::Overflow { segments } => segments
            .iter()
            .map(|segment| measure(&segment.label))
            .fold(0., f32::max),
        TransferBrowserPathMenuKind::Children {
            status,
            branch_child_path,
            ..
        } => match status {
            TransferBrowserChildrenMenuStatus::Loading => {
                measure(&t!("fileExplorer.loadingChildDirectories"))
            }
            TransferBrowserChildrenMenuStatus::Ready(entries) if entries.is_empty() => {
                measure(&t!("fileExplorer.noChildDirectories"))
            }
            TransferBrowserChildrenMenuStatus::Ready(entries) => entries
                .iter()
                .map(|entry| {
                    measure(&entry.name)
                        + if branch_child_path.as_deref() == Some(entry.path.as_str()) {
                            13. + padding * 2.
                        } else {
                            0.
                        }
                })
                .fold(0., f32::max),
            TransferBrowserChildrenMenuStatus::Error(error) => {
                measure(&t!("fileExplorer.childDirectoriesFailed"))
                    .max(measure(&truncate_preview(error, 120)))
                    .max(measure(&t!("common.retry")) + padding * 4.)
            }
        },
    };
    // Content padding, row padding, border, and optional overlay clearance.
    (content_width.ceil() + padding * 6. + 2. + scrollbar_clearance)
        .clamp(160., 360.)
        .min((f32::from(window.viewport_size().width) - 16.).max(0.))
}

pub type PathMenuHandler = std::rc::Rc<dyn Fn(String, &mut Window, &mut gpui::App)>;

pub fn transfer_browser_path_menu_entries(
    palette: nyaterm_ui::ThemePalette,
    segments: Vec<TransferBrowserBreadcrumbSegment>,
    branch_child_path: Option<&str>,
    open: PathMenuHandler,
) -> impl IntoElement {
    let mut list = div().flex().flex_col();
    for segment in segments {
        let is_branch = branch_child_path == Some(segment.path.as_str());
        let open_path = segment.path.clone();
        list = list.child(
            div()
                .id(SharedString::from(format!(
                    "transfer-browser-path-menu-entry-{}",
                    segment.path
                )))
                .debug_selector({
                    let path = segment.path.clone();
                    move || format!("transfer-browser-path-menu-entry-{path}")
                })
                .h(px(28.))
                .flex_none()
                .w_full()
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .rounded(radius::SMALL)
                .text_xs()
                .text_color(rgb(palette.text))
                .cursor_pointer()
                .hover(|this| this.bg(rgb(palette.hover)))
                .on_click({
                    let open = open.clone();
                    move |_, window, cx| {
                        cx.stop_propagation();
                        open(open_path.clone(), window, cx)
                    }
                })
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .child(transfer_browser_path_menu_label(&segment.label)),
                )
                .when(is_branch, |this| {
                    this.child(
                        svg()
                            .size(px(13.))
                            .flex_none()
                            .path("icons/check.svg")
                            .text_color(rgb(palette.link)),
                    )
                }),
        );
    }
    list
}

pub fn transfer_browser_child_directories(
    entries: &[SftpFileEntry],
    show_hidden_files: bool,
) -> Vec<SftpFileEntry> {
    crate::path_navigation::child_directories(entries, show_hidden_files)
        .into_iter()
        .cloned()
        .collect()
}

pub fn build_transfer_browser_breadcrumbs(
    current_path: &str,
    _home_dir: &str,
) -> Vec<TransferBrowserBreadcrumbSegment> {
    let current_path = normalized_transfer_browser_path(current_path);
    if current_path.contains('\\') || current_path.as_bytes().get(1) == Some(&b':') {
        let mut path = std::path::PathBuf::new();
        let mut segments = Vec::new();
        for component in std::path::Path::new(&current_path).components() {
            path.push(component.as_os_str());
            match component {
                std::path::Component::RootDir => {
                    segments.push(TransferBrowserBreadcrumbSegment {
                        label: path.to_string_lossy().into_owned(),
                        path: path.to_string_lossy().into_owned(),
                    });
                }
                std::path::Component::Normal(name) => {
                    segments.push(TransferBrowserBreadcrumbSegment {
                        label: name.to_string_lossy().into_owned(),
                        path: path.to_string_lossy().into_owned(),
                    });
                }
                std::path::Component::Prefix(_) => {}
                std::path::Component::CurDir | std::path::Component::ParentDir => {}
            }
        }
        if segments.is_empty() {
            segments.push(TransferBrowserBreadcrumbSegment {
                label: current_path.clone(),
                path: current_path,
            });
        }
        return segments;
    }
    if current_path == "." || !current_path.starts_with('/') {
        let mut path = String::new();
        return current_path
            .split('/')
            .filter(|part| !part.is_empty())
            .map(|part| {
                path = remote_child_path(&path, part);
                TransferBrowserBreadcrumbSegment {
                    label: part.to_string(),
                    path: path.clone(),
                }
            })
            .collect();
    }

    let root_path = "/";
    let mut segments = vec![TransferBrowserBreadcrumbSegment {
        label: "/".to_string(),
        path: root_path.to_string(),
    }];
    let suffix = current_path
        .strip_prefix(root_path)
        .unwrap_or(current_path.as_str());
    let mut path = root_path.to_string();
    for part in suffix.split('/').filter(|part| !part.is_empty()) {
        path = remote_child_path(&path, part);
        segments.push(TransferBrowserBreadcrumbSegment {
            label: part.to_string(),
            path: path.clone(),
        });
    }
    segments
}

#[cfg(test)]
fn collapse_transfer_browser_breadcrumbs(
    segments: &[TransferBrowserBreadcrumbSegment],
    available_width: f32,
    metrics: TransferBrowserPathMetrics,
) -> (
    Vec<TransferBrowserBreadcrumbSegment>,
    Vec<TransferBrowserBreadcrumbSegment>,
) {
    let labels = segments
        .iter()
        .map(|s| s.label.as_str())
        .collect::<Vec<_>>();
    let (visible, hidden) =
        nyaterm_ui::file_navigation::collapsed_indices(&labels, available_width, metrics);
    (
        visible.into_iter().map(|i| segments[i].clone()).collect(),
        hidden.into_iter().map(|i| segments[i].clone()).collect(),
    )
}

pub fn transfer_browser_path_history_list<H: BrowserViewHost>(
    palette: nyaterm_ui::ThemePalette,
    popup_bg: gpui::Rgba,
    current_browser_path: String,
    home_dir: String,
    paths: Vec<String>,
    metrics: TransferBrowserPathMetrics,
    cx: &mut Context<H>,
) -> impl IntoElement {
    let mut list = div()
        .id(SharedString::from("transfer-browser-path-history-list"))
        .debug_selector(|| "transfer-browser-path-history-list".to_string())
        .mt(px(1.))
        .h(px(metrics.control_height * paths.len().min(5) as f32 + 2.))
        .overflow_y_scrollbar()
        .rounded_b_md()
        .border_1()
        .border_color(rgb(palette.border))
        .bg(popup_bg)
        .shadow_lg()
        .flex()
        .flex_col();

    for path in paths {
        let is_current = path == current_browser_path;
        let display_path = display_transfer_browser_home_path(&path, &home_dir);
        let open_path = path.clone();
        list = list.child(
            div()
                .id(SharedString::from(format!(
                    "transfer-browser-path-history-{path}"
                )))
                .debug_selector({
                    let path = path.clone();
                    move || format!("transfer-browser-path-history-{path}")
                })
                .h(px(metrics.control_height))
                .flex_none()
                .w_full()
                .px_2()
                .flex()
                .items_center()
                .font_family(nyaterm_ui::presentation::gpui_code_font_family())
                .text_size(px(metrics.font_size))
                .line_height(px(metrics.line_height))
                .text_color(if is_current {
                    rgb(palette.link)
                } else {
                    rgb(palette.text)
                })
                .cursor_pointer()
                .hover(|this| this.bg(rgb(palette.hover)))
                .on_click(cx.listener(move |panel, _, window, cx| {
                    panel.dispatch_browser(
                        BrowserAction::History(open_path.clone()),
                        Some(window),
                        cx,
                    )
                }))
                .child(truncate_preview(&display_path, 72)),
        );
    }

    list
}

pub fn display_transfer_browser_home_path(path: &str, home_dir: &str) -> String {
    let path = normalized_transfer_browser_path(path);
    let home_dir = normalized_transfer_browser_path(home_dir);
    if home_dir.is_empty() || home_dir == "." {
        return path;
    }
    if path == home_dir {
        return "~".to_string();
    }
    for separator in ['/', '\\'] {
        let home_prefix = format!("{home_dir}{separator}");
        if let Some(suffix) = path.strip_prefix(&home_prefix) {
            return format!("~{separator}{suffix}");
        }
    }
    path
}

pub struct PathBarProps<'a> {
    pub palette: nyaterm_ui::ThemePalette,
    pub metrics: TransferBrowserPathMetrics,
    pub current_browser_path: String,
    pub home_dir: &'a str,
    pub display_browser_path: String,
    pub panel_width: f32,
    pub transparent_surface: gpui::Rgba,
    pub surface: gpui::Rgba,
    pub path_editing: bool,
    pub path_input: Option<gpui::AnyElement>,
    pub expanded_children_path: Option<String>,
    pub is_current_favorite: bool,
    pub history_paths: Vec<String>,
    pub completion: &'a crate::completion::CompletionPresentation,
    pub completion_scroll: &'a gpui::ScrollHandle,
    pub completion_height: f32,
}

pub fn path_bar<H: BrowserViewHost>(
    props: PathBarProps<'_>,
    cx: &mut Context<H>,
) -> gpui::AnyElement {
    use gpui::{MouseButton, MouseDownEvent, deferred};
    let PathBarProps {
        palette,
        metrics,
        current_browser_path,
        home_dir,
        display_browser_path,
        panel_width,
        transparent_surface,
        surface,
        path_editing,
        path_input,
        expanded_children_path,
        is_current_favorite,
        history_paths,
        completion,
        completion_scroll,
        completion_height,
    } = props;
    let breadcrumbs = build_transfer_browser_breadcrumbs(&current_browser_path, home_dir);
    // Shell padding, gaps, and the edit and favorite buttons.
    let breadcrumb_width = (panel_width - 32. - metrics.control_height * 2.).max(0.);

    div()
        .relative()
        .flex()
        .flex_col()
        .gap_0()
        .min_h(px(metrics.row_height()))
        .flex_none()
        .text_size(px(metrics.font_size))
        .line_height(px(metrics.line_height))
        .border_b_1()
        .border_color(gpui::rgba(palette.divider_border_rgba()))
        .bg(transparent_surface)
        .px_2()
        .py(px(2.))
        .justify_center()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .when(path_editing, |this| {
                    this.child(
                        div()
                            .id(SharedString::from("transfer-browser-path-input"))
                            .h_full()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .font_family(nyaterm_ui::presentation::gpui_code_font_family())
                            .children(path_input),
                    )
                })
                .when(!path_editing, |this| {
                    this.child(transfer_browser_breadcrumb_row(
                        TransferBrowserBreadcrumbRowPresentation {
                            palette,
                            display_path: display_browser_path.clone(),
                            expanded_children_path,
                            all_segments: breadcrumbs.clone(),
                            overflow_label: t!("fileExplorer.breadcrumbOverflow").to_string(),
                            available_width: breadcrumb_width,
                            metrics,
                        },
                        cx,
                    ))
                })
                .when(!path_editing, |row| {
                    row.child(
                        nyaterm_ui::file_navigation::path_icon(
                            palette,
                            "transfer-browser-path-edit",
                            "icons/edit.svg",
                            t!("fileExplorer.editPath"),
                            metrics.control_height,
                            false,
                        )
                        .on_click(cx.listener(|panel, _, window, cx| {
                            cx.stop_propagation();
                            panel.dispatch_browser(BrowserAction::EditPath, Some(window), cx);
                        })),
                    )
                })
                .child(
                    nyaterm_ui::file_navigation::path_icon(
                        palette,
                        "transfer-browser-path-favorite",
                        if is_current_favorite {
                            "icons/fe/star.svg"
                        } else {
                            "icons/fe/star-outline.svg"
                        },
                        t!("fileExplorer.favorites"),
                        metrics.control_height,
                        is_current_favorite,
                    )
                    .ml_1()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|panel, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            panel.dispatch_browser(
                                BrowserAction::Favorites(event),
                                Some(window),
                                cx,
                            );
                        }),
                    ),
                ),
        )
        .when(path_editing, |this| {
            this.child(
                deferred(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        // Include the history popup in the outside-click boundary.
                        .h(px(metrics.row_height()
                            + if completion.visible() {
                                completion_height
                            } else if history_paths.is_empty() {
                                0.
                            } else {
                                metrics.control_height * history_paths.len() as f32 + 3.
                            }))
                        .on_mouse_down_out(cx.listener(|panel, _, window, cx| {
                            panel.dispatch_browser(BrowserAction::CancelPath, Some(window), cx);
                        }))
                        .when(completion.visible(), |shell| {
                            let entity = cx.entity();
                            shell.child(
                                div()
                                    .absolute()
                                    .top(px(metrics.row_height()))
                                    .left_0()
                                    .right_0()
                                    .child(crate::completion::path_candidates(
                                        "transfer-path-completion",
                                        completion,
                                        palette,
                                        completion_scroll,
                                        completion_height,
                                        move |index, expected_path, window, cx| {
                                            entity.update(cx, |panel, cx| {
                                                panel.dispatch_browser(
                                                    BrowserAction::AcceptCandidate(
                                                        index,
                                                        expected_path,
                                                    ),
                                                    Some(window),
                                                    cx,
                                                )
                                            });
                                        },
                                    )),
                            )
                        })
                        .when(!history_paths.is_empty(), |this| {
                            this.child(
                                div()
                                    .absolute()
                                    .top(px(metrics.row_height()))
                                    .left_0()
                                    .right_0()
                                    .occlude()
                                    .child(transfer_browser_path_history_list(
                                        palette,
                                        surface,
                                        current_browser_path,
                                        home_dir.to_string(),
                                        history_paths,
                                        metrics,
                                        cx,
                                    )),
                            )
                        }),
                )
                .with_priority(1),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {

    use super::{
        TransferBrowserPathMetrics, build_transfer_browser_breadcrumbs,
        collapse_transfer_browser_breadcrumbs, transfer_browser_child_directories,
    };
    use nyaterm_files::sftp::{SftpFileEntry, SftpFileType};

    fn entry(name: &str, path: &str, file_type: SftpFileType) -> SftpFileEntry {
        SftpFileEntry {
            mtp_object: None,
            name: name.to_string(),
            path: path.to_string(),
            file_type,
            size: None,
            permissions: None,
            owner: String::new(),
            group: String::new(),
            modified_at: None,
            raw_path_token: None,
            symlink_target_is_directory: false,
        }
    }

    #[test]
    fn breadcrumbs_show_filesystem_root_inside_home() {
        let segments = build_transfer_browser_breadcrumbs("/home/nya/work/src", "/home/nya");
        let labels = segments
            .iter()
            .map(|segment| segment.label.as_str())
            .collect::<Vec<_>>();
        let paths = segments
            .iter()
            .map(|segment| segment.path.as_str())
            .collect::<Vec<_>>();

        assert_eq!(labels, vec!["/", "home", "nya", "work", "src"]);
        assert_eq!(
            paths,
            vec![
                "/",
                "/home",
                "/home/nya",
                "/home/nya/work",
                "/home/nya/work/src"
            ]
        );
    }

    #[test]
    fn breadcrumbs_use_filesystem_root_outside_home() {
        let segments = build_transfer_browser_breadcrumbs("/var/log", "/home/nya");
        let values = segments
            .into_iter()
            .map(|segment| (segment.label, segment.path))
            .collect::<Vec<_>>();

        assert_eq!(
            values,
            vec![
                ("/".to_string(), "/".to_string()),
                ("var".to_string(), "/var".to_string()),
                ("log".to_string(), "/var/log".to_string()),
            ]
        );
    }

    #[test]
    fn long_breadcrumbs_keep_root_and_last_two_segments_visible() {
        let segments = build_transfer_browser_breadcrumbs("/a/b/c/d/e", "");
        let (visible, overflow) = collapse_transfer_browser_breadcrumbs(
            &segments,
            120.,
            TransferBrowserPathMetrics::new(12.),
        );

        assert_eq!(
            visible
                .iter()
                .map(|item| item.label.as_str())
                .collect::<Vec<_>>(),
            vec!["/", "d", "e"]
        );
        assert_eq!(
            overflow
                .iter()
                .map(|item| item.label.as_str())
                .collect::<Vec<_>>(),
            vec!["a", "b", "c"]
        );
    }

    #[test]
    fn narrow_breadcrumbs_keep_current_directory_reachable() {
        let segments = build_transfer_browser_breadcrumbs("/a/b/c/d/e", "");
        let (visible, overflow) = collapse_transfer_browser_breadcrumbs(
            &segments,
            55.,
            TransferBrowserPathMetrics::new(24.),
        );
        assert_eq!(
            visible
                .iter()
                .map(|item| item.label.as_str())
                .collect::<Vec<_>>(),
            vec!["e"]
        );
        assert_eq!(overflow.len(), segments.len() - 1);
    }

    #[test]
    fn wide_breadcrumbs_show_every_segment() {
        let segments = build_transfer_browser_breadcrumbs("/a/b/c", "");
        let (visible, overflow) = collapse_transfer_browser_breadcrumbs(
            &segments,
            400.,
            TransferBrowserPathMetrics::new(24.),
        );
        assert_eq!(visible.len(), segments.len());
        assert!(overflow.is_empty());
    }

    #[test]
    fn larger_ui_fonts_collapse_more_segments_at_the_same_panel_width() {
        let segments = build_transfer_browser_breadcrumbs("/home/nya/work/src", "");
        let (small_visible, small_overflow) = collapse_transfer_browser_breadcrumbs(
            &segments,
            220.,
            TransferBrowserPathMetrics::new(12.),
        );
        assert_eq!(small_visible.len(), segments.len());
        assert!(small_overflow.is_empty());

        for font_size in [16., 18., 20., 24.] {
            let (visible, overflow) = collapse_transfer_browser_breadcrumbs(
                &segments,
                220.,
                TransferBrowserPathMetrics::new(font_size),
            );
            assert!(!overflow.is_empty(), "font size {font_size}");
            assert_eq!(visible.last(), segments.last());
            assert_eq!(visible.len() + overflow.len(), segments.len());
        }
    }

    #[test]
    fn child_directory_menu_filters_files_and_hidden_entries() {
        let entries = vec![
            entry("dir10", "/dir10", SftpFileType::Directory),
            entry("file", "/file", SftpFileType::File),
            entry(".hidden", "/.hidden", SftpFileType::Directory),
            entry("dir2", "/dir2", SftpFileType::Directory),
            entry("..", "/..", SftpFileType::Directory),
        ];

        let visible = transfer_browser_child_directories(&entries, false);
        assert_eq!(
            visible
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            vec!["dir2", "dir10"]
        );

        let with_hidden = transfer_browser_child_directories(&entries, true);
        assert_eq!(
            with_hidden
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            vec![".hidden", "dir2", "dir10"]
        );
    }
}

#[cfg(test)]
mod child_path_tests {
    use super::remote_child_path;

    #[test]
    fn remote_child_path_preserves_filesystem_root() {
        assert_eq!(remote_child_path("/", "var"), "/var");
        assert_eq!(remote_child_path("///", "var"), "/var");
        assert_eq!(remote_child_path("/var/", "log"), "/var/log");
        assert_eq!(remote_child_path(".", "relative"), "relative");
    }
}
