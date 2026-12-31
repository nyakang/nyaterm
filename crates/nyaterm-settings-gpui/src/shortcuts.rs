use crate::forms::settings_button;
use gpui::{AnyElement, App, FontWeight, Window, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButtonVariant, ThemePalette};
#[derive(Clone, Copy)]
pub enum ShortcutAction {
    Confirm,
    Cancel,
    Replace,
    Append,
    Reset,
}
pub struct ShortcutRow {
    pub id: &'static str,
    pub label_key: &'static str,
    pub key_display: AnyElement,
    pub issue: Option<String>,
    pub is_recording: bool,
    pub is_custom: bool,
    pub is_disabled: bool,
    pub missing_addition: bool,
    pub invalid_override: bool,
    pub is_switch_to: bool,
}
impl ShortcutRow {
    pub fn render(
        self,
        palette: ThemePalette,
        width: f32,
        on_action: impl Fn(&ShortcutAction, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        let Self {
            id,
            label_key,
            key_display,
            issue,
            is_recording,
            is_custom,
            is_disabled,
            missing_addition,
            invalid_override,
            is_switch_to,
        } = self;
        let on_action = std::rc::Rc::new(on_action);
        let handler = |action| {
            let listener = on_action.clone();
            move |_: &gpui::ClickEvent, w: &mut Window, cx: &mut App| listener(&action, w, cx)
        };
        let custom_label = t!("settings.keybindingsCustom");
        let reset_label = t!("settings.keybindingsReset");
        let indexed_hint = t!("settings.keybindingsIndexedHint");
        let shortcut_label = t!(label_key);
        let stacked =
            width - 2. * nyaterm_ui::presentation::forms::SETTINGS_PREFERENCE_GROUP_INSET_PX < 620.;
        div()
            .id(format!("settings-shortcut-row-{}", id))
            .min_w_0()
            .min_h(px(44.))
            .px_2()
            .py_1p5()
            .hover(|row| row.bg(rgb(palette.hover)))
            .when(is_recording, |row| row.bg(rgb(palette.hover)))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .debug_selector(move || format!("settings-shortcut-label-{}", id))
                    .min_w_0()
                    .when(stacked, |label| label.w_full().flex_none())
                    .when(!stacked, |label| label.flex_1())
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                                    .font_weight(FontWeight::NORMAL)
                                    .text_color(rgb(palette.text))
                                    .overflow_hidden()
                                    .child(shortcut_label),
                            )
                            .when(is_custom && !is_disabled, |this| {
                                this.child(
                                    div()
                                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                        .font_weight(FontWeight(600.))
                                        .text_color(rgb(0xbc8cff))
                                        .child(custom_label),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .min_w_0()
                    .max_w_full()
                    .when(stacked, |keys| keys.flex_1())
                    .when(!stacked, |keys| keys.flex_none())
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(key_display)
                    .when_some(issue.clone(), |this, message| {
                        this.child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                .text_color(rgb(palette.danger))
                                .child(message),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .max_w_full()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .when(is_recording, |this| {
                        this.child(
                            settings_button(
                                format!("keybinding-save-{}", id),
                                t!("common.confirm"),
                                handler(ShortcutAction::Confirm),
                            )
                            .disabled(missing_addition),
                        )
                        .child(settings_button(
                            format!("keybinding-cancel-{}", id),
                            t!("common.cancel"),
                            handler(ShortcutAction::Cancel),
                        ))
                    })
                    .when(!is_recording, |this| {
                        this.child(
                            settings_button(
                                format!("keybinding-record-{}", id),
                                t!("common.edit"),
                                handler(ShortcutAction::Replace),
                            )
                            .variant(NyaButtonVariant::Ghost),
                        )
                        .child(
                            settings_button(
                                format!("keybinding-add-{}", id),
                                t!("settings.keybindingsAdd"),
                                handler(ShortcutAction::Append),
                            )
                            .variant(NyaButtonVariant::Ghost)
                            .disabled(invalid_override),
                        )
                    })
                    .when(is_custom && !is_recording, |this| {
                        this.child(settings_button(
                            format!("keybinding-reset-{}", id),
                            reset_label,
                            handler(ShortcutAction::Reset),
                        ))
                    }),
            )
            .when(missing_addition && !is_switch_to, |this| {
                this.child(
                    div()
                        .w_full()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(t!("settings.keybindingsAddPrompt")),
                )
            })
            .when(is_recording && is_switch_to, |this| {
                this.child(
                    div()
                        .w_full()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(indexed_hint),
                )
            })
    }
}
