use super::{
    models::{MissingRequirement, WizardSlot},
    rows::table_row,
};
use gpui::{AnyElement, IntoElement, SharedString, Window, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaScrollable, ThemePalette,
    icons::{color_icon, mono_icon},
};
use std::path::PathBuf;

pub fn scroll_body(body: AnyElement) -> AnyElement {
    div()
        .id("import-wizard-source-scroll")
        .w_full()
        .h_full()
        .min_h_0()
        .overflow_y_scrollbar()
        .child(body)
        .into_any_element()
}

/// Compact source tile: the program name is the title, the accepted file type
/// is the caption. The shared vendor card is a third taller and is still used by
/// the quick-command importer.
pub fn source_tile(
    palette: ThemePalette,
    id: &'static str,
    icon: &'static str,
    name: SharedString,
    hint: SharedString,
    selected: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement + Styled + ParentElement {
    let icon_element = if icon.starts_with("color/") {
        color_icon(icon, 24.).into_any_element()
    } else {
        mono_icon(icon, rgb(palette.primary).into(), 24.).into_any_element()
    };
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .flex_none()
        .w(px(132.))
        .min_h(px(78.))
        .rounded(radius::CONTROL)
        .border_1()
        .border_color(rgb(if selected {
            palette.primary
        } else {
            palette.border
        }))
        .bg(rgb(if selected {
            palette.surface_elevated
        } else {
            palette.surface
        }))
        .p_2()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_1()
        .text_center()
        .cursor_pointer()
        .hover(|this| this.border_color(rgb(palette.primary)))
        .child(icon_element)
        .child(
            div()
                .max_w_full()
                .truncate()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .font_weight(nyaterm_ui::typography::UI_WEIGHT_HEADING)
                .text_color(rgb(palette.text))
                .child(name),
        )
        .child(
            div()
                .max_w_full()
                .truncate()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_dimmed))
                .child(if selected {
                    SharedString::from(format!("✓ {hint}"))
                } else {
                    hint
                }),
        )
        .on_click(on_click)
}

pub fn missing_hint(missing: MissingRequirement) -> SharedString {
    match missing {
        MissingRequirement::Source => t!("savedConnections.importWizardNeedSource").into(),
        MissingRequirement::SessionPath => t!("savedConnections.importWizardNeedFile").into(),
        MissingRequirement::MasterPassword => {
            t!("savedConnections.importWizardNeedPassword").into()
        }
    }
}

pub fn loading_card(palette: ThemePalette, message: String) -> AnyElement {
    table_row(palette)
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(SharedString::from(message)),
        )
        .into_any_element()
}

/// A labeled file (or folder) slot with browse and clear actions.
#[allow(clippy::too_many_arguments)]
pub fn slot_row(
    palette: ThemePalette,
    caption: String,
    path: Option<PathBuf>,
    required: bool,
    slot: WizardSlot,
    on_browse: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    on_clear: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let filled = path.is_some();
    let mut row = table_row(palette)
        .child(
            div()
                .flex_none()
                .w(px(150.))
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(if required && !filled {
                    palette.warning
                } else {
                    palette.text_muted
                }))
                .child(SharedString::from(caption)),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(if filled {
                    palette.text
                } else {
                    palette.text_dimmed
                }))
                .truncate()
                .child(SharedString::from(match &path {
                    Some(path) => path.display().to_string(),
                    None => t!("savedConnections.importWizardSlotEmpty").to_string(),
                })),
        )
        .child(
            NyaButton::new(
                format!("import-wizard.browse.{}", slot_key(slot)),
                t!("savedConnections.importWizardBrowse").to_string(),
            )
            .variant(NyaButtonVariant::Secondary)
            .small()
            .compact()
            .on_click(on_browse),
        );
    if filled {
        row = row.child(
            NyaButton::new(
                format!("import-wizard.clear.{}", slot_key(slot)),
                t!("savedConnections.importWizardClear").to_string(),
            )
            .variant(NyaButtonVariant::Ghost)
            .small()
            .compact()
            .on_click(on_clear),
        );
    }
    row.into_any_element()
}

pub fn slot_key(slot: WizardSlot) -> &'static str {
    match slot {
        WizardSlot::Session => "session",
        WizardSlot::Passwords => "passwords",
    }
}

pub fn toggle_row(
    palette: ThemePalette,
    label: String,
    on: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    table_row(palette)
        .id("import-wizard-toggle")
        .cursor_pointer()
        .on_click(on_click)
        .child(super::rows::check_box(palette, on))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text))
                .child(SharedString::from(label)),
        )
        .into_any_element()
}
