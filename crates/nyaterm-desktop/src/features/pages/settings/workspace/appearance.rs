mod font_row_motion;

use crate::features::pages::settings::global_search::item as settings_search_item;
use crate::features::pages::settings::settings_preference_rows;
use crate::features::pages::settings::settings_preference_toggle_row;
use std::collections::HashMap;
use std::sync::Arc;

use rust_i18n::t;

use gpui::{
    AnimationExt, AnyElement, App, ClickEvent, Context, CursorStyle, DragMoveEvent, Empty,
    EntityId, FontWeight, IntoElement, Pixels, SharedString, SpringAnimation, SpringConfig,
    SpringPlayback, WeakEntity, Window, deferred, div, prelude::*, px, rgb,
};
use nyaterm_ui::{NyaSelectOption, NyaTooltip, icons::mono_icon};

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
use font_row_motion::{FontRowMotion, font_row_pitch};

struct AppearanceFontStackPresentation {
    terminal: bool,
    kind: &'static str,
    fonts: Arc<[String]>,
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
    started_y: Pixels,
    grab_offset: Option<Pixels>,
    pointer_slot: Option<f32>,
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
                                            .text_size(px(11.))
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
                        .text_size(px(11.))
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
        div()
            .id(SharedString::from(format!(
                "appearance-{}-font-list",
                presentation.kind
            )))
            .min_w_0()
            .when(sortable, |list| {
                let drop_fonts = Arc::clone(fonts);
                list.can_drop(move |drag, _, _| {
                    drag.downcast_ref::<AppearanceFontDrag>()
                        .is_some_and(|drag| drag.matches_stack(panel, terminal, &drop_fonts))
                })
                .on_drag_move(cx.listener(
                    move |this, event: &DragMoveEvent<AppearanceFontDrag>, _, cx| {
                        if !event.bounds.contains(&event.event.position)
                            && let Some(preview) = this.appearance_font_drag.as_mut()
                            && preview.drag.terminal == terminal
                            && preview.drag.same_gesture(event.drag(cx))
                            && (preview.pointer_slot.is_some()
                                || preview.slot != preview.drag.index)
                        {
                            preview.slot = preview.drag.index;
                            preview.pointer_slot = None;
                            cx.notify();
                        }
                    },
                ))
                .on_drop(cx.listener(
                    move |this, drag: &AppearanceFontDrag, _, cx| {
                        if let Some(preview) = this.appearance_font_drag.take()
                            && preview.drag.same_gesture(drag)
                        {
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
                            .w(px(if sortable { 120. } else { 96. }))
                            .h(px(self.ui_metrics().form_control_height()))
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_size(px(11.))
                            .font_weight(FontWeight(500.))
                            .text_color(rgb(palette.text_muted))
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
            .when(sortable, |row| {
                let fonts = Arc::clone(&presentation.fonts);
                let panel = cx.entity_id();
                row.on_drag_move(cx.listener(
                    move |this, event: &DragMoveEvent<AppearanceFontDrag>, _, cx| {
                        let y = event.event.position.y;
                        if !event.bounds.contains(&event.event.position) {
                            return;
                        }
                        let drag = event.drag(cx);
                        let Some(preview) = this.appearance_font_drag.as_mut() else {
                            return;
                        };
                        if !drag.matches_stack(panel, terminal, &fonts)
                            || !preview.drag.same_gesture(drag)
                        {
                            return;
                        }
                        let midpoint = event.bounds.center().y;
                        let pitch = font_row_pitch(event.bounds.size.height);
                        let anchor = *preview.grab_offset.get_or_insert_with(|| {
                            let source_center =
                                midpoint + pitch * (drag.index as f32 - slot as f32);
                            preview.started_y - source_center
                        });
                        let pointer_slot = (slot as f32
                            + f32::from(y - midpoint - anchor) / f32::from(pitch))
                        .clamp(0., (fonts.len() - 1) as f32);
                        let next = if slot > preview.slot && y < midpoint {
                            slot - 1
                        } else if slot < preview.slot && y > midpoint {
                            slot + 1
                        } else {
                            slot
                        };
                        if next != preview.slot || preview.pointer_slot != Some(pointer_slot) {
                            preview.slot = next;
                            preview.pointer_slot = Some(pointer_slot);
                            cx.notify();
                        }
                    },
                ))
            })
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
        .on_drag(
            AppearanceFontDrag {
                panel: panel.entity_id(),
                terminal: presentation.terminal,
                fonts: Arc::clone(&presentation.fonts),
                index,
            },
            move |drag, _, window, cx| {
                let started_y = window.mouse_position().y;
                let _ = panel.update(cx, |panel, cx| {
                    panel.appearance_font_drag = Some(AppearanceFontReorderPreview {
                        drag: drag.clone(),
                        slot: drag.index,
                        started_y,
                        grab_offset: None,
                        pointer_slot: None,
                    });
                    cx.notify();
                });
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
            },
        )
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
