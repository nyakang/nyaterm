use gpui::{AnyElement, ScrollHandle, SharedString, div, prelude::*, px};
pub fn table(
    id: &str,
    width: f32,
    horizontal: &ScrollHandle,
    header: AnyElement,
    list: AnyElement,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(format!("fm-table-scroll-{}", id)))
        .size_full()
        .min_h_0()
        .overflow_x_scroll()
        .track_scroll(horizontal)
        .child(
            div()
                .w(px(width))
                .h_full()
                .flex()
                .flex_col()
                .child(header)
                .child(list),
        )
}

use gpui::{App, ClickEvent, Window, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaButtonVariant, ThemePalette};
pub fn small_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> NyaButton {
    NyaButton::new(id, label)
        .small()
        .variant(NyaButtonVariant::Ghost)
        .on_click(on_click)
}

pub fn icon_button(
    palette: ThemePalette,
    id: impl Into<SharedString>,
    icon: &'static str,
    tooltip: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> NyaButton {
    small_button(id, "", on_click)
        .icon(icon)
        .compact()
        .height(px(24.))
        .text_color(rgb(palette.text_muted))
        .tooltip(tooltip)
}

#[derive(Clone, Copy)]
pub enum NavigationAction {
    History(isize),
    Up,
    Home,
    Refresh,
    CopyPath,
    Swap,
    Search,
    Reconnect,
}
pub struct Navigation {
    pub pane: &'static str,
    pub width: f32,
    pub index: usize,
    pub len: usize,
    pub source_menu: AnyElement,
    pub path: AnyElement,
    pub search: Option<AnyElement>,
    pub privilege: Option<AnyElement>,
    pub disconnected: bool,
    pub waiting: bool,
    pub error: Option<String>,
}
impl Navigation {
    pub fn render(
        self,
        palette: ThemePalette,
        handler: impl Fn(&NavigationAction, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let Self {
            pane,
            width,
            index,
            len,
            source_menu,
            path,
            search,
            privilege,
            disconnected,
            waiting,
            error,
        } = self;
        let handler = std::rc::Rc::new(handler);
        let click = |action| {
            let handler = handler.clone();
            move |_: &ClickEvent, w: &mut Window, cx: &mut App| handler(&action, w, cx)
        };
        let compact_navigation = width < 400.;
        let mut actions = div()
            .debug_selector(move || format!("file-manager-actions-{}", pane))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(2.));
        for (delta, icon, tooltip) in [
            (-1, "icons/fe/arrow-left.svg", t!("fileManager.goBack")),
            (1, "icons/fe/arrow-right.svg", t!("fileManager.goForward")),
        ] {
            actions = actions.child(
                icon_button(
                    palette,
                    format!("fm-history-{}-{delta}", pane),
                    icon,
                    tooltip,
                    click(NavigationAction::History(delta)),
                )
                .disabled(if delta < 0 {
                    index == 0
                } else {
                    index + 1 >= len
                }),
            );
        }
        actions = actions
            .child(icon_button(
                palette,
                format!("fm-up-{}", pane),
                "icons/fe/up.svg",
                t!("fileExplorer.goUp"),
                click(NavigationAction::Up),
            ))
            .child(icon_button(
                palette,
                format!("fm-home-{}", pane),
                "icons/android/home.svg",
                t!("fileManager.goHome"),
                click(NavigationAction::Home),
            ))
            .child(icon_button(
                palette,
                format!("fm-refresh-{}", pane),
                "icons/fe/refresh.svg",
                t!("fileExplorer.refresh"),
                click(NavigationAction::Refresh),
            ))
            .child(icon_button(
                palette,
                format!("fm-copy-path-{}", pane),
                "icons/copy.svg",
                t!("fileExplorer.copyDirPath"),
                click(NavigationAction::CopyPath),
            ))
            .child(
                div()
                    .flex_none()
                    .debug_selector(move || format!("file-manager-swap-{}", pane))
                    .child(icon_button(
                        palette,
                        format!("fm-swap-{}", pane),
                        "icons/swap-horiz.svg",
                        t!("fileManager.swapPanes"),
                        click(NavigationAction::Swap),
                    )),
            );
        actions = actions.child(icon_button(
            palette,
            format!("fm-search-{}", pane),
            "icons/fe/search.svg",
            t!("fileExplorer.search"),
            click(NavigationAction::Search),
        ));
        actions = actions.children(privilege);
        actions = actions.when(compact_navigation, |actions| {
            actions.w_full().min_w_0().flex_wrap().justify_end()
        });
        let toolbar = div()
            .relative()
            .min_w_0()
            .min_h(px(40.))
            .flex_none()
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .py(px(4.))
            .when(compact_navigation, |row| row.flex_wrap())
            .child(
                div()
                    .debug_selector(move || format!("file-manager-source-{}", pane))
                    .min_w_0()
                    .flex_1()
                    .overflow_hidden()
                    .child(source_menu),
            )
            .child(actions)
            .when_some(search, |toolbar, search| toolbar.child(search));
        let mut chrome = div()
            .flex_none()
            .min_w_0()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(path);
        if disconnected {
            chrome = chrome.child(
                div()
                    .h(px(28.))
                    .min_w_0()
                    .flex()
                    .items_center()
                    .px_2()
                    .gap_2()
                    .text_xs()
                    .text_color(rgb(palette.warning))
                    .child(t!("fileManager.disconnected").to_string())
                    .child(small_button(
                        format!("fm-reconnect-{}", pane),
                        t!("fileManager.reconnect").to_string(),
                        click(NavigationAction::Reconnect),
                    )),
            );
        }
        if waiting {
            // A file-only session opens its view before the connection is up.
            // Say so, so an empty pane is not mistaken for an empty directory.
            chrome = chrome.child(
                div()
                    .h(px(28.))
                    .min_w_0()
                    .flex()
                    .items_center()
                    .px_2()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("fileManager.connecting").to_string()),
            );
        }
        if let Some(error) = error {
            chrome = chrome.child(
                div()
                    .px_2()
                    .text_xs()
                    .text_color(rgb(palette.warning))
                    .truncate()
                    .child(error.clone()),
            );
        }
        chrome.into_any_element()
    }
}

use crate::formatting::format_browser_file_size;
// Completion is authoritative: its final summary must win over stale progress.
pub fn queue_progress(
    completed: bool,
    summary: Option<u64>,
    progress: Option<&nyaterm_files::sftp_transfer_types::SftpTransferProgress>,
) -> (String, Option<f32>) {
    if completed {
        let bytes =
            summary.or_else(|| progress.as_ref().map(|progress| progress.bytes_transferred));
        return (
            bytes
                .map(|bytes| format_browser_file_size(Some(bytes)))
                .unwrap_or_default(),
            None,
        );
    }
    let Some(progress) = progress.as_ref() else {
        return (String::new(), None);
    };
    let transferred = format_browser_file_size(Some(progress.bytes_transferred));
    let fraction = progress
        .total_bytes
        .filter(|total| *total > 0)
        .map(|total| (progress.bytes_transferred.min(total) as f64 / total as f64) as f32);
    let label = match progress.total_bytes.filter(|total| *total > 0) {
        Some(total) => format!("{transferred} / {}", format_browser_file_size(Some(total))),
        None => transferred,
    };
    (label, fraction)
}
