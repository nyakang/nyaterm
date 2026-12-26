//! Shared import affordances: the vendor tile and the docs link.
//!
//! The import flow itself is the single-window wizard in
//! `features/panels/import_wizard`; only these two presentation helpers remain
//! here because the quick-command importer reuses them.

use gpui::{ClickEvent, IntoElement, SharedString, Window, div, prelude::*, px, rgb, svg};

use crate::theme::ThemePalette;

/// One vendor tile in an import dialog. Shared with the quick command importer:
/// both are Tauri's `min-h-32` card with a 40px logo, a name, and an extension hint.
pub(in crate::features::panels) fn import_source_card(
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
pub(in crate::features::panels) fn import_docs_link(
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
        .rounded_sm()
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
