use gpui::{App, Window, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{NyaCompactMenuRow, NyaFocusTrap, NyaScrollable, ThemePalette};
pub fn transfer_menu_position(
    x: f32,
    y: f32,
    menu_width: f32,
    preferred_height: f32,
    viewport_width: f32,
    viewport_height: f32,
) -> (f32, f32, f32) {
    let margin = 8.;
    let max_height = (viewport_height - margin * 2.).max(80.);
    let height = preferred_height.min(max_height);
    let max_x = (viewport_width - menu_width - margin).max(margin);
    let max_y = (viewport_height - height - margin).max(margin);
    (x.clamp(margin, max_x), y.clamp(margin, max_y), max_height)
}

#[derive(Clone)]
pub enum FavoriteAction {
    Open(String),
    Remove(String),
    Close,
    Add,
}
pub struct FavoritesMenu {
    pub x: gpui::Pixels,
    pub y: gpui::Pixels,
    pub focus: gpui::FocusHandle,
    pub scroll: gpui::ScrollHandle,
    pub current_path: String,
    pub favorite_paths: std::collections::VecDeque<String>,
    pub viewport: (f32, f32),
    pub font: gpui::Font,
    pub background: gpui::Rgba,
}
impl FavoritesMenu {
    pub fn render(
        self,
        palette: ThemePalette,
        window: &Window,
        handler: impl Fn(&FavoriteAction, &mut Window, &mut App) + 'static,
    ) -> gpui::AnyElement {
        let Self {
            x,
            y,
            focus,
            scroll,
            current_path,
            favorite_paths,
            viewport: (viewport_w, viewport_h),
            font,
            background,
        } = self;
        let empty = favorite_paths.is_empty();
        let handler = std::rc::Rc::new(handler);
        let click = |action| {
            let handler = handler.clone();
            move |_: &gpui::ClickEvent, w: &mut Window, cx: &mut App| handler(&action, w, cx)
        };
        let remove_click = |path: String, menu_focus: gpui::FocusHandle| {
            let remove = click(FavoriteAction::Remove(path));
            move |event: &gpui::ClickEvent, w: &mut Window, cx: &mut App| {
                w.focus(&menu_focus, cx);
                remove(event, w, cx)
            }
        };
        let key_handler = {
            let focus = focus.clone();
            let handler = handler.clone();
            move |event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut App| {
                match event.keystroke.key.as_str() {
                    "escape" => handler(&FavoriteAction::Close, window, cx),
                    "tab" | "down" | "up" => move_menu_focus(
                        &focus,
                        event.keystroke.key == "up"
                            || (event.keystroke.key == "tab" && event.keystroke.modifiers.shift),
                        window,
                        cx,
                    ),
                    _ => return,
                }
                cx.stop_propagation();
            }
        };
        let label_width = favorite_paths
            .iter()
            .map(String::as_str)
            .chain([
                t!("fileExplorer.addCurrentDirToFavorites").as_ref(),
                t!("fileExplorer.noFavorites").as_ref(),
            ])
            .map(|label| {
                let mut run = window.text_style().to_run(label.len());
                run.font = font.clone();
                f32::from(
                    window
                        .text_system()
                        .shape_line(label.into(), px(12.), &[run], None)
                        .width,
                )
            })
            .fold(0., f32::max);
        let menu_width = favorites_menu_width(label_width, viewport_w);
        let (menu_x, menu_y, menu_max_height) = transfer_menu_position(
            f32::from(x),
            f32::from(y),
            menu_width,
            42. + favorite_paths.len().max(1) as f32 * 32.,
            viewport_w,
            viewport_h,
        );
        let mut list = div().flex_none().flex().flex_col();
        for (index, path) in favorite_paths.into_iter().enumerate() {
            let is_current = path == current_path;
            let open_path = path.clone();
            let remove_path = path.clone();
            let menu_focus = focus.clone();
            list = list.child(
                NyaCompactMenuRow::new(
                    format!("transfer-browser-favorite-menu-item-{path}"),
                    path,
                    "icons/session/folder-open.svg",
                    0xf5c542,
                    palette,
                    click(FavoriteAction::Open(open_path.clone())),
                )
                .current(is_current)
                .scroll_on_focus(scroll.clone(), index)
                .trailing_action(
                    format!("transfer-browser-favorite-menu-remove-{remove_path}"),
                    "icons/fe/bookmark-remove.svg",
                    t!("fileExplorer.removeFavorite"),
                    remove_click(remove_path, menu_focus),
                ),
            );
        }

        div()
            .id("transfer-browser-favorites-menu-overlay")
            .absolute()
            .inset_0()
            .on_click(click(FavoriteAction::Close))
            .on_aux_click(click(FavoriteAction::Close))
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .id("transfer-browser-favorites-menu")
                    .debug_selector(|| "transfer-browser-favorites-menu".to_string())
                    .absolute()
                    .top(px(menu_y))
                    .left(px(menu_x))
                    .w(px(menu_width))
                    .rounded(radius::CONTROL)
                    .border_1()
                    .border_color(rgb(palette.border))
                    .bg(background)
                    .shadow_lg()
                    .p(px(4.))
                    .flex()
                    .flex_col()
                    .tab_group()
                    .track_focus(&focus)
                    .tab_index(0)
                    .tab_stop(false)
                    .on_key_down(key_handler)
                    .on_key_down(|_, _, cx| cx.stop_propagation())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .on_aux_click(|_, _, cx| cx.stop_propagation())
                    .child(NyaCompactMenuRow::new(
                        "transfer-browser-favorite-menu-add-current",
                        t!("fileExplorer.addCurrentDirToFavorites"),
                        "icons/star.svg",
                        palette.primary,
                        palette,
                        click(FavoriteAction::Add),
                    ))
                    .child(
                        div()
                            .relative()
                            .min_h_0()
                            .child(
                                list.id("transfer-browser-favorites-scroll")
                                    .debug_selector(|| {
                                        "transfer-browser-favorites-scroll".to_string()
                                    })
                                    .max_h(px((menu_max_height - 42.).max(0.)))
                                    .overflow_y_scroll()
                                    .track_scroll(&scroll)
                                    .when(empty, |list| {
                                        list.child(
                                            div()
                                                .h(px(32.))
                                                .px(px(8.))
                                                .flex()
                                                .items_center()
                                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                                .text_color(rgb(palette.text_muted))
                                                .child(t!("fileExplorer.noFavorites")),
                                        )
                                    }),
                            )
                            .vertical_scrollbar(&scroll),
                    )
                    // Root's Tab actions run before raw key handlers. Keep them in the
                    // menu even when a toolbar dropdown adds an outside tab stop.
                    .focus_trap("transfer-browser-favorites-focus", &focus),
            )
            .into_any_element()
    }
}
use crate::transfer_view::browser::favorites_menu_width;
// Tab groups order controls but do not trap focus. Cycle past other groups so
// neither Tab nor arrow navigation can hand an open menu's keys to the terminal.
fn move_menu_focus(
    focus: &gpui::FocusHandle,
    reverse: bool,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let mut first = None;
    loop {
        if reverse {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
        if focus.contains_focused(window, cx) {
            break;
        }
        let candidate = window.focused(cx);
        if candidate.is_none() || first.as_ref() == Some(&candidate) {
            window.focus(focus, cx);
            break;
        }
        first.get_or_insert(candidate);
    }
}

#[cfg(test)]
mod tests {
    use super::favorites_menu_width;

    #[test]
    fn favorites_width_grows_with_labels_and_fits_narrow_windows() {
        assert_eq!(favorites_menu_width(40., 1280.), 260.);
        assert_eq!(favorites_menu_width(200., 1280.), 288.);
        assert_eq!(favorites_menu_width(280., 1280.), 368.);
        assert_eq!(favorites_menu_width(800., 1280.), 400.);
        assert_eq!(favorites_menu_width(800., 320.), 304.);
        assert_eq!(favorites_menu_width(40., 316.), 260.);
        assert_eq!(favorites_menu_width(40., 300.), 260.);
        assert_eq!(favorites_menu_width(800., 276.), 260.);
        assert_eq!(favorites_menu_width(40., 276.), 260.);
        assert_eq!(favorites_menu_width(40., 275.), 259.);
        assert_eq!(favorites_menu_width(40., 200.), 184.);
        assert_eq!(favorites_menu_width(40., 8.), 1.);
    }
}
