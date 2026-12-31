use nyaterm_i18n::t;
use nyaterm_settings_gpui::shortcuts::{ShortcutAction, ShortcutRow};

use gpui::{Context, FontWeight, IntoElement, KeyDownEvent, div, prelude::*, rgb};
use nyaterm_ui::{NyaKbd, NyaSearchInput};

use crate::features::pages::settings::panel::SettingsPanel;
use crate::features::pages::settings::settings_button;
use crate::features::settings::KeybindingRecordingMode;
use crate::shortcuts::{
    SHORTCUT_CATEGORIES, SHORTCUT_REGISTRY, ShortcutCategory, ShortcutDefinition,
    ShortcutDiagnosticKind, ShortcutNativeStatus, compact_indexed_hotkey_keystrokes_for_display,
    conflicting_shortcut, format_hotkey_for_display, hotkey_keystrokes_for_display,
    shortcut_keys_for,
};

use super::super::{settings_form_section, settings_preference_rows};

impl SettingsPanel {
    pub(in crate::features) fn keybindings_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let overrides = self
            .settings
            .summary()
            .keybindings
            .keys()
            .filter(|id| crate::shortcuts::ShortcutId::parse(id).is_some())
            .count();
        let resolved =
            crate::shortcuts::ResolvedKeymap::resolve(&self.settings.summary().keybindings);
        let search = self.settings.keybinding_presentation().search_draft;
        let Some(search_field) = self.existing_text_input("settings.keybindings.search") else {
            debug_assert!(false, "the keybindings search input was never built");
            return div().into_any_element();
        };
        let mut groups = div().flex().flex_col().gap_6();
        for category in SHORTCUT_CATEGORIES {
            groups = groups.child(self.shortcut_category_group(category, &search, &resolved, cx));
        }

        div()
            .id("settings-keybindings-panel")
            .flex()
            .flex_col()
            .gap_3()
            .track_focus(self.settings.keybinding_focus())
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                this.handle_keybinding_key_down(event, cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div().min_w_0().flex_1().child(
                            NyaSearchInput::new("settings-keybindings-search", &search_field)
                                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                                    if event.keystroke.key == "escape" {
                                        cx.stop_propagation();
                                        this.clear_keybinding_search(cx);
                                    }
                                })),
                        ),
                    )
                    .when(overrides > 0, |this| {
                        this.child(settings_button(
                            "keybindings-reset-all",
                            t!("settings.keybindingsResetAll"),
                            cx.listener(|this, _, _, cx| {
                                this.reset_all_keybindings(cx);
                            }),
                        ))
                    }),
            )
            .child(groups)
            .into_any_element()
    }

    pub(in crate::features) fn shortcut_category_group(
        &mut self,
        category: ShortcutCategory,
        search: &str,
        resolved: &crate::shortcuts::ResolvedKeymap,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let needle = search.trim().to_ascii_lowercase();
        let keybindings = &self.settings.summary().keybindings;
        let shortcuts = SHORTCUT_REGISTRY
            .iter()
            .filter(|shortcut| shortcut.category == category)
            .filter(|shortcut| {
                if needle.is_empty() {
                    return true;
                }
                let keys = shortcut_keys_for(shortcut.id.as_str(), keybindings)
                    .unwrap_or_else(|| shortcut.default_keys());
                let display = if keys.is_empty() && keybindings.contains_key(shortcut.id.as_str()) {
                    t!("settings.keybindingsDisabled").into_owned()
                } else {
                    format_hotkey_for_display(&keys)
                };
                t!(shortcut.label_key)
                    .to_ascii_lowercase()
                    .contains(&needle)
                    || shortcut.id.as_str().to_ascii_lowercase().contains(&needle)
                    || display.to_ascii_lowercase().contains(&needle)
                    || keys.to_ascii_lowercase().contains(&needle)
            })
            .collect::<Vec<_>>();
        if !needle.is_empty() && shortcuts.is_empty() {
            return div().into_any_element();
        }
        let mut rows = settings_preference_rows(palette);
        for shortcut in shortcuts {
            rows = rows.child(self.shortcut_registry_row(shortcut, resolved, cx));
        }

        settings_form_section(palette, Some(t!(category.label_key())), None, rows)
            .into_any_element()
    }

    pub(in crate::features) fn shortcut_registry_row(
        &mut self,
        shortcut: &'static ShortcutDefinition,
        resolved: &crate::shortcuts::ResolvedKeymap,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let _registry_metadata = (
            shortcut.note,
            match shortcut.native_status {
                ShortcutNativeStatus::Supported => "supported",
                ShortcutNativeStatus::Partial => "partial",
                ShortcutNativeStatus::Contextual => "contextual",
            },
        );
        let is_custom = self
            .settings
            .summary()
            .keybindings
            .contains_key(shortcut.id.as_str());
        let interaction = self.settings.keybinding_presentation();
        let recording = interaction
            .recording
            .filter(|recording| recording.shortcut_id == shortcut.id);
        let recording_mode = recording.map(|recording| recording.mode);
        let is_recording = recording_mode.is_some();
        let is_adding = recording_mode == Some(KeybindingRecordingMode::Append);
        let overrides = &self.settings.summary().keybindings;
        let pending = interaction.pending_binding.as_ref();
        let missing_addition = is_adding && pending.is_none();
        let effective_keys = shortcut_keys_for(shortcut.id.as_str(), overrides)
            .unwrap_or_else(|| shortcut.default_keys());
        let is_disabled = is_custom && effective_keys.is_empty();
        let candidate = recording
            .zip(pending)
            .map(|(recording, binding)| recording.candidate(binding, overrides));
        let conflict_message = |id: crate::shortcuts::ShortcutId| {
            t!(
                "settings.keybindingsConflict",
                name = t!(id.definition().label_key)
            )
            .into_owned()
        };
        let issue = match candidate.as_ref() {
            Some(Ok(Some(binding))) => {
                conflicting_shortcut(binding, shortcut.id, overrides).map(conflict_message)
            }
            Some(Ok(None)) => Some(t!("settings.keybindingsDuplicate").into_owned()),
            Some(Err(_)) => Some(t!("settings.keybindingsInvalid").into_owned()),
            None if is_recording => None,
            None => resolved
                .diagnostic(shortcut.id)
                .map(|diagnostic| match diagnostic {
                    ShortcutDiagnosticKind::Invalid(_) => {
                        t!("settings.keybindingsInvalid").into_owned()
                    }
                    ShortcutDiagnosticKind::Conflict(id) => conflict_message(*id),
                }),
        };
        let shortcut_id = shortcut.id;
        let is_switch_to = shortcut_id == crate::shortcuts::ShortcutId::SwitchToTab;
        let preview = match candidate {
            Some(Ok(Some(binding)))
                if shortcut_id == crate::shortcuts::ShortcutId::TerminalCopy =>
            {
                // Show the runtime copy fallback without adding it to the saved binding.
                let mut preview = overrides.clone();
                preview.insert(shortcut_id.as_str().to_owned(), binding.canonical());
                shortcut_keys_for(shortcut_id.as_str(), &preview)
            }
            Some(Ok(Some(binding))) => Some(binding.canonical()),
            _ => None,
        };
        let displayed_keys = match recording_mode {
            Some(KeybindingRecordingMode::Replace) => preview.as_deref(),
            _ => Some(preview.as_deref().unwrap_or(&effective_keys)),
        };
        let key_strokes = displayed_keys
            .and_then(hotkey_keystrokes_for_display)
            .map(|strokes| {
                if is_switch_to && (!is_recording || is_adding) {
                    compact_indexed_hotkey_keystrokes_for_display(strokes)
                } else {
                    strokes
                }
            });
        let key_color = if issue.is_some() {
            rgb(palette.danger)
        } else if is_recording {
            rgb(palette.link)
        } else {
            rgb(palette.text_muted)
        };
        let key_border = if issue.is_some() {
            rgb(palette.danger)
        } else if is_recording {
            rgb(0x388bfd)
        } else {
            rgb(palette.border)
        };
        let mut key_display = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap_1();
        if let Some(key_strokes) = key_strokes {
            for (index, stroke) in key_strokes.into_iter().enumerate() {
                if index > 0 {
                    key_display = key_display.child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child("/"),
                    );
                }
                key_display = key_display.child(
                    NyaKbd::new(stroke)
                        .outline()
                        .border_color(key_border)
                        .text_color(key_color),
                );
            }
        } else {
            let label = match displayed_keys {
                None => t!("settings.keybindingsRecording").into_owned(),
                Some("") if is_disabled => t!("settings.keybindingsDisabled").into_owned(),
                Some(keys) => format_hotkey_for_display(keys),
            };
            key_display = key_display.child(
                div()
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .font_weight(FontWeight(600.))
                    .text_color(key_color)
                    .child(label),
            );
        }
        let invalid_override = matches!(
            resolved.diagnostic(shortcut_id),
            Some(ShortcutDiagnosticKind::Invalid(_))
        );

        let row = ShortcutRow {
            id: shortcut_id.as_str(),
            label_key: shortcut.label_key,
            key_display: key_display.into_any_element(),
            issue,
            is_recording,
            is_custom,
            is_disabled,
            missing_addition,
            invalid_override,
            is_switch_to,
        }
        .render(
            palette,
            self.content_width,
            cx.listener(move |this, action, window, cx| match action {
                ShortcutAction::Confirm => {
                    this.confirm_keybinding_recording(cx);
                }
                ShortcutAction::Cancel => {
                    this.cancel_keybinding_recording(cx);
                }
                ShortcutAction::Replace => {
                    this.start_keybinding_recording(
                        shortcut_id,
                        KeybindingRecordingMode::Replace,
                        window,
                        cx,
                    );
                }
                ShortcutAction::Append => {
                    this.start_keybinding_recording(
                        shortcut_id,
                        KeybindingRecordingMode::Append,
                        window,
                        cx,
                    );
                }
                ShortcutAction::Reset => {
                    this.reset_keybinding(shortcut_id, cx);
                }
            }),
        );
        super::super::global_search::item(shortcut.label_key, row, cx)
    }
}
