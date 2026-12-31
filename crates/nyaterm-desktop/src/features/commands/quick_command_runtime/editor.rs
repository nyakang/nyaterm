use nyaterm_core::quick_command_script::QuickCommandTextMode;
use nyaterm_i18n::t;

use gpui::{App, AppContext as _, Context, Entity, EntityId};
use nyaterm_core::{QuickCommand, QuickCommandCategory, uuid};
use nyaterm_store::StoreDomain;

use crate::shortcuts::{CommandShortcutTarget, ShortcutBinding, validate_command_shortcut};

use super::helpers::{unix_millis_now, validated_quick_command_text};

use crate::features::{
    NyaTermApp,
    formatting::non_empty_string,
    local_form::{AppearanceChanged, FormAppearance},
    panels::quick_command_editor_overlay::{
        QuickCommandEditorPanel, QuickEditorRequest, state::QuickEditorState,
    },
};
use crate::models::{QuickCommandEditorField, QuickCommandEditorState};

impl NyaTermApp {
    pub(in crate::features) fn start_quick_editor(
        &mut self,
        draft: QuickCommandEditorState,
        native: bool,
        cx: &mut Context<Self>,
    ) -> Entity<QuickCommandEditorPanel> {
        if let Some(panel) = self.commands.quick_editor() {
            return panel.clone();
        }
        let appearance = FormAppearance::from_app(self);
        let inline_colors = (
            self.shell_surface_color(appearance.palette.bg),
            self.shell_surface_color(appearance.palette.surface),
        );
        let panel = cx.new(|cx| QuickCommandEditorPanel {
            state: QuickEditorState::new(
                draft,
                self.commands.quick_command_categories().to_vec(),
                cx,
            ),
            native,
            appearance,
            inline_colors,
            form: Default::default(),
            #[cfg(test)]
            renders: 0,
        });
        let events = cx.subscribe(&panel, Self::on_quick_editor_request);
        self.commands.attach_quick_editor(panel.clone(), events);
        panel
    }

    pub(in crate::features) fn sync_quick_editor_appearance(&self, cx: &mut App) {
        let Some(panel) = self.commands.quick_editor() else {
            return;
        };
        let appearance = FormAppearance::from_app(self);
        let inline_colors = (
            self.shell_surface_color(appearance.palette.bg),
            self.shell_surface_color(appearance.palette.surface),
        );
        if panel.read(cx).appearance != appearance || panel.read(cx).inline_colors != inline_colors
        {
            panel.update(cx, |panel, cx| {
                panel.appearance = appearance;
                panel.inline_colors = inline_colors;
                cx.emit(AppearanceChanged);
                cx.notify();
            });
        }
    }

    fn on_quick_editor_request(
        &mut self,
        panel: Entity<QuickCommandEditorPanel>,
        request: &QuickEditorRequest,
        cx: &mut Context<Self>,
    ) {
        if self.commands.quick_editor() != Some(&panel) {
            return;
        }
        match request {
            QuickEditorRequest::Close => self.close_quick_command_editor(cx),
            QuickEditorRequest::ValidateShortcut(shortcut) => {
                let draft = &panel.read(cx).state.draft;
                let id = draft
                    .original
                    .as_ref()
                    .map(|command| command.id.as_str())
                    .unwrap_or_default();
                let result = self.validate_quick_shortcut(id, shortcut);
                panel.update(cx, |panel, cx| {
                    match result {
                        Ok(binding) => {
                            panel.state.apply_quick_editor_input(
                                QuickCommandEditorField::Shortcut,
                                binding.canonical(),
                            );
                        }
                        Err(error) => panel
                            .state
                            .set_quick_editor_error(error, Some(QuickCommandEditorField::Shortcut)),
                    }
                    cx.notify();
                });
            }
            QuickEditorRequest::Save {
                generation,
                command,
                category_draft,
            } => {
                self.save_quick_command(panel.entity_id(), *generation, command, category_draft, cx)
            }
        }
    }

    fn finish_quick_save(
        &mut self,
        origin: EntityId,
        generation: u64,
        error: Option<(String, Option<QuickCommandEditorField>)>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(panel) = self
            .commands
            .quick_editor()
            .filter(|p| p.entity_id() == origin)
        else {
            return false;
        };
        panel.update(cx, |panel, cx| {
            if !panel.state.finish_quick_editor_save(generation) {
                return false;
            }
            if let Some((error, field)) = error {
                panel.state.set_quick_editor_error(error, field);
            }
            cx.notify();
            true
        })
    }

    fn save_quick_command(
        &mut self,
        origin: EntityId,
        save_generation: u64,
        command: &QuickCommand,
        category_draft: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(shortcut) = &command.shortcut
            && let Err(error) = self.validate_quick_shortcut(&command.id, shortcut)
        {
            self.finish_quick_save(
                origin,
                save_generation,
                Some((error, Some(QuickCommandEditorField::Shortcut))),
                cx,
            );
            return;
        }
        let categories = self.commands.quick_command_categories();
        let category_draft = category_draft.trim();
        let (category_id, new_category) = if category_draft.is_empty() {
            (
                command
                    .category_id
                    .clone()
                    .filter(|id| categories.iter().any(|c| &c.id == id)),
                None,
            )
        } else if let Some(existing) = categories
            .iter()
            .find(|category| category.name.eq_ignore_ascii_case(category_draft))
        {
            (Some(existing.id.clone()), None)
        } else {
            let category = QuickCommandCategory {
                id: format!("quick-category-{}", uuid()),
                name: category_draft.to_owned(),
                parent_id: None,
                sort_order: categories
                    .iter()
                    .filter(|category| category.parent_id.is_none())
                    .map(|category| category.sort_order)
                    .max()
                    .unwrap_or(-1)
                    .saturating_add(1),
            };
            (Some(category.id.clone()), Some(category))
        };
        let mut command = command.clone();
        command.category_id = category_id;
        let label = command.label.clone();
        let saved_category_id = command.category_id.clone();
        let saved_pinned = command.pinned.unwrap_or_default();
        let submitted = self.submit_store_request(
            0,
            nyaterm_store::store_mutation(StoreDomain::Commands, move |store| {
                store.upsert_quick_command(command, new_category)
            }),
            move |this, event, cx| {
                match event.outcome {
                    Ok(config) => {
                        this.replace_quick_command_catalog(config.commands, config.categories, cx);
                        if this.commands.quick_view_mode().is_sidebar() {
                            let target_group = saved_category_id
                                .as_deref()
                                .unwrap_or("uncategorized")
                                .to_string();
                            let mut expanded_changed =
                                this.commands.expand_quick_sidebar_category(target_group);
                            if saved_pinned {
                                expanded_changed |= this
                                    .commands
                                    .expand_quick_sidebar_category("__pinned__".to_string());
                            }
                            if expanded_changed {
                                this.save_quick_command_ui_settings(cx);
                            }
                        }
                        if this.finish_quick_save(origin, save_generation, None, cx) {
                            this.close_quick_command_editor(cx);
                        }
                        this.settings
                            .update_store_status(format!("quick command '{label}' saved"), true);
                    }
                    Err(error) => {
                        this.finish_quick_save(
                            origin,
                            save_generation,
                            Some((error.to_string(), None)),
                            cx,
                        );
                        this.settings.update_store_status(
                            format!("quick command save failed: {error}"),
                            false,
                        );
                    }
                }
                this.shell
                    .set_status(this.settings.store_status().message.to_string());
                cx.notify();
            },
            cx,
        );
        if !submitted {
            self.finish_quick_save(origin, save_generation, None, cx);
        }
        cx.notify();
    }

    fn validate_quick_shortcut(&self, id: &str, shortcut: &str) -> Result<ShortcutBinding, String> {
        validate_command_shortcut(
            shortcut,
            &CommandShortcutTarget::QuickCommand(id.to_string()),
            self.commands.quick_commands(),
            &self.commands.macros.catalog,
            &self.settings.summary().keybindings,
        )
    }
}

impl QuickCommandEditorState {
    pub(in crate::features) fn command_placeholder(&self) -> std::borrow::Cow<'static, str> {
        match self.text_mode {
            QuickCommandTextMode::Literal => t!("quickCommands.rawCommandPlaceholder"),
            QuickCommandTextMode::Plain => t!("quickCommands.plainCommandPlaceholder"),
            QuickCommandTextMode::Script if self.execution_mode == "segmented" => {
                t!("quickCommands.segmentedCommandPlaceholder")
            }
            QuickCommandTextMode::Script => t!("quickCommands.commandPlaceholder"),
        }
    }

    /// Resolve only values owned by the draft. Category creation and shortcut
    /// collisions depend on the live workspace catalogs at submission time.
    pub(in crate::features) fn prepare_quick_command(
        &self,
    ) -> Result<QuickCommand, (String, Option<QuickCommandEditorField>)> {
        if let Some(send) = self
            .original
            .as_ref()
            .and_then(|command| command.segmented_send.as_ref())
        {
            send.validate().map_err(|error| (error, None))?;
        }
        let label = self.label.trim().to_owned();
        if label.is_empty() {
            return Err((
                t!("quickCommands.errorLabelRequired").into_owned(),
                Some(QuickCommandEditorField::Label),
            ));
        }
        let command_text = validated_quick_command_text(&self.command).ok_or_else(|| {
            (
                t!("quickCommands.errorCommandRequired").into_owned(),
                Some(QuickCommandEditorField::Command),
            )
        })?;
        let shortcut = self.shortcut.trim().to_owned();
        let segmented_send = if self.execution_mode == "segmented" {
            let Some(interval_ms) =
                super::helpers::parse_segmented_send_interval(&self.segmented_send_interval_input)
            else {
                return Err((
                    t!("quickCommands.errorSegmentedIntervalInvalid").into_owned(),
                    Some(QuickCommandEditorField::SegmentedInterval),
                ));
            };
            Some(nyaterm_core::QuickCommandSegmentedSend {
                mode: self.segmented_send_mode,
                interval_ms,
                extra: self
                    .original
                    .as_ref()
                    .and_then(|command| command.segmented_send.as_ref())
                    .map(|send| send.extra.clone())
                    .unwrap_or_default(),
                ..Default::default()
            })
        } else {
            None
        };

        let now = unix_millis_now();
        let original = &self.original;
        Ok(QuickCommand {
            id: original
                .as_ref()
                .map(|command| command.id.clone())
                .unwrap_or_else(|| format!("qc-{}", uuid())),
            label,
            command: command_text,
            shortcut: (!shortcut.is_empty()).then_some(shortcut),
            category_id: self.category_id.clone(),
            description: non_empty_string(self.description.clone()),
            color_tag: self.color_tag.clone(),
            icon_tag: self.icon_tag.clone(),
            pinned: self.pinned.then_some(true),
            execution_mode: Some(if segmented_send.is_some() {
                "append".to_string()
            } else {
                self.execution_mode.clone()
            }),
            segmented_send,
            raw_send: (self.text_mode != QuickCommandTextMode::Script).then_some(true),
            normalize_newlines: (self.text_mode == QuickCommandTextMode::Plain).then_some(true),
            source: original.as_ref().and_then(|command| command.source.clone()),
            risk_level: original
                .as_ref()
                .and_then(|command| command.risk_level.clone()),
            updated_at: Some(now),
            created_at: original
                .as_ref()
                .and_then(|command| command.created_at)
                .or(Some(now)),
            use_count: original.as_ref().and_then(|command| command.use_count),
            sort_order: original.as_ref().and_then(|command| command.sort_order),
            extra: original
                .as_ref()
                .map(|command| command.extra.clone())
                .unwrap_or_default(),
        })
    }
}
