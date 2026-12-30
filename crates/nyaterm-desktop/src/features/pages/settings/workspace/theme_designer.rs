use std::rc::Rc;

use gpui::{
    AnyElement, AppContext as _, Context, Entity, IntoElement, Rgba, Subscription, Window, div,
    rgba,
};
use nyaterm_core::themes::{COLOR_FIELDS, parse_color};
use nyaterm_settings_gpui::theme_designer::{
    ThemeDesignerAction, ThemeDesignerProps, ThemeIntent, render_theme_designer,
    theme_designer_entry_button,
};
use nyaterm_ui::{NyaColorPickerEvent, NyaColorPickerState};

use crate::features::pages::settings::panel::SettingsPanel;

#[derive(Default)]
pub(in crate::features::pages::settings) struct ThemePickerControls {
    fields: std::collections::HashMap<String, (Entity<NyaColorPickerState>, Subscription, String)>,
}

impl SettingsPanel {
    /// Called from a deferred snapshot update, never from rendering.
    pub(in crate::features::pages::settings) fn sync_theme_picker_controls(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &self.settings.theme_designer;
        let Some(theme) = state
            .draft
            .as_ref()
            .filter(|_| state.open && state.editable())
        else {
            self.theme_picker_controls.fields.clear();
            return;
        };
        let mut values = vec![("swatch".to_string(), theme.swatch.clone(), false)];
        values.extend(
            COLOR_FIELDS
                .iter()
                .map(|f| (f.path().to_string(), theme.color(*f).to_string(), f.alpha())),
        );
        let mut changed = false;
        for (path, value, alpha) in values {
            let Some(bytes) = parse_color(&value) else {
                continue;
            };
            let color = rgba(u32::from_be_bytes(bytes));
            if let Some((picker, _, previous)) = self.theme_picker_controls.fields.get_mut(&path) {
                if *previous != value {
                    picker.update(cx, |picker, cx| picker.set_value(color, window, cx));
                    *previous = value;
                    changed = true;
                }
                continue;
            }
            let picker = cx.new(|cx| NyaColorPickerState::new(window, cx).default_value(color));
            let field = path.clone();
            let subscription = cx.subscribe(&picker, move |panel, _, event, cx| {
                let NyaColorPickerEvent::Change(Some(color)) = event else {
                    return;
                };
                let c = Rgba::from(*color);
                let channel = |v: f32| (v * 255.).round().clamp(0., 255.) as u8;
                let value = if alpha {
                    format!(
                        "rgba({}, {}, {}, {:.4})",
                        channel(c.r),
                        channel(c.g),
                        channel(c.b),
                        c.a
                    )
                } else {
                    format!(
                        "#{:02x}{:02x}{:02x}",
                        channel(c.r),
                        channel(c.g),
                        channel(c.b)
                    )
                };
                panel.with_app(cx, |app, cx| {
                    app.edit_theme_designer(&field, value, cx);
                    app.sync_theme_designer_inputs_preserving_focus(cx);
                });
            });
            self.theme_picker_controls
                .fields
                .insert(path, (picker, subscription, value));
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    /// The Appearance page's entry point into the theme manager.
    pub(in crate::features::pages::settings) fn theme_designer_entry_button(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let panel = cx.entity().downgrade();
        theme_designer_entry_button(self.settings.theme_designer.restore_focus, move |_, cx| {
            let _ = panel.update(cx, |panel, cx| {
                panel.with_app(cx, |app, cx| {
                    app.theme_designer_action(ThemeIntent::Toggle, cx)
                });
            });
        })
    }

    pub(in crate::features::pages::settings) fn theme_designer_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let panel = cx.entity().downgrade();
        let on_action = Rc::new(
            move |action: ThemeDesignerAction, window: &mut Window, cx: &mut gpui::App| {
                let _ = panel.update(cx, |panel, cx| match action {
                    ThemeDesignerAction::Intent(intent) => {
                        panel.with_app(cx, |app, cx| app.theme_designer_action(intent, cx));
                    }
                    ThemeDesignerAction::CopyAndFocusName(source) => {
                        panel.with_app(cx, |app, cx| {
                            app.theme_designer_action(ThemeIntent::Copy(source), cx);
                            app.focus_text_input_if_present("theme.designer.name", window, cx);
                        });
                    }
                    ThemeDesignerAction::Save(target) => {
                        panel.with_app(cx, |app, cx| app.save_theme_designer(target, cx));
                    }
                    ThemeDesignerAction::Export => {
                        panel.with_app(cx, |app, cx| app.export_theme_designer(cx));
                    }
                    ThemeDesignerAction::Discard => {
                        panel.with_app(cx, |app, cx| app.discard_theme_designer(cx));
                    }
                    ThemeDesignerAction::SetTerminalTab(terminal) => {
                        panel.with_app(cx, |app, cx| {
                            app.settings.theme_designer_mut().terminal_tab = terminal;
                            app.request_settings_panel_refresh(cx);
                        });
                    }
                    ThemeDesignerAction::ResolvePending(choice) => {
                        panel
                            .with_app(cx, |app, cx| app.resolve_theme_designer_pending(choice, cx));
                    }
                    ThemeDesignerAction::CancelDeleteConfirmation => {
                        panel.with_app(cx, |app, cx| {
                            app.settings.theme_designer_mut().delete_confirmation = false;
                            app.request_settings_panel_refresh(cx);
                        });
                    }
                    ThemeDesignerAction::ConfirmDelete => {
                        panel.with_app(cx, |app, cx| app.confirm_theme_delete(cx));
                    }
                    ThemeDesignerAction::CancelCloseConfirmation => {
                        panel.with_app(cx, |app, cx| {
                            app.settings.theme_designer_mut().close_confirmation = false;
                            app.request_settings_panel_refresh(cx);
                        });
                    }
                    ThemeDesignerAction::DiscardSettingsAndClose => {
                        panel.with_app(cx, |app, cx| app.cancel_settings(cx));
                    }
                });
            },
        );

        let color_picker = |field: &str| {
            self.theme_picker_controls
                .fields
                .get(field)
                .map(|(picker, _, _)| picker.clone())
        };
        let text_input = |field: &str| {
            let id = format!("theme.designer.{field}");
            if self.existing_text_input(&id).is_some() {
                self.existing_text_input_box(id, false)
            } else {
                div().into_any_element()
            }
        };

        render_theme_designer(ThemeDesignerProps {
            state: &self.settings.theme_designer,
            chrome: self.settings_chrome(),
            pane_width: self.pane_width,
            effective_theme: self.settings.effective_theme.as_ref(),
            terminal_theme: self.settings.summary().terminal_theme.as_deref(),
            custom_themes: &self.settings.summary().custom_themes,
            diagnostics: &self.settings.theme_diagnostics,
            code_font_family: crate::features::shell::gpui_code_font_family().into(),
            color_picker: &color_picker,
            text_input: &text_input,
            on_action,
        })
    }
}
