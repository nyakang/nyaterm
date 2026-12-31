use crate::features::NyaTermApp;
use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::tab_close::NyaTabCloseButton;
use nyaterm_ui::{NyaScrollable, NyaTooltip};

#[cfg(test)]
fn editor_surface_shell(standalone: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id("transfer-editor-overlay")
        .when(!standalone, |this| {
            this.absolute().top_0().bottom_0().left_0().right_0()
        })
        .when(standalone, |this| this.size_full())
}

#[cfg(test)]
fn editor_dialog_shell() -> gpui::Stateful<gpui::Div> {
    div()
        .id("transfer-editor-dialog")
        .on_click(|_, _, cx| cx.stop_propagation())
}

impl NyaTermApp {
    pub(in crate::features) fn transfer_editor_window_view(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(active_id) = self.transfer.active_editor_tab().map(|tab| tab.id.clone()) else {
            return div().into_any_element();
        };
        let palette = self.theme_palette();
        let mut tabs = div()
            .id("editor-window-tabs")
            .h(px(36.))
            .flex_none()
            .flex()
            .items_center()
            .overflow_x_scrollbar();
        for document in self.transfer.window_editor_tabs() {
            let id = document.id.clone();
            let close_id = id.clone();
            let active = id == active_id;
            let tab_group = SharedString::from(format!("editor-window-tab-group-{id}"));
            let path = document.remote_path.clone();
            tabs = tabs.child(
                div()
                    .id(SharedString::from(format!("editor-window-tab-{id}")))
                    .group(tab_group.clone())
                    .h_full()
                    .flex_none()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .bg(rgb(if active { palette.bg } else { palette.surface }))
                    .hover(move |style| style.bg(rgb(palette.hover)))
                    .tooltip(move |window, cx| NyaTooltip::new(path.clone()).build(window, cx))
                    .on_click(
                        cx.listener(move |app, _, _, cx| app.activate_transfer_editor_tab(&id, cx)),
                    )
                    .child(document.name.clone())
                    .child(
                        NyaTabCloseButton::new(
                            format!("editor-window-tab-close-{close_id}"),
                            tab_group,
                            palette,
                            if document.dirty {
                                format!("{} · {}", t!("common.close"), t!("fileEditor.unsaved"))
                            } else {
                                t!("common.close").to_string()
                            },
                        )
                        .active(active)
                        .dirty(document.dirty)
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.close_transfer_editor_tab(&close_id, cx);
                        })),
                    ),
            );
        }
        div()
            .id("editor-window-surface")
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .child(tabs)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(self.workspace_editor_content(&active_id, cx)),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use gpui::{
        Context, InteractiveElement as _, IntoElement, Modifiers, ParentElement as _, Render,
        StatefulInteractiveElement as _, Styled as _, TestAppContext, Window, div, point, px,
    };

    use super::{editor_dialog_shell, editor_surface_shell};

    struct EditorWindowLayoutFixture {
        header_clicks: Arc<AtomicUsize>,
    }

    impl Render for EditorWindowLayoutFixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let header_clicks = self.header_clicks.clone();
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("editor-window-header")
                        .h(px(40.))
                        .flex_none()
                        .debug_selector(|| "editor-window-header".to_string())
                        .on_click(move |_, _, _| {
                            header_clicks.fetch_add(1, Ordering::SeqCst);
                        }),
                )
                .child(
                    div().flex_1().min_h_0().overflow_hidden().child(
                        editor_surface_shell(true)
                            .debug_selector(|| "editor-window-surface".to_string())
                            .on_click(|_, _, _| {}),
                    ),
                )
        }
    }

    #[gpui::test]
    fn standalone_editor_surface_stays_below_window_header(cx: &mut TestAppContext) {
        let header_clicks = Arc::new(AtomicUsize::new(0));
        let fixture = EditorWindowLayoutFixture {
            header_clicks: header_clicks.clone(),
        };
        let (_, ref mut cx) = cx.add_window_view(|_, _| fixture);
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });

        let header = cx.debug_bounds("editor-window-header").unwrap();
        let surface = cx.debug_bounds("editor-window-surface").unwrap();
        assert_eq!(surface.top(), header.bottom());
        cx.simulate_click(point(px(20.), px(20.)), Modifiers::default());
        assert_eq!(header_clicks.load(Ordering::SeqCst), 1);
    }

    struct EditorFocusBoundaryFixture {
        shell_clicks: Arc<AtomicUsize>,
        content_clicks: Arc<AtomicUsize>,
    }

    impl Render for EditorFocusBoundaryFixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let shell_clicks = self.shell_clicks.clone();
            let content_clicks = self.content_clicks.clone();
            div()
                .id("editor-focus-boundary-shell")
                .size_full()
                .on_click(move |_, _, _| {
                    shell_clicks.fetch_add(1, Ordering::SeqCst);
                })
                .child(
                    editor_dialog_shell().size_full().child(
                        div()
                            .id("editor-content-click-target")
                            .size_full()
                            .debug_selector(|| "editor-content-click-target".to_string())
                            .on_click(move |_, _, _| {
                                content_clicks.fetch_add(1, Ordering::SeqCst);
                            }),
                    ),
                )
        }
    }

    #[gpui::test]
    fn editor_content_click_does_not_reach_shell_focus_handler(cx: &mut TestAppContext) {
        let shell_clicks = Arc::new(AtomicUsize::new(0));
        let content_clicks = Arc::new(AtomicUsize::new(0));
        let fixture = EditorFocusBoundaryFixture {
            shell_clicks: shell_clicks.clone(),
            content_clicks: content_clicks.clone(),
        };
        let (_, ref mut cx) = cx.add_window_view(|_, _| fixture);
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
        let bounds = cx.debug_bounds("editor-content-click-target").unwrap();
        cx.simulate_click(bounds.center(), Modifiers::default());
        assert_eq!(content_clicks.load(Ordering::SeqCst), 1);
        assert_eq!(shell_clicks.load(Ordering::SeqCst), 0);
    }
}
