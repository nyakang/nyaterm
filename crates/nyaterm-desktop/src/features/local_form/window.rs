//! A form repaints its own cached content. Only appearance changes repaint the
//! surrounding window, and releasing the workspace tears the window down.
use super::{AppearanceChanged, FormAppearance};
use crate::features::{
    NyaTermApp,
    view_widgets::{
        ChildWindowChrome, ChildWindowCloseHandler, ChildWindowSpec, child_window_header,
        child_window_options, child_window_root, focus_child_window_shell_if_idle,
    },
};
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, IntoElement, Render,
    Subscription, Window, div, prelude::*, px, rgb,
};
use nyaterm_ui::{NyaWindowHandle, nya_root};
use std::rc::Rc;

pub(in crate::features) trait FormPanel:
    Render + EventEmitter<AppearanceChanged>
{
    fn appearance(&self) -> &FormAppearance;
    fn title(&self) -> String;
    fn initial_focus(&self) -> Option<FocusHandle> {
        None
    }
}

pub(in crate::features) struct FormWindow<P: FormPanel> {
    panel: Entity<P>,
    shell_focus: FocusHandle,
    chrome: ChildWindowChrome,
    on_close: ChildWindowCloseHandler,
    _appearance: Subscription,
    _owner: Subscription,
    _release: Subscription,
}

impl<P: FormPanel> FormWindow<P> {
    pub(in crate::features) fn open(
        owner: &Entity<NyaTermApp>,
        panel: Entity<P>,
        spec: ChildWindowSpec,
        close: impl Fn(&mut P, &mut Context<P>) + Copy + 'static,
        cx: &mut App,
    ) -> anyhow::Result<NyaWindowHandle> {
        let parent = owner.read(cx).shell.main_window();
        let options = child_window_options(&spec, parent, cx);
        let chrome = spec.chrome();
        let owner = owner.clone();
        cx.open_window_sync(options, move |window, cx| {
            if let Some(parent) = parent {
                nyaterm_ui::sizing::inherit_window_metrics(parent.into(), window, cx);
            }
            if let Some(focus) = panel.read(cx).initial_focus() {
                window.focus(&focus, cx);
            }
            let view = cx.new(|cx| Self::new(panel, &owner, window, chrome, close, cx));
            cx.new(|cx| nya_root(view, window, cx))
        })
    }

    pub(in crate::features) fn new(
        panel: Entity<P>,
        owner: &Entity<NyaTermApp>,
        window: &Window,
        chrome: ChildWindowChrome,
        close: impl Fn(&mut P, &mut Context<P>) + Copy + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let appearance = cx.subscribe(&panel, |_, _, _: &AppearanceChanged, cx| cx.notify());
        let owner = cx.observe_release_in(owner, window, |_, _, window, _| window.remove_window());
        // Native teardown can bypass the title bar. Both paths use the same
        // idempotent callback bound to this particular window at creation.
        let release = cx.on_release(move |this, cx| this.panel.update(cx, close));
        let target = panel.clone();
        let on_close = Rc::new(move |window: &mut Window, cx: &mut App| {
            target.update(cx, close);
            window.remove_window();
        });
        Self {
            panel,
            shell_focus: cx.focus_handle(),
            chrome,
            on_close,
            _appearance: appearance,
            _owner: owner,
            _release: release,
        }
    }
}

impl<P: FormPanel> Render for FormWindow<P> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = self.panel.read(cx);
        let appearance = panel.appearance();
        let palette = appearance.palette;
        let font = appearance.font.clone();
        let font_size = appearance.size;
        let title = panel.title();
        window.set_window_title(&title);
        let header_close = self.on_close.clone();
        focus_child_window_shell_if_idle(&self.shell_focus, window, cx);

        child_window_root(&self.shell_focus, true, self.on_close.clone())
            .relative()
            .bg(rgb(palette.bg))
            .text_color(rgb(palette.text))
            .font(font)
            .text_size(px(font_size))
            .child(child_window_header(
                palette,
                title,
                None,
                self.chrome,
                window,
                cx,
                move |_, window, cx| header_close(window, cx),
            ))
            .child(
                div().flex_1().min_h_0().w_full().overflow_hidden().child(
                    self.panel
                        .clone()
                        .cached(crate::features::layout::cached_panel_style()),
                ),
            )
    }
}
