use gpui::{App, ClickEvent, Div, Hsla, SharedString, Window, div, prelude::*, px, rgb};
use nyaterm_ui::{NyaIconButton, NyaTooltip, ThemePalette};

pub(super) fn docker_row_action(
    id: impl Into<SharedString>,
    icon: &'static str,
    tooltip: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> NyaIconButton {
    NyaIconButton::new(id, icon)
        .size(px(24.))
        .icon_size(px(14.))
        .tooltip(tooltip)
        .on_click(on_click)
}

pub(super) fn docker_list_row(
    palette: ThemePalette,
    has_next: bool,
    text_inset: f32,
    metrics: nyaterm_ui::sizing::UiMetrics,
) -> Div {
    div()
        .relative()
        .w_full()
        .min_w_0()
        .h(px(metrics.docker_row_height()))
        .flex_none()
        .hover(move |this| this.bg(rgb(palette.hover)))
        .when(has_next, |this| {
            this.child(docker_row_separator(palette, text_inset))
        })
}

pub(super) fn docker_row_separator(palette: ThemePalette, text_inset: f32) -> Div {
    // Keep the separator inside the fixed row height used by uniform_list.
    div()
        .absolute()
        .bottom_0()
        .left(px(text_inset))
        .right(px(12.))
        .h(px(1.))
        .bg(rgb(palette.border))
}

pub(super) fn docker_row_text(
    palette: ThemePalette,
    id: &str,
    title: String,
    detail: String,
) -> Div {
    let title_tooltip = title.clone();
    let detail_tooltip = detail.clone();
    let title_id = format!("{id}-title");
    let detail_id = format!("{id}-detail");
    div()
        .min_w_0()
        .flex_1()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(
            div()
                .id(SharedString::from(title_id.clone()))
                .debug_selector(move || title_id.clone())
                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                .line_height(gpui::rems(1.1875))
                .font_weight(gpui::FontWeight(600.))
                .text_color(rgb(palette.text))
                .truncate()
                .tooltip(move |window, cx| NyaTooltip::new(title_tooltip.clone()).build(window, cx))
                .child(title),
        )
        .child(
            div()
                .id(SharedString::from(detail_id.clone()))
                .debug_selector(move || detail_id.clone())
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .line_height(gpui::rems(1.0625))
                .text_color(rgb(palette.text_dimmed))
                .truncate()
                .tooltip(move |window, cx| {
                    NyaTooltip::new(detail_tooltip.clone()).build(window, cx)
                })
                .child(detail),
        )
}

pub(super) fn docker_status_dot(
    palette: ThemePalette,
    state: &str,
    label: impl Into<String>,
) -> impl gpui::IntoElement {
    let label = label.into();
    div()
        .id("docker-row-status")
        .w(px(6.))
        .h(px(24.))
        .flex_none()
        .flex()
        .items_center()
        .tooltip(move |window, cx| NyaTooltip::new(label.clone()).build(window, cx))
        .child(
            div()
                .size(px(6.))
                .rounded_full()
                .bg(docker_status_color(palette, state)),
        )
}

fn docker_status_color(palette: ThemePalette, state: &str) -> Hsla {
    rgb(match state.trim().to_ascii_lowercase().as_str() {
        "running" | "up" => palette.success,
        "restarting" | "paused" => palette.warning,
        "dead" => palette.danger,
        "created" => palette.link,
        _ => palette.text_muted,
    })
    .into()
}

#[cfg(test)]
mod tests {
    use super::docker_status_color;
    use gpui::Hsla;

    #[test]
    fn stopped_containers_are_neutral_while_dead_containers_remain_errors() {
        for theme in ["github-dark", "github-light"] {
            let palette = nyaterm_ui::theme_palette(theme);
            let neutral: Hsla = gpui::rgb(palette.text_muted).into();
            let danger: Hsla = gpui::rgb(palette.danger).into();
            for state in [" exited ", "STOPPED", "down", "unknown", "not created"] {
                assert_eq!(docker_status_color(palette, state), neutral);
            }
            assert_eq!(docker_status_color(palette, "DEAD"), danger);
            assert_ne!(neutral, danger);
        }
    }
}
