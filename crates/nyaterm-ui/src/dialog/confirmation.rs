//! Structured confirmation content; callers own labels, targets and actions.

use crate::visual::radius;
use gpui::{
    App, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, relative,
};
use gpui_kit::component::ActiveTheme as _;

use crate::tooltip::NyaTooltip;
use crate::typography::{UI_BODY_REMS, UI_COMPACT_REMS};

#[derive(Clone, IntoElement)]
pub struct ConfirmationBody {
    description: SharedString,
    items: Vec<ConfirmationItem>,
    note: Option<SharedString>,
}

#[derive(Clone)]
pub struct ConfirmationItem {
    name: SharedString,
    details: Vec<(SharedString, SharedString)>,
}

impl ConfirmationItem {
    pub fn new(name: impl Into<SharedString>) -> Self {
        Self {
            name: name.into(),
            details: Vec::new(),
        }
    }

    pub fn detail(
        mut self,
        label: impl Into<SharedString>,
        value: impl Into<SharedString>,
    ) -> Self {
        self.details.push((label.into(), value.into()));
        self
    }
}

impl ConfirmationBody {
    pub fn new(description: impl Into<SharedString>) -> Self {
        Self {
            description: description.into(),
            items: Vec::new(),
            note: None,
        }
    }

    pub fn item(mut self, item: ConfirmationItem) -> Self {
        self.items.push(item);
        self
    }

    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = Some(note.into());
        self
    }
}

impl RenderOnce for ConfirmationBody {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let mut body = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(16.))
            .text_size(UI_BODY_REMS)
            .line_height(relative(1.5))
            .text_color(theme.foreground)
            .child(
                div()
                    .text_color(theme.muted_foreground)
                    .child(self.description),
            );

        for (index, item) in self.items.into_iter().enumerate() {
            let mut card = div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(12.))
                .rounded(radius::CARD)
                .border_1()
                .border_color(theme.border)
                .bg(theme.muted)
                .child(
                    div()
                        .min_w_0()
                        .whitespace_normal()
                        .font_weight(FontWeight::MEDIUM)
                        .child(item.name),
                );

            for (row, (label, value)) in item.details.into_iter().enumerate() {
                let full_value = value.clone();
                card = card.child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(12.))
                        .min_w_0()
                        .text_size(UI_COMPACT_REMS)
                        .child(
                            div()
                                .flex_none()
                                .min_w(px(48.))
                                .text_color(theme.muted_foreground)
                                .child(label),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!(
                                    "confirmation-detail-{index}-{row}"
                                )))
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis_middle()
                                .child(value)
                                .tooltip(move |window, cx| {
                                    NyaTooltip::new(full_value.clone()).build(window, cx)
                                }),
                        ),
                );
            }
            body = body.child(card);
        }
        if let Some(note) = self.note {
            body = body.child(
                div()
                    .text_size(UI_COMPACT_REMS)
                    .text_color(theme.muted_foreground)
                    .child(note),
            );
        }
        body
    }
}
