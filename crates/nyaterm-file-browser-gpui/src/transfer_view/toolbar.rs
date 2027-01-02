use gpui::{
    App, ClickEvent, Context, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::*, px, rgb, svg,
};
use nyaterm_ui::visual::radius;

use super::actions::{BrowserAction, BrowserViewHost};
use nyaterm_core::TransferBrowserViewMode;
use nyaterm_i18n::t;
use nyaterm_ui::NyaTooltip;
use nyaterm_ui::ThemePalette;

pub fn compact_transfer_footer_button(
    palette: ThemePalette,
    id: impl Into<String>,
    icon_path: &'static str,
    tooltip: impl Into<String>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let tooltip = tooltip.into();
    // Tauri footer icons: h-6 w-6 (24px)
    let mut button = div()
        .id(SharedString::from(id.into()))
        .size(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::CONTROL)
        .text_color(rgb(palette.text_muted))
        .hover(|this| {
            this.bg(rgb(palette.surface_elevated))
                .text_color(rgb(palette.text))
        })
        .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
        .child(
            svg()
                .size(px(14.))
                .flex_none()
                .path(icon_path)
                .text_color(rgb(palette.text_muted)),
        );
    if enabled {
        button = button.cursor_pointer().on_click(on_click);
    } else {
        button = button.opacity(0.4);
    }
    button
}

pub fn compact_transfer_footer_button_active(
    palette: ThemePalette,
    id: impl Into<String>,
    icon_path: &'static str,
    tooltip: impl Into<String>,
    active: bool,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let tooltip = tooltip.into();
    let color = if active {
        rgb(palette.link)
    } else {
        rgb(palette.text_muted)
    };
    let mut button = div()
        .id(SharedString::from(id.into()))
        .size(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::CONTROL)
        .bg(if active {
            rgb(palette.hover)
        } else {
            rgb(palette.surface)
        })
        .text_color(color)
        .hover(|this| {
            this.bg(rgb(palette.surface_elevated))
                .text_color(if active {
                    rgb(palette.link)
                } else {
                    rgb(palette.text)
                })
        })
        .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
        .child(
            svg()
                .size(px(14.))
                .flex_none()
                .path(icon_path)
                .text_color(color),
        );
    if enabled {
        button = button.cursor_pointer().on_click(on_click);
    } else {
        button = button.opacity(0.4);
    }
    button
}

pub fn compact_transfer_upload_menu_button<H: BrowserViewHost>(
    palette: ThemePalette,
    tooltip: impl Into<String>,
    cx: &mut Context<H>,
) -> impl IntoElement {
    let tooltip = tooltip.into();
    // Tauri: single Upload icon opens DropdownMenu (Upload Files / Upload Folder).
    div()
        .id(SharedString::from("transfer-browser-upload"))
        .size(px(26.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::CONTROL)
        .text_color(rgb(palette.text_muted))
        .cursor_pointer()
        .hover(|this| {
            this.bg(rgb(palette.surface_elevated))
                .text_color(rgb(palette.text))
        })
        .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
        .child(
            svg()
                .size(px(16.))
                .flex_none()
                .path("icons/fe/upload.svg")
                .text_color(rgb(palette.text_muted)),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|panel, event: &MouseDownEvent, window, cx| {
                panel.dispatch_browser(BrowserAction::UploadMenu(event), Some(window), cx)
            }),
        )
}

pub fn compact_transfer_toolbar_button(
    palette: ThemePalette,
    id: impl Into<String>,
    icon_path: &'static str,
    tooltip: impl Into<String>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    nyaterm_ui::presentation::actions::transfer_toolbar_button(
        palette,
        id.into(),
        icon_path,
        tooltip.into(),
    )
    .on_click(on_click)
}

pub fn compact_transfer_toolbar_button_enabled(
    palette: ThemePalette,
    id: impl Into<String>,
    icon_path: &'static str,
    tooltip: impl Into<String>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    nyaterm_ui::presentation::actions::transfer_toolbar_button_enabled(
        palette,
        id.into(),
        icon_path,
        tooltip.into(),
        enabled,
    )
    .when(enabled, |this| this.on_click(on_click))
}

pub fn compact_transfer_toolbar_button_active(
    palette: ThemePalette,
    id: impl Into<String>,
    icon_path: &'static str,
    tooltip: impl Into<String>,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    nyaterm_ui::presentation::actions::transfer_toolbar_button_active(
        palette,
        id.into(),
        icon_path,
        tooltip.into(),
        active,
    )
    .on_click(on_click)
}

pub struct ToolbarState<'a> {
    pub view_mode: TransferBrowserViewMode,
    pub search_active: bool,
    pub show_hidden_files: bool,
    pub upload_shortcut: &'a str,
    pub download_shortcut: &'a str,
    pub shortcut_label: fn(&str, &str) -> String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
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
    pub fn from_id(id: &str) -> Option<Self> {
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

    pub fn applicable(self, ordinary_transfer: bool, tree: bool) -> bool {
        match self {
            Self::Upload | Self::Download => ordinary_transfer,
            Self::GoUp | Self::Search => !tree,
            Self::Reveal => tree,
            _ => true,
        }
    }

    pub fn presentation(
        self,
        browser: ToolbarState,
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
                (browser.shortcut_label)(&t!("fileExplorer.upload"), browser.upload_shortcut),
                true,
                None,
            ),
            Self::Download => (
                "download-selected",
                "icons/fe/download.svg",
                (browser.shortcut_label)(
                    &t!("fileExplorer.downloadSelected"),
                    browser.download_shortcut,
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
                Some(browser.search_active),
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

pub fn capacity(width: f32) -> usize {
    // 8px horizontal padding, 28px reserved for More; each button is 26px + 2px gap.
    ((width - 36.).max(0.) / 28.).floor() as usize
}

pub fn transfer_header_capacity(width: f32, metrics: nyaterm_ui::sizing::UiMetrics) -> usize {
    let slot = metrics.panel_action_size() + 4.;
    ((width - 124.).max(0.) / slot).floor().min(4.) as usize
}

pub fn action_id_suffix(action: Action) -> &'static str {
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
    use super::{
        Action, compact_transfer_toolbar_button, compact_transfer_toolbar_button_active,
        compact_transfer_toolbar_button_enabled,
    };
    use gpui::{
        AssetSource, Context, IntoElement, Render, SharedString, TestAppContext, Window, div,
        prelude::*, px,
    };
    use std::borrow::Cow;
    use std::cell::Cell;
    use std::collections::HashSet;
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};

    #[test]
    fn transfer_actions_follow_session_capability_in_both_view_modes() {
        for tree in [false, true] {
            for action in [Action::Upload, Action::Download] {
                assert!(action.applicable(true, tree));
                assert!(!action.applicable(false, tree));
            }
        }
    }

    // Distinct paths keep GPUI's SVG cache from hiding a missing variant.
    const ICONS: [&str; 5] = [
        "icons/fe/new-file.svg",
        "icons/fe/refresh.svg",
        "icons/fe/download.svg",
        "icons/eye.svg",
        "icons/fe/search.svg",
    ];

    #[derive(Default)]
    struct ToolbarAssets(Mutex<HashSet<String>>);

    impl AssetSource for ToolbarAssets {
        fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
            let bytes: &'static [u8] = match path {
                "icons/fe/new-file.svg" => {
                    include_bytes!("../../../nyaterm-app/assets/icons/fe/new-file.svg")
                }
                "icons/fe/refresh.svg" => {
                    include_bytes!("../../../nyaterm-app/assets/icons/fe/refresh.svg")
                }
                "icons/fe/download.svg" => {
                    include_bytes!("../../../nyaterm-app/assets/icons/fe/download.svg")
                }
                "icons/eye.svg" => include_bytes!("../../../nyaterm-app/assets/icons/eye.svg"),
                "icons/fe/search.svg" => {
                    include_bytes!("../../../nyaterm-app/assets/icons/fe/search.svg")
                }
                _ => return Ok(None),
            };
            self.0.lock().unwrap().insert(path.to_owned());
            Ok(Some(Cow::Borrowed(bytes)))
        }

        fn list(&self, _: &str) -> gpui::Result<Vec<SharedString>> {
            Ok(Vec::new())
        }
    }

    struct ToolbarFixture(Rc<Cell<usize>>);
    impl Render for ToolbarFixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let palette = nyaterm_ui::theme_palette("github-dark");
            let mut row = div().w(px(200.)).h(px(26.)).flex();
            for (id, variant) in [
                ("plain", 0),
                ("enabled", 1),
                ("disabled", 2),
                ("active", 3),
                ("inactive", 4),
            ] {
                let clicks = self.0.clone();
                let handler = move |_: &gpui::ClickEvent, _: &mut Window, _: &mut gpui::App| {
                    clicks.set(clicks.get() + 1)
                };
                let button = match variant {
                    0 => compact_transfer_toolbar_button(
                        palette,
                        id,
                        ICONS[variant],
                        "Copy",
                        handler,
                    )
                    .into_any_element(),
                    1 | 2 => compact_transfer_toolbar_button_enabled(
                        palette,
                        id,
                        ICONS[variant],
                        "Copy",
                        variant == 1,
                        handler,
                    )
                    .into_any_element(),
                    _ => compact_transfer_toolbar_button_active(
                        palette,
                        id,
                        ICONS[variant],
                        "Copy",
                        variant == 3,
                        handler,
                    )
                    .into_any_element(),
                };
                row = row.child(div().debug_selector(move || id.into()).child(button));
            }
            row
        }
    }

    #[test]
    fn toolbar_variants_paint_icons_and_preserve_size_and_disabled_action_routing() {
        let assets = Arc::new(ToolbarAssets::default());
        let mut cx = TestAppContext::builder()
            .with_assets(assets.clone())
            .build();
        cx.update(|cx| {
            nyaterm_ui::apply_component_theme(
                nyaterm_ui::theme_palette("github-dark"),
                gpui::font("Segoe UI"),
                px(16.),
                cx,
            )
        });
        let clicks = Rc::new(Cell::new(0));
        let (_, ref mut cx) = cx.add_window_view(|_, _| ToolbarFixture(clicks.clone()));
        cx.run_until_parked();
        // An SVG without its own tint still lays out, but never loads at paint time.
        for icon in ICONS {
            assert!(assets.0.lock().unwrap().contains(icon), "missing {icon}");
        }
        for (id, expected) in [
            ("plain", 1),
            ("enabled", 2),
            ("disabled", 2),
            ("active", 3),
            ("inactive", 4),
        ] {
            let bounds = cx.debug_bounds(id).unwrap();
            assert_eq!(bounds.size.width, px(26.));
            assert_eq!(bounds.size.height, px(26.));
            cx.simulate_click(bounds.center(), Default::default());
            assert_eq!(clicks.get(), expected);
        }
    }
}
