use gpui::{FontWeight, SharedString, div, prelude::*, px, rgb};
use nyaterm_core::ai::AiModelSource;
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{NyaTooltip, ThemePalette};
pub fn model_row(
    palette: ThemePalette,
    model: &nyaterm_core::ai::AiModelConfigItem,
    actions: impl IntoElement,
) -> gpui::Div {
    let model_id = &model.id;
    let mut label = div()
        .min_w_0()
        .flex_basis(px(240.))
        .flex_grow(1.)
        .max_w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(
            div()
                .id(SharedString::from(format!("ai-model-name-{model_id}")))
                .debug_selector({
                    let id = model_id.clone();
                    move || format!("ai-model-name-{id}")
                })
                .min_w_0()
                .flex_basis(px(160.))
                .flex_grow(1.)
                .max_w_full()
                .truncate()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .tooltip({
                    let name = model.name.clone();
                    move |window, cx| NyaTooltip::new(name.clone()).build(window, cx)
                })
                .child(model.name.clone()),
        );
    if model.last_seen_at.is_some() {
        label = label.child(model_badge(palette, t!("ai.providerReturnedBadge")));
    }
    if model.source == AiModelSource::Manual {
        label = label.child(model_badge(palette, t!("ai.manualModelBadge")));
    }
    div()
        .py_2()
        .min_w_0()
        .flex_none()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(label)
        .child(
            div()
                .debug_selector({
                    let id = model_id.clone();
                    move || format!("ai-model-actions-{id}")
                })
                .flex_none()
                .max_w_full()
                .child(actions),
        )
}

fn model_badge(palette: ThemePalette, text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .flex_none()
        .rounded(radius::SMALL)
        .border_1()
        .border_color(rgb(palette.border))
        .px_1()
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(palette.text_muted))
        .child(text.into())
}

pub fn profile_summary(
    palette: ThemePalette,
    name: &str,
    strategy: &str,
    warning: bool,
    message_key: &str,
    dirty: bool,
) -> gpui::Div {
    let mut summary = div()
        .min_w(px(160.))
        .flex_1()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                .font_weight(FontWeight::SEMIBOLD)
                .overflow_hidden()
                .text_ellipsis()
                .child(name.to_owned()),
        )
        .when(name != strategy, |this| {
            this.child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(strategy.to_owned()),
            )
        })
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(if warning {
                    palette.warning
                } else {
                    palette.text_muted
                }))
                .child(t!(message_key)),
        );
    if dirty {
        summary = summary.child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(t!("settings.unappliedChanges")),
        );
    }
    summary
}
