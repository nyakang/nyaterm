use crate::import_wizard::{chrome::wizard_surface, source::source_tile, wizard_steps};
use gpui::{AnyElement, App, ClickEvent, Window, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaScrollable, ThemePalette};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Excel,
    Backup,
}

#[derive(Clone, Copy)]
pub enum ExportNavigation {
    Select(ExportFormat),
    Next,
    Cancel,
}

pub fn export_wizard(
    palette: ThemePalette,
    selected: Option<ExportFormat>,
    dispatch: impl Fn(ExportNavigation, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let dispatch = Rc::new(dispatch);
    let click = |action| {
        let dispatch = dispatch.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| dispatch(action, window, cx)
    };
    let steps = wizard_steps(
        palette,
        0,
        [
            (t!("exportWizard.format").into_owned(), true),
            (t!("exportWizard.options").into_owned(), true),
            (t!("exportWizard.save").into_owned(), true),
        ],
    );
    let mut cards = div().flex().gap_3().w_full();
    for (format, id, icon, name, extension, description) in [
        (
            ExportFormat::Excel,
            "export-wizard-excel",
            "icons/file/table.svg",
            "Excel",
            ".xlsx",
            t!("exportWizard.excelDescription"),
        ),
        (
            ExportFormat::Backup,
            "export-wizard-backup",
            "color/brand/nyaterm-backup.svg",
            "NyaTerm",
            ".nya",
            t!("exportWizard.backupDescription"),
        ),
    ] {
        cards = cards.child(
            source_tile(
                palette,
                id,
                icon,
                name.into(),
                extension.into(),
                selected == Some(format),
                click(ExportNavigation::Select(format)),
            )
            .flex_1()
            .min_w_0()
            .min_h(px(164.))
            .justify_start()
            .p_4()
            .pt(px(30.))
            .child(
                div()
                    .mt_1()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(description),
            ),
        );
    }
    let body = div()
        .id("export-wizard-scroll")
        .size_full()
        .min_h_0()
        .overflow_y_scrollbar()
        .child(cards);
    let footer = div()
        .flex()
        .justify_end()
        .gap_2()
        .border_t_1()
        .border_color(rgb(palette.border))
        .pt_3()
        .child(
            NyaButton::new("export-wizard-cancel", t!("common.cancel").into_owned())
                .variant(NyaButtonVariant::Secondary)
                .on_click(click(ExportNavigation::Cancel)),
        )
        .child(
            div().debug_selector(|| "export-wizard-next".into()).child(
                NyaButton::new("export-wizard-next", t!("common.next").into_owned())
                    .variant(NyaButtonVariant::Primary)
                    .disabled(selected.is_none())
                    .on_click(click(ExportNavigation::Next)),
            ),
        );
    wizard_surface(
        "export-wizard",
        steps,
        body.into_any_element(),
        footer.into_any_element(),
    )
}
