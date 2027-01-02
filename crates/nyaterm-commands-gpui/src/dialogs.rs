use gpui::{AnyElement, App, FontWeight, KeyDownEvent};
use gpui::{ClickEvent, IntoElement, SharedString, Window, div, prelude::*, px, rgb, svg};
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{NyaScrollable, overlay::dialog_action_button, small_button};

use nyaterm_ui::ThemePalette;

/// One vendor tile in an import dialog. Shared with the quick command importer:
/// both are Tauri's `min-h-32` card with a 40px logo, a name, and an extension hint.
fn import_source_card(
    palette: ThemePalette,
    id: &'static str,
    icon: &'static str,
    label: impl Into<SharedString>,
    hint: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    nyaterm_ui::presentation::actions::import_source_card(
        palette,
        id,
        icon,
        label.into(),
        hint.into(),
    )
    .on_click(on_click)
}

/// Tauri renders the docs affordance as a primary-colored link with an
/// external-link glyph, not as a secondary button.
fn import_docs_link(
    palette: ThemePalette,
    id: &'static str,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let label: SharedString = label.into();
    div()
        .id(id)
        .h(px(28.))
        .px_2()
        .flex_none()
        .flex()
        .items_center()
        .gap_1()
        .rounded(radius::SMALL)
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .text_color(rgb(palette.link))
        .cursor_pointer()
        .hover(|this| this.bg(rgb(palette.hover)))
        .child(label)
        .child(
            svg()
                .size(px(12.))
                .flex_none()
                .path("icons/menu/export.svg")
                .text_color(rgb(palette.link)),
        )
        .on_click(on_click)
}

#[derive(Clone, Copy)]
pub enum ImportSource {
    WindTermQuickbar,
    XshellXts,
    NyatermJson,
}

pub type ImportSourceHandler = std::rc::Rc<dyn Fn(ImportSource, &mut Window, &mut App)>;

pub fn import_dialog(
    palette: ThemePalette,
    select: ImportSourceHandler,
    docs: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id("quick-command-import-content")
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child(t!("quickCommands.importSelectSource")),
        )
        .child(
            div()
                .grid()
                .grid_cols(2)
                .gap_3()
                // Real vendor logos, as in Tauri. They are full-color rasters, so
                // the shared card routes them through `color_icon` / `img()`.
                .child(import_source_card(
                    palette,
                    "quick-command-import-windterm-card",
                    "color/brand/windterm.png",
                    t!("quickCommands.importWindTerm"),
                    t!("quickCommands.importWindTermHint"),
                    {
                        let select = select.clone();
                        move |_, window, cx| select(ImportSource::WindTermQuickbar, window, cx)
                    },
                ))
                .child(import_source_card(
                    palette,
                    "quick-command-import-xshell-card",
                    "color/brand/xshell.png",
                    t!("quickCommands.importXshell"),
                    t!("quickCommands.importXshellHint"),
                    {
                        let select = select.clone();
                        move |_, window, cx| select(ImportSource::XshellXts, window, cx)
                    },
                ))
                .child(import_source_card(
                    palette,
                    "quick-command-import-json-card",
                    "color/brand/nyaterm-json.svg",
                    t!("quickCommands.importNyaTermJson"),
                    t!("quickCommands.importNyaTermJsonHint"),
                    {
                        let select = select.clone();
                        move |_, window, cx| select(ImportSource::NyatermJson, window, cx)
                    },
                )),
        )
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            svg()
                                .size(px(14.))
                                .flex_none()
                                .path("icons/conn/terminal.svg")
                                .text_color(rgb(palette.text_muted)),
                        )
                        .child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .line_height(gpui::rems(1.0))
                                .text_color(rgb(palette.text_muted))
                                .child(t!("quickCommands.importMergeHint")),
                        ),
                )
                .child(import_docs_link(
                    palette,
                    "quick-command-import-docs",
                    t!("quickCommands.importDocs"),
                    docs,
                )),
        )
}

pub struct VariableDialogProps {
    pub palette: ThemePalette,
    pub focus: gpui::FocusHandle,
    pub viewport: (f32, f32),
    pub surface: gpui::Rgba,
    pub execute: bool,
    pub rows: AnyElement,
    pub preview: SharedString,
}

pub fn variable_dialog(
    props: VariableDialogProps,
    on_key: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    backdrop: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cancel: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    submit: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let VariableDialogProps {
        palette,
        focus,
        viewport,
        surface,
        execute,
        rows,
        preview,
    } = props;
    div()
        .id(SharedString::from("quick-command-variable-overlay"))
        .absolute()
        .top_0()
        .bottom_0()
        .left_0()
        .right_0()
        .bg(nyaterm_ui::dialog::Backdrop::Editor.color(palette))
        .flex()
        .items_center()
        .justify_center()
        .track_focus(&focus)
        .on_key_down(on_key)
        .child(
            div()
                .id("quick-command-variable-backdrop")
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .right_0()
                .on_click(backdrop),
        )
        .child(
            div()
                .id(SharedString::from("quick-command-variable-dialog"))
                // Occlude the backdrop so its click handler cannot steal focus
                // from a variable field the pointer just landed on. GPUI reports
                // every hitbox under the pointer as hovered, even when another
                // element is painted on top.
                .occlude()
                .w(px((viewport.0 - 32.).clamp(280., 400.)))
                .max_w_full()
                .rounded(radius::CONTROL)
                .border_1()
                .border_color(rgb(palette.border))
                .bg(surface)
                .shadow_lg()
                .overflow_hidden()
                .child(
                    div()
                        .px_5()
                        .py_3()
                        .border_b_1()
                        .border_color(rgb(palette.border))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(palette.text))
                                .child(t!("quickCommands.fillVariables")),
                        ),
                )
                .child(
                    div()
                        .id("quick-command-variable-body")
                        .p_5()
                        .max_h(px((viewport.1 * 0.6).clamp(180., 420.)))
                        .overflow_y_scrollbar()
                        .child(rows)
                        .child(
                            div()
                                .mt_4()
                                .rounded(radius::SMALL)
                                .bg(rgb(palette.input))
                                .p_2()
                                .child(
                                    div()
                                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                        .text_color(rgb(palette.text_muted))
                                        .child(t!("quickCommands.preview")),
                                )
                                .child(
                                    // The resolved command in full: this is the last
                                    // look before it runs, so nothing is cut off.
                                    div()
                                        .mt_1()
                                        .font_family(
                                            nyaterm_ui::presentation::gpui_code_font_family(),
                                        )
                                        .text_xs()
                                        .line_height(gpui::rems(1.125))
                                        .text_color(rgb(palette.text_muted))
                                        .child(if preview.trim().is_empty() {
                                            t!("quickCommands.emptyCommand").into()
                                        } else {
                                            preview
                                        }),
                                ),
                        ),
                )
                .child(
                    div()
                        .px_5()
                        .py_3()
                        .border_t_1()
                        .border_color(rgb(palette.border))
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap_2()
                        .child(
                            div()
                                .debug_selector(|| "quick-command-variable-cancel".into())
                                .child(small_button(
                                    palette,
                                    "quick-command-variable-cancel",
                                    t!("common.cancel"),
                                    cancel,
                                )),
                        )
                        .child(dialog_action_button(
                            palette,
                            "quick-command-variable-submit",
                            if execute {
                                t!("quickCommands.run")
                            } else {
                                t!("quickCommands.appendOnly")
                            },
                            false,
                            submit,
                        )),
                ),
        )
}
