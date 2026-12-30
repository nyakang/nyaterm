mod font_row_motion;

use crate::features::pages::settings::global_search::item as settings_search_item;
use crate::features::pages::settings::settings_preference_rows;
use crate::features::pages::settings::settings_preference_toggle_row;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use nyaterm_i18n::t;

use gpui::{
    AnimationExt, AnyElement, App, ClickEvent, Context, CursorStyle, DragMoveEvent, Empty,
    EntityId, FontWeight, IntoElement, Pixels, Point, SharedString, SpringAnimation, SpringConfig,
    SpringPlayback, WeakEntity, Window, canvas, deferred, div, prelude::*, px, rgb,
};
use nyaterm_ui::{NyaSelectOption, NyaTooltip, icons::mono_icon};

use crate::features::settings::spacing::TerminalSpacing;
use crate::features::{
    FontAvailability, FontCatalogLoadState, FontResolutionSource, FontResolutionStatus,
    normalize_font_family,
    pages::settings::panel::SettingsPanel,
    selects::FOLLOW_UI_THEME_VALUE,
    shell::{
        appearance_font_stack, configured_appearance_font_stack, gpui_terminal_font_fallback,
        gpui_ui_font_fallback,
    },
};
use crate::theme::ThemePalette;

use super::super::{settings_preference_row, settings_preference_section, settings_switch};
use super::window_background::AppearanceOpacity;
use font_row_motion::{FontRowMotion, FontStackLayout};

struct AppearanceFontStackPresentation {
    terminal: bool,
    kind: &'static str,
    fonts: Arc<[String]>,
    layout: Rc<Cell<Option<FontStackLayout>>>,
    normalized_options: Arc<HashMap<String, String>>,
    select_options: Arc<[NyaSelectOption]>,
    primary_label: String,
    fallback_label: String,
    remove_label: String,
}

#[derive(Clone)]
struct AppearanceFontDrag {
    panel: EntityId,
    terminal: bool,
    fonts: Arc<[String]>,
    index: usize,
}

impl AppearanceFontDrag {
    fn matches_stack(&self, panel: EntityId, terminal: bool, fonts: &[String]) -> bool {
        self.panel == panel && self.terminal == terminal && self.fonts.as_ref() == fonts
    }

    fn same_gesture(&self, other: &Self) -> bool {
        self.panel == other.panel
            && self.terminal == other.terminal
            && self.index == other.index
            && Arc::ptr_eq(&self.fonts, &other.fonts)
    }
}

pub(in crate::features::pages::settings) struct AppearanceFontReorderPreview {
    drag: AppearanceFontDrag,
    slot: usize,
    grab_offset: Pixels,
    pointer_slot: Option<f32>,
}

impl AppearanceFontReorderPreview {
    fn update_pointer(&mut self, layout: FontStackLayout, pointer: Point<Pixels>) -> bool {
        let (slot, pointer_slot) = if layout.bounds.contains(&pointer) {
            let position = layout.position(pointer.y - self.grab_offset);
            // Use the lifted row's center for both preview and insertion, allowing
            // subpixel layout rounding when it reaches another slot's midpoint.
            let slot = if position > self.slot as f32 {
                (position + 0.001).floor()
            } else {
                (position - 0.001).ceil()
            }
            .clamp(0., (self.drag.fonts.len() - 1) as f32) as usize;
            let pointer_slot = position.clamp(0., (self.drag.fonts.len() - 1) as f32);
            (slot, Some(pointer_slot))
        } else {
            (self.drag.index, None)
        };
        if self.slot == slot && self.pointer_slot == pointer_slot {
            return false;
        }
        self.slot = slot;
        self.pointer_slot = pointer_slot;
        true
    }
}

impl SettingsPanel {
    pub(in crate::features) fn appearance_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let manage_themes = self.theme_designer_entry_button(cx);
        div()
            .flex()
            .flex_col()
            .gap_6()
            .child(settings_search_item(
                "themeDesigner.sectionTitle",
                appearance_form_section_with_action(
                    palette,
                    t!("themeDesigner.sectionTitle"),
                    None,
                    manage_themes,
                    settings_preference_rows(palette)
                        .child(self.appearance_theme_settings(cx))
                        .child(settings_search_item(
                            "settings.terminalTheme",
                            appearance_settings_field(
                                palette,
                                self.content_width,
                                t!("settings.terminalTheme"),
                                None,
                                self.appearance_theme_select(true, cx),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(settings_search_item(
                            "settings.minimumContrastRatio",
                            appearance_settings_field(
                                palette,
                                self.content_width,
                                t!("settings.minimumContrastRatio"),
                                Some(SharedString::from(t!("settings.minimumContrastRatioDesc"))),
                                self.appearance_contrast_select(cx),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(settings_search_item(
                            "settings.boldDefaultForeground",
                            settings_preference_toggle_row(
                                palette,
                                self.content_width,
                                t!("settings.boldDefaultForeground"),
                                Some(SharedString::from(t!("settings.boldDefaultForegroundDesc"))),
                                settings_switch(
                                    palette,
                                    "appearance-bold-default-foreground",
                                    self.settings.summary().bold_default_foreground,
                                    cx.listener(|this, _, _, cx| {
                                        this.toggle_bold_default_foreground(cx);
                                    }),
                                ),
                            )
                            .into_any_element(),
                            cx,
                        )),
                )
                .into_any_element(),
                cx,
            ))
            .child(self.workspace_layout_settings_section(cx))
            .child(self.window_background_section(cx))
            .map(|element| {
                #[cfg(target_os = "linux")]
                let element = element.child(self.window_decorations_section(cx));
                element
            })
            .child(settings_search_item(
                "settings.backgroundImage",
                settings_preference_section(
                    palette,
                    Some(t!("settings.backgroundImage")),
                    Some(t!("settings.backgroundImageDesc")),
                    {
                        let path_label = self
                            .settings
                            .summary()
                            .background_image_path
                            .as_deref()
                            .map(|p| {
                                if p.chars().count() > 56 {
                                    format!(
                                        "…{}",
                                        p.chars()
                                            .rev()
                                            .take(52)
                                            .collect::<String>()
                                            .chars()
                                            .rev()
                                            .collect::<String>()
                                    )
                                } else {
                                    p.to_string()
                                }
                            })
                            .unwrap_or_else(|| t!("settings.backgroundImageEmpty").to_string());
                        let has_image = self.settings.summary().background_image_path.is_some();
                        div()
                            .flex()
                            .flex_col()
                            .gap_5()
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .h(px(self.ui_metrics().form_control_height()))
                                            .flex()
                                            .items_center()
                                            .min_w_0()
                                            .flex_1()
                                            .px_3()
                                            .rounded_sm()
                                            .border_1()
                                            .border_color(rgb(palette.border))
                                            .bg(rgb(palette.input))
                                            .font_family(
                                                crate::features::shell::gpui_code_font_family(),
                                            )
                                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                            .text_color(rgb(if has_image {
                                                palette.text
                                            } else {
                                                palette.text_muted
                                            }))
                                            .child(div().min_w_0().truncate().child(path_label)),
                                    )
                                    .child(appearance_icon_text_button(
                                        palette,
                                        "appearance-wallpaper-browse",
                                        "icons/conn/folder.svg",
                                        t!("settings.selectBackgroundImage"),
                                        cx.listener(|this, _, _, cx| {
                                            this.prompt_background_image(cx);
                                        }),
                                    ))
                                    .when(has_image, |this| {
                                        this.child(appearance_icon_text_button(
                                            palette,
                                            "appearance-wallpaper-clear",
                                            "icons/fe/delete.svg",
                                            t!("settings.removeBackgroundImage"),
                                            cx.listener(|this, _, _, cx| {
                                                this.clear_background_image(cx);
                                            }),
                                        ))
                                    }),
                            )
                            .child(settings_search_item(
                                "settings.backgroundImageFit",
                                appearance_settings_field(
                                    palette,
                                    self.content_width,
                                    t!("settings.backgroundImageFit"),
                                    None,
                                    self.appearance_background_fit_select(has_image, cx),
                                )
                                .into_any_element(),
                                cx,
                            ))
                            .child(self.appearance_opacity_slider(
                                AppearanceOpacity::Image,
                                has_image,
                                cx,
                            ))
                    },
                )
                .into_any_element(),
                cx,
            ))
            .child(self.appearance_font_stack_settings_section(false, cx))
            .child(self.appearance_font_stack_settings_section(true, cx))
            .map(|element| {
                #[cfg(target_os = "macos")]
                let element = element.child(self.font_smoothing_section(cx));
                element
            })
            .child(settings_search_item(
                "settings.cursorSettings",
                settings_preference_section(
                    palette,
                    Some(t!("settings.cursorSettings")),
                    None,
                    settings_preference_rows(palette)
                        .child(settings_search_item(
                            "settings.cursorStyle",
                            appearance_settings_field(
                                palette,
                                self.content_width,
                                t!("settings.cursorStyle"),
                                None,
                                self.appearance_cursor_style_select(cx),
                            )
                            .into_any_element(),
                            cx,
                        ))
                        .child(settings_search_item(
                            "settings.cursorBlink",
                            settings_preference_toggle_row(
                                palette,
                                self.content_width,
                                t!("settings.cursorBlink"),
                                None,
                                settings_switch(
                                    palette,
                                    "appearance-cursor-blink",
                                    self.settings.summary().cursor_blink,
                                    cx.listener(|this, _, _, cx| {
                                        this.toggle_cursor_blink(cx);
                                    }),
                                ),
                            )
                            .into_any_element(),
                            cx,
                        )),
                )
                .into_any_element(),
                cx,
            ))
    }

    #[cfg(target_os = "macos")]
    fn font_smoothing_section(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme_palette();
        settings_search_item(
            "settings.fontRendering",
            settings_preference_section(
                palette,
                Some(t!("settings.fontRendering")),
                None,
                settings_preference_rows(palette).child(settings_search_item(
                    "settings.fontSmoothing",
                    settings_preference_toggle_row(
                        palette,
                        self.content_width,
                        t!("settings.fontSmoothing"),
                        Some(SharedString::from(t!("settings.fontSmoothingDesc"))),
                        settings_switch(
                            palette,
                            "appearance-font-smoothing",
                            self.settings.summary().font_smoothing,
                            cx.listener(|this, _, _, cx| {
                                this.toggle_font_smoothing(cx);
                            }),
                        ),
                    )
                    .into_any_element(),
                    cx,
                )),
            )
            .into_any_element(),
            cx,
        )
    }

    fn appearance_font_stack_settings_section(
        &mut self,
        terminal: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let (title, desc, raw, fallback) = if terminal {
            (
                t!("settings.terminalFontFamily"),
                t!("settings.terminalFontFamilyDesc"),
                self.settings.summary().terminal_font_family.clone(),
                "JetBrains Mono",
            )
        } else {
            (
                t!("settings.uiFontFamily"),
                t!("settings.uiFontFamilyDesc"),
                self.settings.summary().ui_font_family.clone(),
                "Inter",
            )
        };
        let fonts = appearance_font_stack(&raw, fallback);
        let (select_options, normalized_options) = self.font_select_option_catalog(terminal);
        let kind = if terminal { "terminal" } else { "ui" };
        let add_id = if terminal {
            "appearance-terminal-font-add"
        } else {
            "appearance-ui-font-add"
        };
        let add_handler: AppearanceClickHandler = Box::new(cx.listener(move |this, _, _, cx| {
            this.add_appearance_fallback_font(terminal, cx);
        }));
        let add_action = appearance_icon_text_button(
            palette,
            add_id,
            "icons/conn/add.svg",
            t!("settings.addFallbackFont"),
            add_handler,
        );
        let primary_label = t!("settings.fontPrimary");
        let fallback_label = t!("settings.fontFallback");
        let remove_label = t!("common.remove");
        let effective_summary = self.appearance_font_resolution_summary(terminal);
        let font_rows = self.appearance_font_stack_rows(
            AppearanceFontStackPresentation {
                terminal,
                kind,
                fonts: fonts.into(),
                layout: Rc::new(Cell::new(None)),
                normalized_options,
                select_options,
                primary_label: primary_label.to_string(),
                fallback_label: fallback_label.to_string(),
                remove_label: remove_label.to_string(),
            },
            cx,
        );

        let mut content = settings_preference_rows(palette)
            .when_some(effective_summary, |this, summary| {
                this.child(
                    div()
                        .py_1()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(summary),
                )
            })
            .child(font_rows);

        if terminal {
            let _font_size_label = self.settings.summary().terminal_font_size.to_string();
            content = content
                .child(settings_search_item(
                    "settings.fontSize",
                    appearance_settings_field(
                        palette,
                        self.content_width,
                        t!("settings.fontSize"),
                        None,
                        self.existing_number_input_box("appearance.number.terminal-font-size"),
                    )
                    .into_any_element(),
                    cx,
                ))
                .children(
                    TerminalSpacing::ALL
                        .into_iter()
                        .zip(&self.spacing_sliders)
                        .map(|(field, slider)| {
                            let (key, unit) = match field {
                                TerminalSpacing::LineHeight => ("settings.terminalLineHeight", "×"),
                                TerminalSpacing::LetterSpacing => {
                                    ("settings.terminalLetterSpacing", "px")
                                }
                            };
                            let label = format!("{} ({unit})", t!(key));
                            let control = div()
                                .flex()
                                .w_full()
                                .items_center()
                                .gap_2()
                                .child(
                                    div().flex_1().min_w_0().child(
                                        nyaterm_ui::NyaSlider::new(slider)
                                            .accessibility_label(label.clone())
                                            .tab_stop(true)
                                            .w_full(),
                                    ),
                                )
                                .child(
                                    div()
                                        .w(px(120.))
                                        .flex_none()
                                        .child(self.existing_number_input_box(field.input_id())),
                                )
                                .child(
                                    nyaterm_ui::NyaButton::new(format!("reset-{key}"), "")
                                        .form_control()
                                        .icon("icons/fe/refresh.svg")
                                        .tooltip(t!("settings.resetSpacing"))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.change_terminal_spacing(
                                                field,
                                                field.default_value(),
                                                cx,
                                            );
                                        })),
                                );
                            settings_search_item(
                                key,
                                appearance_settings_field(
                                    palette,
                                    self.content_width,
                                    label,
                                    None,
                                    control,
                                )
                                .into_any_element(),
                                cx,
                            )
                        }),
                )
                .child(settings_search_item(
                    "settings.terminalFontWeight",
                    appearance_settings_field(
                        palette,
                        self.content_width,
                        t!("settings.terminalFontWeight"),
                        None,
                        self.appearance_font_weight_select(false, cx),
                    )
                    .into_any_element(),
                    cx,
                ))
                .child(settings_search_item(
                    "settings.terminalFontWeightBold",
                    appearance_settings_field(
                        palette,
                        self.content_width,
                        t!("settings.terminalFontWeightBold"),
                        None,
                        self.appearance_font_weight_select(true, cx),
                    )
                    .into_any_element(),
                    cx,
                ));
        } else {
            let _font_size_label = self.settings.summary().ui_font_size.to_string();
            content = content.child(settings_search_item(
                "settings.uiFontSize",
                appearance_settings_field(
                    palette,
                    self.content_width,
                    t!("settings.uiFontSize"),
                    None,
                    self.existing_number_input_box("appearance.number.ui-font-size"),
                )
                .into_any_element(),
                cx,
            ));
        }

        settings_search_item(
            if terminal {
                "settings.terminalFontFamily"
            } else {
                "settings.uiFontFamily"
            },
            appearance_form_section_with_action(
                palette,
                title,
                Some(desc.into()),
                add_action,
                content,
            )
            .into_any_element(),
            cx,
        )
    }

    fn appearance_font_stack_rows(
        &mut self,
        presentation: AppearanceFontStackPresentation,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let terminal = presentation.terminal;
        let panel = cx.entity_id();
        let fonts = &presentation.fonts;
        let sortable = fonts.len() > 1;
        let preview = self
            .appearance_font_drag
            .as_ref()
            .filter(|preview| preview.drag.matches_stack(panel, terminal, fonts));
        let mut order: Vec<_> = (0..fonts.len()).collect();
        let dragging = preview.map(|preview| {
            let index = order.remove(preview.drag.index);
            order.insert(preview.slot, index);
            (index, preview.pointer_slot)
        });
        let rows = order
            .into_iter()
            .enumerate()
            .map(|(slot, index)| {
                let dragged = dragging.filter(|(dragged, _)| index == *dragged);
                self.appearance_font_stack_row(&presentation, index, slot, dragged, cx)
            })
            .collect::<Vec<_>>();
        let measured_layout = Rc::clone(&presentation.layout);
        let measured_fonts = Arc::clone(fonts);
        let weak_panel = cx.weak_entity();
        let count = fonts.len();
        let measurement = canvas(
            move |bounds, window, cx| {
                let layout = FontStackLayout::new(bounds, count);
                measured_layout.set(Some(layout));
                let Some(panel) = weak_panel.upgrade() else {
                    return;
                };
                let Some(preview) = panel.read(cx).appearance_font_drag.as_ref() else {
                    return;
                };
                if !preview
                    .drag
                    .matches_stack(panel.entity_id(), terminal, &measured_fonts)
                {
                    return;
                }
                let drag = preview.drag.clone();
                // Scrolling changes the row positions even with a stationary pointer.
                // Apply the measurement after prepaint, outside the panel's render.
                window.defer(cx, move |window, cx| {
                    if !cx.has_active_drag() {
                        return;
                    }
                    panel.update(cx, |panel, cx| {
                        if let Some(preview) = panel.appearance_font_drag.as_mut()
                            && preview.drag.same_gesture(&drag)
                            && preview.update_pointer(layout, window.mouse_position())
                        {
                            cx.notify();
                        }
                    });
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0();
        div()
            .id(SharedString::from(format!(
                "appearance-{}-font-list",
                presentation.kind
            )))
            .relative()
            .min_w_0()
            .when(sortable, |list| {
                let drop_fonts = Arc::clone(fonts);
                let move_fonts = Arc::clone(fonts);
                let drop_layout = Rc::clone(&presentation.layout);
                list.can_drop(move |drag, _, _| {
                    drag.downcast_ref::<AppearanceFontDrag>()
                        .is_some_and(|drag| drag.matches_stack(panel, terminal, &drop_fonts))
                })
                .on_drag_move(cx.listener(
                    move |this, event: &DragMoveEvent<AppearanceFontDrag>, _, cx| {
                        if let Some(preview) = this.appearance_font_drag.as_mut()
                            && preview.drag.matches_stack(panel, terminal, &move_fonts)
                            && preview.drag.same_gesture(event.drag(cx))
                            && preview.update_pointer(
                                FontStackLayout::new(event.bounds, count),
                                event.event.position,
                            )
                        {
                            cx.notify();
                        }
                    },
                ))
                .on_drop(cx.listener(
                    move |this, drag: &AppearanceFontDrag, window, cx| {
                        if let Some(mut preview) = this.appearance_font_drag.take()
                            && preview.drag.same_gesture(drag)
                        {
                            // A quick drag or a scroll need not produce another move event.
                            if let Some(layout) = drop_layout.get() {
                                preview.update_pointer(layout, window.mouse_position());
                            }
                            if preview.slot != drag.index {
                                this.with_app(cx, |app, cx| {
                                    app.reorder_appearance_font_stack(
                                        terminal,
                                        &drag.fonts,
                                        drag.index,
                                        preview.slot,
                                        cx,
                                    );
                                });
                            }
                            cx.notify();
                        }
                    },
                ))
            })
            .child(settings_preference_rows(self.theme_palette()).children(rows))
            .when(sortable, |list| list.child(measurement))
            .into_any_element()
    }

    fn appearance_font_stack_row(
        &mut self,
        presentation: &AppearanceFontStackPresentation,
        index: usize,
        slot: usize,
        dragged: Option<(usize, Option<f32>)>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let family = &presentation.fonts[index];
        let dragging = dragged.is_some();
        let pointer_slot = dragged.and_then(|(_, pointer_slot)| pointer_slot);
        let menu_id = format!("appearance-{}-font-{index}", presentation.kind);
        let select_options = Arc::clone(&presentation.select_options);
        let selected_option = presentation
            .normalized_options
            .get(&normalize_font_family(family))
            .cloned();
        let selected_value = selected_option.unwrap_or_else(|| family.to_owned());
        let availability = self
            .settings
            .font_availability(family, presentation.terminal);
        let placeholder_content = matches!(availability, FontAvailability::Unavailable { .. })
            .then(|| {
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .truncate()
                            .text_color(rgb(palette.text_muted))
                            .child(family.to_owned()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_color(rgb(palette.danger))
                            .child(t!("settings.fontUnavailableSuffix")),
                    )
                    .into_any_element()
            });
        let delete_id = format!("appearance-{}-font-delete-{index}", presentation.kind);
        let terminal = presentation.terminal;
        let delete: AppearanceClickHandler = Box::new(cx.listener(move |this, _, _, cx| {
            this.remove_appearance_font_stack_entry(terminal, index, cx);
        }));
        let row_label = if slot == 0 {
            presentation.primary_label.clone()
        } else {
            format!("{} {slot}", presentation.fallback_label)
        };
        let select = self.font_select_control(
            menu_id,
            select_options,
            Some(selected_value),
            placeholder_content,
            false,
            cx,
        );

        let sortable = presentation.fonts.len() > 1;
        let kind = presentation.kind;
        let row_id = SharedString::from(format!("appearance-{kind}-font-row-{index}"));
        let row = div()
            .id(row_id)
            .py_2()
            .flex()
            .flex_col()
            .gap_2()
            .when(dragging, |row| {
                row.rounded_md()
                    .bg(rgb(palette.surface_elevated))
                    .shadow_sm()
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap_3()
                    .child(
                        div()
                            .min_w(gpui::rems(if sortable { 7.5 } else { 6. }))
                            .h(px(self.ui_metrics().form_control_height()))
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                            .font_weight(FontWeight::NORMAL)
                            .text_color(rgb(palette.text))
                            .when(sortable, |label| {
                                label.child(appearance_font_drag_handle(
                                    presentation,
                                    index,
                                    dragging,
                                    palette,
                                    cx.weak_entity(),
                                ))
                            })
                            .child(row_label),
                    )
                    .child(div().flex_1().min_w(px(220.)).child(select))
                    .child(appearance_icon_button(
                        palette,
                        delete_id,
                        "icons/fe/delete.svg",
                        presentation.remove_label.clone(),
                        delete,
                    )),
            );
        let row = if !sortable {
            row.into_any_element()
        } else {
            let child = if dragging {
                deferred(row).into_any_element()
            } else {
                row.into_any_element()
            };
            let spring = SpringAnimation::new(SpringConfig::new(730., 54., 1.))
                .to(pointer_slot.unwrap_or(slot as f32))
                .with_epsilon(0.005)
                .playback(if pointer_slot.is_some() {
                    SpringPlayback::Completed
                } else {
                    SpringPlayback::Running
                });
            FontRowMotion {
                child,
                offset_in_rows: 0.,
            }
            .with_spring(
                SharedString::from(format!("font-order-{family}")),
                spring,
                move |mut row, position| {
                    row.offset_in_rows = position - slot as f32;
                    row
                },
            )
            .into_any_element()
        };
        div()
            .debug_selector(move || format!("appearance-{kind}-font-row-{slot}"))
            .child(row)
            .into_any_element()
    }

    fn appearance_font_resolution_summary(&self, terminal: bool) -> Option<String> {
        match self.settings.font_catalog_state() {
            FontCatalogLoadState::Unloaded | FontCatalogLoadState::Loading => {
                return Some(t!("settings.fontAvailabilityChecking").to_string());
            }
            FontCatalogLoadState::Failed => {
                return Some(t!("settings.fontCatalogUnavailable").to_string());
            }
            FontCatalogLoadState::Loaded => {}
        }
        let status = self.appearance_font_resolution(terminal)?;
        let configured_families = if terminal {
            configured_appearance_font_stack(
                &self.settings.summary().terminal_font_family,
                "JetBrains Mono",
            )
        } else {
            let raw = if self.settings.summary().ui_font_family.trim().is_empty() {
                self.settings.summary().terminal_font_family.as_str()
            } else {
                self.settings.summary().ui_font_family.as_str()
            };
            configured_appearance_font_stack(raw, "Inter")
        };
        let mut effective_families = configured_families
            .into_iter()
            .filter_map(
                |family| match self.settings.font_availability(&family, terminal) {
                    FontAvailability::Available { resolved_family } => {
                        Some(resolved_family.to_string())
                    }
                    FontAvailability::Internal => Some(family),
                    FontAvailability::Unavailable { .. } | FontAvailability::Checking => None,
                },
            )
            .fold(Vec::<String>::new(), |mut families, family| {
                if !families.iter().any(|existing| {
                    normalize_font_family(existing) == normalize_font_family(&family)
                }) {
                    families.push(family);
                }
                families
            });
        if effective_families.is_empty()
            || matches!(
                status.source,
                FontResolutionSource::PlatformDefault
                    | FontResolutionSource::EmergencyMetricsFallback
            )
        {
            effective_families = vec![status.effective_family];
        }
        Some(
            t!(
                "settings.effectiveFont",
                families = effective_families.join(", ")
            )
            .to_string(),
        )
    }

    fn appearance_font_resolution(&self, terminal: bool) -> Option<FontResolutionStatus> {
        let (raw, fallback, platform_default) = if terminal {
            (
                self.settings.summary().terminal_font_family.as_str(),
                "JetBrains Mono",
                gpui_terminal_font_fallback(),
            )
        } else {
            (
                if self.settings.summary().ui_font_family.trim().is_empty() {
                    self.settings.summary().terminal_font_family.as_str()
                } else {
                    self.settings.summary().ui_font_family.as_str()
                },
                "Inter",
                gpui_ui_font_fallback(),
            )
        };
        let families = configured_appearance_font_stack(raw, fallback);
        self.settings
            .resolve_font_stack(&families, terminal, platform_default)
    }

    pub(super) fn appearance_theme_select(
        &mut self,
        terminal: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = if terminal {
            "appearance-terminal-theme"
        } else {
            "appearance-ui-theme"
        };
        let current = if terminal {
            self.settings
                .summary()
                .terminal_theme
                .as_deref()
                .filter(|theme| !theme.trim().is_empty())
        } else {
            Some(self.settings.summary().theme.as_str())
        };
        let mut options = Vec::new();
        if terminal {
            options.push(NyaSelectOption::new(
                FOLLOW_UI_THEME_VALUE,
                t!("settings.followUiTheme"),
            ));
        }
        for (theme_id, name) in self.settings.theme_options.iter().cloned() {
            options.push(NyaSelectOption::new(theme_id, name));
        }
        let selected = current
            .map(|theme| {
                if theme == "catppuccin" {
                    "catppuccin-mocha"
                } else {
                    theme
                }
            })
            .unwrap_or(FOLLOW_UI_THEME_VALUE)
            .to_string();
        self.select_control(id, options, Some(selected), false, cx)
    }

    fn appearance_contrast_select(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let id = "appearance-minimum-contrast";
        let current = match self.settings.summary().minimum_contrast_ratio.as_str() {
            "3" => "3",
            "4.5" => "4.5",
            "7" => "7",
            "21" => "21",
            _ => "1",
        };
        let label_for = |ratio: &str| match ratio {
            "3" => t!("settings.minimumContrastRatio_3"),
            "4.5" => t!("settings.minimumContrastRatio_4_5"),
            "7" => t!("settings.minimumContrastRatio_7"),
            "21" => t!("settings.minimumContrastRatio_21"),
            _ => t!("settings.minimumContrastRatio_1"),
        };
        let options = ["1", "3", "4.5", "7", "21"]
            .into_iter()
            .map(|ratio| NyaSelectOption::new(ratio, label_for(ratio)))
            .collect();
        self.select_control(id, options, Some(current.to_string()), false, cx)
    }

    fn appearance_background_fit_select(
        &mut self,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = "appearance-background-fit";
        let current = match self.settings.summary().background_image_fit.as_str() {
            "contain" => "contain",
            "stretch" | "fill" => "stretch",
            "tile" => "tile",
            _ => "cover",
        };
        let label_for = |fit: &str| match fit {
            "contain" => t!("settings.backgroundImageFit_contain"),
            "stretch" => t!("settings.backgroundImageFit_stretch"),
            "tile" => t!("settings.backgroundImageFit_tile"),
            _ => t!("settings.backgroundImageFit_cover"),
        };
        let options = ["cover", "contain", "stretch", "tile"]
            .into_iter()
            .map(|fit| NyaSelectOption::new(fit, label_for(fit)))
            .collect();
        self.select_control(id, options, Some(current.to_string()), !enabled, cx)
    }

    fn appearance_font_weight_select(
        &mut self,
        bold: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = if bold {
            "appearance-terminal-font-weight-bold"
        } else {
            "appearance-terminal-font-weight"
        };
        let current = if bold {
            self.settings.summary().terminal_font_weight_bold
        } else {
            self.settings.summary().terminal_font_weight
        };
        let label_for = |weight| match weight {
            300 => t!("settings.fontWeight_300"),
            500 => t!("settings.fontWeight_500"),
            600 => t!("settings.fontWeight_600"),
            700 => t!("settings.fontWeight_700"),
            800 => t!("settings.fontWeight_800"),
            _ => t!("settings.fontWeight_400"),
        };
        let options = [300_u16, 400, 500, 600, 700, 800]
            .into_iter()
            .map(|weight| NyaSelectOption::new(weight.to_string(), label_for(weight)))
            .collect();
        let selected = match current {
            300 => 300,
            500 => 500,
            600 => 600,
            700 => 700,
            800 => 800,
            _ => 400,
        };
        self.select_control(id, options, Some(selected.to_string()), false, cx)
    }

    fn appearance_cursor_style_select(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let id = "appearance-cursor-style";
        let current = match self.settings.summary().cursor_style.as_str() {
            "underline" => "underline",
            "bar" => "bar",
            _ => "block",
        };
        let label_for = |style: &str| match style {
            "underline" => t!("settings.cursorUnderline"),
            "bar" => t!("settings.cursorBar"),
            _ => t!("settings.cursorBlock"),
        };
        let options = ["block", "underline", "bar"]
            .into_iter()
            .map(|style| NyaSelectOption::new(style, label_for(style)))
            .collect();
        self.settings_choice_control(id, options, current, cx)
    }
}

type AppearanceClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

fn appearance_form_section_with_action(
    palette: ThemePalette,
    title: impl Into<SharedString>,
    desc: Option<SharedString>,
    action: impl IntoElement,
    content: impl IntoElement,
) -> impl IntoElement {
    nyaterm_ui::presentation::forms::settings_section_body(
        palette,
        Some(div().child(title.into()).into_any_element()),
        desc,
        Some(action.into_any_element()),
        content.into_any_element(),
        nyaterm_ui::presentation::forms::SettingsSectionStyle::Grouped,
    )
}

fn appearance_settings_field(
    palette: ThemePalette,
    content_width: f32,
    label: impl Into<SharedString>,
    desc: Option<SharedString>,
    control: impl IntoElement,
) -> impl IntoElement {
    settings_preference_row(
        palette,
        content_width,
        label.into(),
        desc,
        control.into_any_element(),
    )
}

fn appearance_icon_text_button(
    palette: ThemePalette,
    id: &'static str,
    icon_path: &'static str,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    nyaterm_ui::NyaButton::new(id, label)
        .form_control()
        .icon(icon_path)
        .text_color(rgb(if icon_path == "icons/fe/delete.svg" {
            palette.danger
        } else {
            palette.text
        }))
        .on_click(on_click)
}

fn appearance_font_drag_handle(
    presentation: &AppearanceFontStackPresentation,
    index: usize,
    dragging: bool,
    palette: ThemePalette,
    panel: WeakEntity<SettingsPanel>,
) -> impl IntoElement {
    let id = SharedString::from(format!(
        "appearance-{}-font-drag-{index}",
        presentation.kind
    ));
    let tooltip = SharedString::from(t!("credentialManager.dragToSort"));
    let drag = AppearanceFontDrag {
        panel: panel.entity_id(),
        terminal: presentation.terminal,
        fonts: Arc::clone(&presentation.fonts),
        index,
    };
    let start_drag = drag.clone();
    let start_panel = panel.clone();
    let layout = Rc::clone(&presentation.layout);
    div()
        .id(id.clone())
        .debug_selector(move || id.to_string())
        .size(px(20.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .hover(move |style| style.bg(rgb(palette.hover)))
        .cursor(if dragging {
            CursorStyle::ClosedHand
        } else {
            CursorStyle::OpenHand
        })
        .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
        .on_drag(drag, move |drag, _, window, cx| {
            window.defer(cx, |window, cx| {
                cx.set_active_drag_cursor_style(CursorStyle::ClosedHand, window);
            });
            let panel = panel.clone();
            let drag = drag.clone();
            cx.new(|cx| {
                // The list renders the lifted row. GPUI releases this view on every drag end.
                cx.on_release(move |_, cx| {
                    let _ = panel.update(cx, |panel, cx| {
                        if panel
                            .appearance_font_drag
                            .as_ref()
                            .is_some_and(|preview| preview.drag.same_gesture(&drag))
                        {
                            panel.appearance_font_drag = None;
                            cx.notify();
                        }
                    });
                })
                .detach();
                Empty
            })
        })
        .can_drag(move |event, window, cx| {
            let Some(layout) = layout.get() else {
                return false;
            };
            // The constructor sees the pointer after it crossed the drag threshold.
            // GPUI supplies the original press here, including after intervening redraws.
            start_panel
                .update(cx, |panel, cx| {
                    let mut preview = AppearanceFontReorderPreview {
                        drag: start_drag.clone(),
                        slot: index,
                        grab_offset: event.position.y - layout.center(index),
                        pointer_slot: None,
                    };
                    preview.update_pointer(layout, window.mouse_position());
                    panel.appearance_font_drag = Some(preview);
                    cx.notify();
                })
                .is_ok()
        })
        .child(mono_icon(
            "icons/drag.svg",
            rgb(if dragging {
                palette.primary
            } else {
                palette.text_muted
            })
            .into(),
            14.,
        ))
}

fn appearance_icon_button(
    palette: ThemePalette,
    id: String,
    icon_path: &'static str,
    tooltip: impl Into<SharedString>,
    on_click: AppearanceClickHandler,
) -> impl IntoElement {
    nyaterm_ui::NyaButton::new(id, "")
        .form_control()
        .icon(icon_path)
        .text_color(rgb(palette.danger))
        .tooltip(tooltip)
        .on_click(on_click)
}
