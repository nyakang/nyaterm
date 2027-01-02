//! External editor confirmation shared by the inline fallback and native window.
//! Only the displayed path and conflict flag cross this boundary.
use gpui::{
    AnyElement, App, ClickEvent, FocusHandle, FontWeight, IntoElement, KeyDownEvent, SharedString,
    Window, div, prelude::*, px, rgb, rgba,
};
use nyaterm_core::truncate_preview;
use nyaterm_i18n::t;
use nyaterm_ui::ThemePalette;
use nyaterm_ui::visual::radius;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Ignore,
    UploadOnce,
    AlwaysUpload,
}

#[derive(Clone, Copy)]
enum ExternalSyncButtonStyle {
    Ghost,
    Outline,
    Primary,
}

fn external_sync_button(
    palette: ThemePalette,
    id: &'static str,
    label: impl Into<SharedString>,
    style: ExternalSyncButtonStyle,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let label: SharedString = label.into();
    let transparent = rgba(0x00000000);
    let (background, border, text) = match style {
        ExternalSyncButtonStyle::Ghost => (transparent, transparent, rgb(palette.text_muted)),
        ExternalSyncButtonStyle::Outline => {
            (rgb(palette.bg), rgb(palette.border), rgb(palette.text))
        }
        ExternalSyncButtonStyle::Primary => (rgb(palette.link), rgb(palette.link), rgb(palette.bg)),
    };
    div()
        .id(SharedString::from(id))
        .debug_selector(move || id.to_owned())
        .h(px(28.))
        .px_3()
        .flex()
        .items_center()
        .rounded(radius::SMALL)
        .border_1()
        .border_color(border)
        .bg(background)
        .text_color(text)
        .text_xs()
        .cursor_pointer()
        .hover(move |this| match style {
            ExternalSyncButtonStyle::Primary => this.bg(rgba((palette.link << 8) | 0xe8)),
            ExternalSyncButtonStyle::Ghost | ExternalSyncButtonStyle::Outline => {
                this.bg(rgb(palette.hover)).text_color(rgb(palette.text))
            }
        })
        .child(label)
        .on_click(on_click)
}

pub fn prompt(
    palette: ThemePalette,
    focus: &FocusHandle,
    remote_path: &str,
    conflict: bool,
    overlay_background: Option<gpui::Rgba>,
    decide: impl Fn(Decision, &mut Window, &mut App) + Clone + 'static,
) -> AnyElement {
    let standalone = overlay_background.is_none();
    let background = overlay_background.unwrap_or_else(|| rgb(palette.bg));
    let title = t!("fileExplorer.fileModified");
    let prompt_label = if conflict {
        t!("fileTransfer.externalConflict")
    } else {
        t!("fileExplorer.uploadPrompt")
    };
    let cancel_label = t!("common.cancel");
    let always_label = t!("fileExplorer.alwaysUpload");
    let upload_once_label = t!("fileExplorer.uploadOnce");

    let escape = decide.clone();
    let ignore = decide.clone();
    let always = decide.clone();
    let click_focus = focus.clone();
    div()
        .id(SharedString::from("transfer-external-sync-overlay"))
        .when(!standalone, |this| {
            this.absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .right_0()
                .bg(nyaterm_ui::dialog::Backdrop::Editor.color(palette))
                .p_3()
        })
        .when(standalone, |this| this.size_full().bg(rgb(palette.bg)))
        .flex()
        .items_center()
        .justify_center()
        .track_focus(focus)
        .on_click(move |_, window, cx| window.focus(&click_focus, cx))
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            cx.stop_propagation();
            if event.keystroke.key.as_str() == "escape" {
                escape(Decision::Ignore, window, cx);
            }
        })
        .child(
            div()
                .w_full()
                .when(standalone, |this| this.size_full())
                .when(!standalone, |this| {
                    this.max_w(px(440.))
                        .rounded(radius::CONTROL)
                        .border_1()
                        .border_color(rgb(palette.border))
                        .shadow_lg()
                })
                .bg(background)
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .when(!standalone, |this| {
                    this.child(div().text_sm().font_weight(FontWeight(700.)).child(title))
                })
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                                .text_color(rgb(palette.text))
                                .child(prompt_label),
                        )
                        .child(
                            div()
                                .rounded(radius::CONTROL)
                                .border_1()
                                .border_color(rgb(palette.border))
                                .bg(rgb(palette.input))
                                .px_3()
                                .py_2()
                                .font_family(nyaterm_ui::presentation::gpui_code_font_family())
                                .text_xs()
                                .text_color(rgb(palette.text_muted))
                                .child(truncate_preview(remote_path, 120)),
                        ),
                )
                .child(
                    div()
                        .pt_3()
                        .border_t_1()
                        .border_color(rgb(palette.border))
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(external_sync_button(
                            palette,
                            "transfer-external-sync-ignore",
                            cancel_label,
                            ExternalSyncButtonStyle::Ghost,
                            move |_, window, cx| ignore(Decision::Ignore, window, cx),
                        ))
                        .child(external_sync_button(
                            palette,
                            "transfer-external-sync-always",
                            always_label,
                            ExternalSyncButtonStyle::Outline,
                            move |_, window, cx| always(Decision::AlwaysUpload, window, cx),
                        ))
                        .child(external_sync_button(
                            palette,
                            "transfer-external-sync-upload",
                            upload_once_label,
                            ExternalSyncButtonStyle::Primary,
                            move |_, window, cx| decide(Decision::UploadOnce, window, cx),
                        )),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Decision, prompt};
    use gpui::{Context, FocusHandle, IntoElement, Render, TestAppContext, Window};
    use std::{cell::Cell, rc::Rc};

    struct Fixture {
        focus: FocusHandle,
        decision: Rc<Cell<Option<Decision>>>,
    }

    impl Render for Fixture {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let decision = self.decision.clone();
            prompt(
                nyaterm_ui::theme_palette("github-dark"),
                &self.focus,
                "/remote/file.txt",
                true,
                None,
                move |value, _, _| decision.set(Some(value)),
            )
        }
    }

    #[gpui::test]
    fn prompt_routes_escape_and_each_explicit_upload_policy(cx: &mut TestAppContext) {
        let decision = Rc::new(Cell::new(None));
        let (_, ref mut cx) = cx.add_window_view(|window, cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            Fixture {
                focus,
                decision: decision.clone(),
            }
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
        assert!(decision.take() == Some(Decision::Ignore));
        for (id, expected) in [
            ("transfer-external-sync-ignore", Decision::Ignore),
            ("transfer-external-sync-always", Decision::AlwaysUpload),
            ("transfer-external-sync-upload", Decision::UploadOnce),
        ] {
            let bounds = cx.debug_bounds(id).unwrap();
            cx.simulate_click(bounds.center(), Default::default());
            assert!(decision.take() == Some(expected));
        }
    }
}
