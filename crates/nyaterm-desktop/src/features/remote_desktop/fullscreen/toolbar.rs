use super::RemoteDesktopFullscreenWindow;
use crate::shortcuts::{ShortcutId, format_label_with_shortcut};
use gpui::{
    Bounds, Context, DispatchPhase, IntoElement, MouseDownEvent, MouseExitEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Window, canvas, prelude::*,
};
use nyaterm_i18n::t;
use std::time::Duration;

pub(super) const INITIAL_DISPLAY: Duration = Duration::from_secs(3);
pub(super) const HIDE_DELAY: Duration = Duration::from_millis(800);
pub(super) use nyaterm_remote_desktop_gpui::toolbar::FullscreenToolbarState;
impl RemoteDesktopFullscreenWindow {
    pub(super) fn fullscreen_toolbar_input_bounds(
        &self,
        window: &Window,
    ) -> Option<Bounds<Pixels>> {
        self.toolbar.visible.then(|| {
            self.toolbar
                .bounds(Bounds::new(Point::default(), window.viewport_size()))
        })
    }

    pub(super) fn initialize_toolbar(&mut self, window: &Window, cx: &mut Context<Self>) {
        let viewport = Bounds::new(Point::default(), window.viewport_size());
        if self
            .toolbar
            .bounds(viewport)
            .contains(&window.mouse_position())
        {
            self.toolbar.pointer(true, false);
        } else {
            self.schedule_toolbar_hide(INITIAL_DISPLAY, cx);
        }
    }

    pub(super) fn deactivate_toolbar(&mut self, cx: &mut Context<Self>) {
        self.toolbar.local_buttons.clear();
        self.toolbar.pointer(false, false);
        if self.toolbar.visible {
            self.schedule_toolbar_hide(HIDE_DELAY, cx);
        }
    }

    pub(super) fn schedule_toolbar_hide(&mut self, delay: Duration, cx: &mut Context<Self>) {
        let generation = self.toolbar.hide_generation();
        self.toolbar_hide_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this, cx| {
                if this.toolbar.hide(generation) {
                    cx.notify();
                }
            });
        }));
    }

    fn toolbar_pointer(&mut self, inside: bool, dragging: bool, cx: &mut Context<Self>) {
        match self.toolbar.pointer(inside, dragging) {
            Some(true) => {
                self.toolbar_hide_task = None;
                // Moving onto a local control must not strand a remotely held
                // button when its eventual mouse-up is consumed by this overlay.
                let _ = self.app.update(cx, |app, _| {
                    app.release_remote_keys(&self.session_id);
                });
                cx.notify();
            }
            Some(false) => self.schedule_toolbar_hide(HIDE_DELAY, cx),
            None => {}
        }
    }

    pub(super) fn fullscreen_toolbar_pointer_observer(
        &self,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let view = cx.weak_entity();
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let move_view = view.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = move_view.update(cx, |this, cx| {
                        if event.pressed_button.is_none() && !this.toolbar.local_buttons.is_empty()
                        {
                            this.toolbar.local_buttons.clear();
                            // Recover a mouse-up lost while outside the native window.
                            if !this.toolbar.hovered {
                                this.schedule_toolbar_hide(HIDE_DELAY, cx);
                            }
                        }
                        let inside = this.toolbar.bounds(bounds).contains(&event.position);
                        let was_visible = this.toolbar.visible;
                        this.toolbar_pointer(inside, event.pressed_button.is_some(), cx);
                        if !this.toolbar.local_buttons.is_empty()
                            || (!was_visible && this.toolbar.visible)
                        {
                            cx.stop_propagation();
                        }
                    });
                });
                let down_view = view.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = down_view.update(cx, |this, cx| {
                            if this.toolbar.visible
                                && this.toolbar.bounds(bounds).contains(&event.position)
                            {
                                this.toolbar_pointer(true, false, cx);
                                this.toolbar.local_buttons.insert(event.button);
                            }
                        });
                    }
                });
                let up_view = view.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = up_view.update(cx, |this, cx| {
                            if this.toolbar.local_buttons.remove(&event.button)
                                && !this.toolbar.bounds(bounds).contains(&event.position)
                            {
                                // A press begun locally must not finish on the remote surface.
                                cx.stop_propagation();
                                this.schedule_toolbar_hide(HIDE_DELAY, cx);
                            }
                        });
                    }
                });
                let exit_view = view.clone();
                window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let _ = exit_view.update(cx, |this, cx| {
                            this.deactivate_toolbar(cx);
                        });
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }

    pub(super) fn fullscreen_toolbar(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let palette = self
            .app
            .read_with(cx, |app, _| app.theme_palette())
            .unwrap();
        let bounds = self
            .toolbar
            .bounds(Bounds::new(Point::default(), window.viewport_size()));
        let exit_shortcut = self
            .app
            .read_with(cx, |app, _| {
                app.display_shortcut_for(ShortcutId::ToggleRdpFullscreen.as_str(), "")
            })
            .unwrap_or_default();
        let tooltip =
            format_label_with_shortcut(&t!("remoteDesktop.exitFullscreen"), &exit_shortcut);
        self.toolbar.render(
            palette,
            bounds,
            exit_shortcut,
            tooltip,
            cx.listener(|this, _, window, cx| {
                this.toolbar_hide_task = None;
                let _ = this.app.update(cx, |app, cx| {
                    app.exit_remote_desktop_fullscreen_from_window(
                        &this.session_id,
                        window.window_handle(),
                        cx,
                    );
                });
                cx.stop_propagation();
            }),
        )
    }
}
