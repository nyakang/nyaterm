//! A controlled menu keeps shortcut opening and mouse dismissal under one owner.
use std::rc::Rc;

use gpui::{
    Anchor, AnyElement, App, Context, DismissEvent, Entity, Focusable as _, IntoElement,
    SharedString, Window,
};
use gpui_kit::component::{button::Button, menu::PopupMenu, popover::Popover};

use super::MenuOpenChangeHandler;

type PopupBuilder = Rc<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;

pub(super) struct ControlledDropdown {
    pub id: SharedString,
    pub trigger: Button,
    pub anchor: Anchor,
    pub open: bool,
    pub on_open_change: Option<MenuOpenChangeHandler>,
    pub build: PopupBuilder,
}

#[derive(Default)]
struct MenuState {
    menu: Option<Entity<PopupMenu>>,
}

impl ControlledDropdown {
    pub(super) fn render(self, window: &mut Window, cx: &mut App) -> AnyElement {
        let state = window.use_keyed_state(
            SharedString::from(format!("controlled-dropdown:{}", self.id)),
            cx,
            |_, _| MenuState::default(),
        );
        if !self.open {
            state.update(cx, |state, _| state.menu = None);
        }
        let on_change = self.on_open_change.clone();
        let mut popover = Popover::new(SharedString::from(format!(
            "controlled-popover:{}",
            self.id
        )))
        .appearance(false)
        .overlay_closable(false)
        .trigger(self.trigger)
        .anchor(self.anchor)
        .open(self.open)
        .content(move |popover, window, cx| {
            if let Some(menu) = state.read(cx).menu.clone() {
                popover.track_focus(Some(menu.focus_handle(cx)));
                return menu;
            }
            let build = self.build.clone();
            let previous_focus = window.focused(cx);
            let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
                let menu = match previous_focus {
                    Some(focus) => menu.action_context(focus),
                    None => menu,
                };
                build(menu, window, cx)
            });
            state.update(cx, |state, _| state.menu = Some(menu.clone()));
            popover.track_focus(Some(menu.focus_handle(cx)));
            menu.focus_handle(cx).focus(window, cx);
            let weak_state = state.downgrade();
            let popover_state = cx.entity().downgrade();
            let on_change = on_change.clone();
            window
                .subscribe(&menu, cx, move |_, _: &DismissEvent, window, cx| {
                    _ = weak_state.update(cx, |state, _| state.menu = None);
                    _ = popover_state.update(cx, |state, cx| state.dismiss(window, cx));
                    // The popover emits the owner's on_open_change when it dismisses.
                    // If it was removed by an action, keep the controlled state closed too.
                    if popover_state.upgrade().is_none()
                        && let Some(on_change) = &on_change
                    {
                        on_change(&false, window, cx);
                    }
                })
                .detach();
            menu
        });
        if let Some(on_change) = self.on_open_change {
            popover = popover.on_open_change(move |open, window, cx| on_change(open, window, cx));
        }
        popover.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use gpui::{
        Context, FocusHandle, IntoElement, Render, TestAppContext, Window, div, prelude::*, px,
    };

    use crate::{NyaDropdownMenu, NyaMenuItem, nya_popup_menu_is_active};

    struct Fixture {
        open: bool,
        focus: FocusHandle,
        content_focus: FocusHandle,
        selected: Rc<Cell<bool>>,
    }

    impl Render for Fixture {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let selected = self.selected.clone();
            let content_focus = self.content_focus.clone();
            div()
                .track_focus(&self.focus)
                .size_full()
                .child(div().track_focus(&self.content_focus))
                .child(
                    NyaDropdownMenu::new("controlled-test")
                        .label("Layouts")
                        .open(self.open)
                        .on_open_change(cx.listener(|this, open, _, cx| {
                            this.open = *open;
                            cx.notify();
                        }))
                        .items([
                            NyaMenuItem::action("Compact").on_click(move |_, window, cx| {
                                selected.set(true);
                                window.focus(&content_focus, cx);
                            }),
                        ]),
                )
        }
    }

    #[gpui::test]
    fn keyboard_opened_menu_restores_focus_and_closes_after_selection(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let selected = Rc::new(Cell::new(false));
        let (root, ref mut cx) = cx.add_window_view({
            let selected = selected.clone();
            move |window, cx| {
                let focus = cx.focus_handle();
                focus.focus(window, cx);
                Fixture {
                    open: false,
                    focus,
                    content_focus: cx.focus_handle(),
                    selected,
                }
            }
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
        root.update(cx, |this, cx| {
            this.open = true;
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
            assert!(nya_popup_menu_is_active(window, cx));
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!root.read_with(cx, |this, _| this.open));
        cx.update(|window, cx| {
            _ = window.draw(cx);
            assert!(!nya_popup_menu_is_active(window, cx));
            assert!(root.read(cx).focus.is_focused(window));
        });
        root.update(cx, |this, cx| {
            this.open = true;
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
        cx.simulate_keystrokes("down enter");
        cx.run_until_parked();
        assert!(selected.get());
        assert!(!root.read_with(cx, |this, _| this.open));
        cx.update(|window, cx| {
            _ = window.draw(cx);
            assert!(!nya_popup_menu_is_active(window, cx));
            assert!(root.read(cx).content_focus.is_focused(window));
        });
        // The same controlled trigger remains usable with the mouse after dismissal.
        cx.simulate_click(gpui::point(px(18.), px(12.)), Default::default());
        cx.run_until_parked();
        assert!(root.read_with(cx, |this, _| this.open));
    }
}
