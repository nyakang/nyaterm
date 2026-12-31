use crate::features::NyaTermApp;
use crate::models::TransferBrowserFavoritesMenuState;
use gpui::{Context, IntoElement, MouseDownEvent, Window, div, px};
use nyaterm_file_browser_gpui::transfer_view::favorites::{FavoriteAction, FavoritesMenu};
use nyaterm_i18n::t;

use super::normalized_transfer_browser_path;

impl NyaTermApp {
    pub(in crate::features::pages::transfers) fn open_transfer_browser_favorites_menu(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.transfer.open_browser_favorites_menu(
            TransferBrowserFavoritesMenuState {
                x: event.position.x,
                y: event.position.y + px(18.),
                focus,
                scroll: gpui::ScrollHandle::new(),
            },
            t!("fileExplorer.favorites").to_string(),
        );
        cx.notify();
    }

    pub(in crate::features) fn close_transfer_browser_favorites_menu(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.transfer.close_browser_favorites_menu();
        cx.notify();
    }

    pub(in crate::features) fn transfer_browser_favorites_menu_overlay(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let Some(state) = self.transfer.browser_view().favorites_menu.clone() else {
            return div().into_any_element();
        };
        let current_path = normalized_transfer_browser_path(self.transfer.browser_view().path);
        let favorite_paths = self.transfer.browser_view().favorites.clone();
        let (viewport_w, viewport_h) = self.shell.viewport_size();
        let font = self.gpui_ui_font().font();

        FavoritesMenu {
            x: state.x,
            y: state.y,
            focus: state.focus,
            scroll: state.scroll,
            current_path,
            favorite_paths,
            viewport: (viewport_w, viewport_h),
            font,
            background: self.shell_surface_color(palette.bg),
        }
        .render(
            palette,
            window,
            cx.listener(|this, action: &FavoriteAction, window, cx| match action {
                FavoriteAction::Open(path) => {
                    this.close_transfer_browser_favorites_menu(cx);
                    this.restore_transfer_browser_focus(window, cx);
                    this.open_transfer_browser_directory(path.clone(), window, cx);
                    this.defer_transfer_panel_snapshot_flush(cx);
                }
                FavoriteAction::Remove(path) => {
                    this.remove_transfer_browser_favorite_path(path.clone(), cx);
                    this.defer_transfer_panel_snapshot_flush(cx);
                }
                FavoriteAction::Close => {
                    cx.stop_propagation();
                    this.close_transfer_browser_favorites_menu(cx);
                    this.restore_transfer_browser_focus(window, cx);
                }
                FavoriteAction::Add => {
                    this.add_current_transfer_browser_favorite(cx);
                }
            }),
        )
    }
}
