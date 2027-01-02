use nyaterm_ui::visual::radius;
use std::sync::Arc;

use nyaterm_i18n::t;

use gpui::{
    Context, Entity, FontWeight, IntoElement, MouseButton, ScrollHandle, SharedString,
    Subscription, WeakEntity, Window, div, prelude::*, px, rgb,
};
use nyaterm_core::{
    AgentCommandExecutionMode, AiAgentKind, AiCommandCard, AiMessage, AiModelConfigItem,
    AiReasoningEffort, AiSession,
};
use nyaterm_ui::NyaScrollable;
use nyaterm_ui::chat::{NyaMessageScroller, NyaMessageScrollerState};

use crate::features::NyaTermApp;
use crate::features::capability_runtime::approvals::NativeCapabilityApproval;
use crate::features::formatting::short_id;
use crate::features::view_widgets::tab_menu_separator;
use crate::models::{AiDetectedErrorState, SettingsTab};
use crate::theme::ThemePalette;

use super::presentation::AiResponsePhase;

mod actions;
mod activity;
mod approvals;
pub(super) mod attachments;
mod codex;
mod command_syntax;
mod components;
mod composer;
mod content;
mod context_bar;
mod execution;
pub(super) mod harness;
mod header;
pub(super) mod layout;
mod messages;
mod permissions;
mod reasoning;
mod snapshot;
mod texts;
mod tool_call;
mod transcript;

use layout::{AiComposerLayout, AiPanelLayout, COMPOSER_HEIGHT_MAX};
use transcript::{AiTranscriptRow, transcript_update};

/// Handle id shared by the snapshot chrome flags and the shell's delayed-hover
/// machinery, which lives on the app rather than inside this entity.
pub(in crate::features) const AI_COMPOSER_RESIZE_HANDLE_ID: &str = "ai-composer-height-resize";

use nyaterm_ai_gpui::panel as views;
pub(in crate::features) use nyaterm_ai_gpui::panel::{
    AiMentionCandidate, AiModelChoice, AiPanelChrome,
};
#[derive(Clone)]
pub(in crate::features) struct AiTargetSession {
    pub session_id: String,
    pub label: String,
}

pub(in crate::features) use nyaterm_ai_gpui::transcript::AiAgentStepPresentation;

#[derive(Clone)]
pub(in crate::features) struct AiPanelSnapshot {
    pub window_pending_count: usize,
    index: Arc<nyaterm_ai_gpui::transcript::TranscriptIndex>,
    pub native_run: Option<super::state::harness::NativeRunView>,
    pub native_approvals: Arc<[NativeCapabilityApproval]>,
    pub acp_approvals: Arc<[nyaterm_core::ai::external_agents::AcpPermissionView]>,
    acp_questions: Option<super::state::acp::QuestionView>,
    pub native_questionnaire: Option<Entity<nyaterm_ui::questionnaire::NyaQuestionnaireState>>,
    pub chrome: AiPanelChrome,
    pub ui_font_family: SharedString,
    pub enabled: bool,
    pub agent_mode: bool,
    pub running: bool,
    pub agent_kind: AiAgentKind,
    pub agent_choices: Vec<(AiAgentKind, String, bool)>,
    pub agent_label: String,
    pub reasoning_effort: AiReasoningEffort,
    pub reasoning_choices: Arc<[AiReasoningEffort]>,
    pub external_agent: bool,
    pub(super) codex: Option<super::state::CodexControls>,
    pub external_model_label: String,
    pub selected_model_id: Option<String>,
    pub selected_model_exists: bool,
    pub model_label: String,
    pub enabled_models: Arc<[AiModelConfigItem]>,
    pub model_choices: Arc<[AiModelChoice]>,
    pub discovery_menu_open: bool,
    pub reasoning_menu_open: bool,
    pub discovery_index: usize,
    pub prompt_draft: String,
    pub attachments: Arc<[super::state::attachments::DraftAttachment]>,
    pub attachments_ready: bool,
    pub send_with_modifier: bool,
    pub prompt_input: Entity<nyaterm_ui::NyaInputState>,
    /// Manual height floor dragged in from the composer's top edge; `0` is the
    /// content-driven default.
    pub composer_min_height: f32,
    pub composer_resizing: bool,
    pub composer_handle_active: bool,
    pub model_search_input: Option<Entity<nyaterm_ui::NyaInputState>>,
    pub history_search_input: Option<Entity<nyaterm_ui::NyaInputState>>,
    pub file_action_ready: bool,
    pub messages: Arc<[Arc<AiMessage>]>,
    pub streaming_assistant_id: Option<String>,
    pub response_phase: AiResponsePhase,
    pub expanded_message_thoughts: Arc<[String]>,
    pub expanded_command_details: Arc<[String]>,
    pub expanded_command_scripts: Arc<[String]>,
    pub agent_history_expanded: bool,
    pub expanded_execution_groups: Arc<[String]>,
    pub expanded_execution_plans: Arc<[String]>,
    pub command_cards: Arc<[AiCommandCard]>,
    pub agent_steps: Arc<[AiAgentStepPresentation]>,
    pub target_sessions: Arc<[AiTargetSession]>,
    pub picker: ComposerPicker,
    pub note_refs: Vec<(String, String)>,
    pub mention_open: bool,
    pub mention_index: usize,
    pub mention_candidates: Arc<[AiMentionCandidate]>,
    pub quoted_text: Option<String>,
    pub detected_error: Option<AiDetectedErrorState>,
    pub history_open: bool,
    pub history_query: String,
    pub history_sessions: Arc<[AiSession]>,
    pub history_running_ids: Arc<[String]>,
    pub current_ai_session_id: String,
    pub owner_instance: Option<u64>,
    pub owner_terminal_id: Option<String>,
    pub owner_connection_id: Option<String>,
    pub last_agent_kind: AiAgentKind,
    pub history_pending: bool,
    pub history_error: Option<String>,
    pub history_actions_disabled: bool,
    pub execution_menu_open: bool,
    pub command_execution_mode: Option<AgentCommandExecutionMode>,
    pub(super) profile_policy: Option<super::state::ProfilePolicy>,
    pub(super) permission_edit: Option<super::state::PermissionEdit>,
    pub background_execution_enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::features) struct AiHeaderPresentation {
    pub running: bool,
    pub conversation_title: String,
    /// Work mode and agent runtime, retained in the header change projection.
    pub mode_label: String,
    pub selected_model_id: Option<String>,
    pub model_label: String,
    pub execution_mode: Option<AgentCommandExecutionMode>,
    pub(super) profile_policy: Option<super::state::ProfilePolicy>,
}

pub(in crate::features) struct AiPanel {
    app: WeakEntity<NyaTermApp>,
    snapshot: Option<AiPanelSnapshot>,
    transcript_scroll: Entity<NyaMessageScrollerState>,
    transcript_rows: Arc<[AiTranscriptRow]>,
    transcript_text_style: Option<(gpui::TextStyle, gpui::Pixels, String)>,
    command_syntax: command_syntax::CommandSyntaxCache,
    content: content::ContentCache,
    texts: texts::TranscriptTextCache,
    mention_scroll: ScrollHandle,
    model_scroll: ScrollHandle,
    history_scroll: ScrollHandle,
    picker_reveal_pending: bool,
    focused_question: Option<(
        String,
        String,
        Entity<nyaterm_ui::questionnaire::NyaQuestionnaireState>,
    )>,
    layout: AiPanelLayout,
    composer_layout: AiComposerLayout,
    prompt_observation: Option<Subscription>,
    questionnaire_observation: Option<Subscription>,
    acp_question_observation: Option<Subscription>,
    displayed_acp_form: Option<Entity<nyaterm_ui::questionnaire::NyaQuestionnaireState>>,
    reasoning_slider: Option<reasoning::ReasoningSlider>,
    #[cfg(test)]
    paint_count: usize,
    #[cfg(test)]
    snapshot_set_count: usize,
}

impl AiPanel {
    pub(in crate::features) fn window_pending_count(&self) -> usize {
        self.snapshot
            .as_ref()
            .map_or(0, |snapshot| snapshot.window_pending_count)
    }

    pub(in crate::features) fn reveal_pending_request(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(index) = self.transcript_rows.iter().position(|row| {
            matches!(
                row,
                AiTranscriptRow::AcpApproval { .. } | AiTranscriptRow::NativeApproval { .. }
            ) || matches!(row, AiTranscriptRow::NativeRun { .. })
                && self
                    .snapshot
                    .as_ref()
                    .and_then(|snapshot| snapshot.native_run.as_ref())
                    .is_some_and(|run| {
                        run.status == nyaterm_core::ai::harness::AgentRunStatus::WaitingForUser
                    })
        }) {
            self.transcript_scroll.update(cx, |scroll, cx| {
                scroll.scroll_to_item(index, cx);
            });
        }
        if let Some(questionnaire) = self.snapshot.as_ref().and_then(|snapshot| {
            snapshot
                .acp_questions
                .as_ref()
                .map(|q| &q.state)
                .or(snapshot.native_questionnaire.as_ref())
        }) {
            questionnaire.update(cx, |state, cx| state.focus(window, cx));
        }
        cx.notify();
    }

    pub(in crate::features) fn new(app: WeakEntity<NyaTermApp>, cx: &mut Context<Self>) -> Self {
        let transcript_scroll = cx.new(|cx| NyaMessageScrollerState::new(0, cx));
        cx.observe(&transcript_scroll, |_, _, cx| cx.notify())
            .detach();
        Self {
            app,
            snapshot: None,
            transcript_scroll,
            transcript_rows: Arc::from([]),
            transcript_text_style: None,
            command_syntax: command_syntax::CommandSyntaxCache::default(),
            content: content::ContentCache::default(),
            texts: texts::TranscriptTextCache::default(),
            mention_scroll: ScrollHandle::new(),
            model_scroll: ScrollHandle::new(),
            history_scroll: ScrollHandle::new(),
            picker_reveal_pending: false,
            focused_question: None,
            layout: AiPanelLayout::default(),
            composer_layout: AiComposerLayout::default(),
            prompt_observation: None,
            questionnaire_observation: None,
            acp_question_observation: None,
            displayed_acp_form: None,
            reasoning_slider: None,
            #[cfg(test)]
            paint_count: 0,
            #[cfg(test)]
            snapshot_set_count: 0,
        }
    }

    pub(in crate::features) fn set_snapshot(
        &mut self,
        mut snapshot: AiPanelSnapshot,
        cx: &mut Context<Self>,
    ) {
        if self
            .snapshot
            .as_ref()
            .is_none_or(|previous| previous.prompt_input != snapshot.prompt_input)
        {
            self.prompt_observation =
                Some(cx.observe(&snapshot.prompt_input, |_, _, cx| cx.notify()));
        }
        if self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.native_questionnaire.as_ref())
            != snapshot.native_questionnaire.as_ref()
        {
            self.questionnaire_observation = snapshot.native_questionnaire.as_ref().map(|state| {
                cx.observe(state, |panel, _, cx| {
                    if let Some(index) = panel.transcript_rows.iter().position(|row| {
                        matches!(row, AiTranscriptRow::NativeRun { history: false, .. })
                    }) {
                        panel.transcript_scroll.update(cx, |scroll, cx| {
                            scroll.remeasure_items(index..index + 1, cx);
                        });
                    }
                    cx.notify();
                })
            });
        }
        let form = snapshot.acp_questions.as_ref().map(|q| &q.state);
        if self
            .snapshot
            .as_ref()
            .and_then(|s| s.acp_questions.as_ref())
            .map(|q| &q.state)
            != form
        {
            self.acp_question_observation =
                form.map(|state| cx.observe(state, |_, _, cx| cx.notify()));
        }
        self.sync_reasoning_slider(&snapshot, cx);
        snapshot.index = Arc::new(nyaterm_ai_gpui::transcript::TranscriptIndex::build(
            &snapshot.transcript_view(),
        ));
        self.refresh_content(&snapshot, cx);
        self.refresh_command_syntax(&snapshot, cx);
        self.refresh_texts(&snapshot, cx);
        let rows = AiTranscriptRow::project(&snapshot.transcript_view());
        let update = transcript_update(
            self.snapshot.as_ref(),
            &snapshot,
            &self.transcript_rows,
            &rows,
        );
        self.transcript_scroll.update(cx, |state, cx| {
            if update.reset {
                state.reset(rows.len(), cx);
            } else {
                if let Some((range, count)) = update.splice {
                    state.splice(range, count, cx);
                }
                if update.remeasure_all {
                    state.remeasure(cx);
                } else {
                    for range in update.remeasure {
                        state.remeasure_items(range, cx);
                    }
                }
            }
        });
        self.transcript_rows = rows.into();
        if snapshot.mention_open
            && self.snapshot.as_ref().is_none_or(|previous| {
                !previous.mention_open
                    || previous.mention_index != snapshot.mention_index
                    || previous.prompt_draft != snapshot.prompt_draft
            })
        {
            self.mention_scroll.scroll_to_item(snapshot.mention_index);
            self.picker_reveal_pending = true;
        }
        if snapshot.discovery_menu_open
            && self.snapshot.as_ref().is_none_or(|previous| {
                !previous.discovery_menu_open
                    || previous.discovery_index != snapshot.discovery_index
                    || !previous
                        .model_choices
                        .iter()
                        .map(|choice| &choice.model.id)
                        .eq(snapshot.model_choices.iter().map(|choice| &choice.model.id))
            })
        {
            self.model_scroll
                .scroll_to_item(snapshot.discovery_index + 1);
            self.picker_reveal_pending = true;
        }
        self.snapshot = Some(snapshot);
        #[cfg(test)]
        {
            self.snapshot_set_count += 1;
        }
        cx.notify();
    }

    #[cfg(test)]
    pub(in crate::features) fn snapshot(&self) -> Option<&AiPanelSnapshot> {
        self.snapshot.as_ref()
    }

    #[cfg(test)]
    pub(in crate::features) fn paint_count(&self) -> usize {
        self.paint_count
    }

    #[cfg(test)]
    pub(in crate::features) fn snapshot_set_count(&self) -> usize {
        self.snapshot_set_count
    }

    #[cfg(test)]
    pub(super) fn layout(&self) -> AiPanelLayout {
        self.layout
    }

    pub(in crate::features) fn with_app<R: Default>(
        &self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut NyaTermApp, &mut Context<NyaTermApp>) -> R,
    ) -> R {
        let Some(app) = self.app.upgrade() else {
            return R::default();
        };
        app.update(cx, |app, cx| {
            let before = app.ai_header_presentation();
            let result = f(app, cx);
            app.defer_ai_panel_snapshot_flush(cx);
            app.notify_root_if_ai_header_changed(before, cx);
            result
        })
    }

    fn panel(&self) -> Option<&AiPanelSnapshot> {
        self.snapshot.as_ref()
    }

    fn palette(&self) -> ThemePalette {
        self.panel()
            .map(|snapshot| snapshot.chrome.palette)
            .expect("AI panel render requires a snapshot")
    }

    pub(in crate::features) fn composer_height_limit(&self, cx: &gpui::App) -> gpui::Pixels {
        let minimum = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.prompt_input.read(cx).textarea_min_height(cx))
            .unwrap_or(px(38.));
        self.composer_layout
            .limits_with_metrics(
                minimum,
                self.snapshot
                    .as_ref()
                    .map(|snapshot| snapshot.chrome.metrics)
                    .unwrap_or_default(),
            )
            .map_or(COMPOSER_HEIGHT_MAX, |limits| limits.prompt)
    }

    pub(in crate::features) fn composer_visible_height(&self) -> gpui::Pixels {
        self.composer_layout.prompt_height
    }

    fn render_panel(&mut self, window: &Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(snapshot) = self.snapshot.clone() else {
            return div().size_full().into_any_element();
        };
        let panel_entity = cx.weak_entity();
        let viewport_entity = panel_entity.clone();
        let has_banner = snapshot.detected_error.is_some();

        div()
            .tab_group()
            .font_family(snapshot.ui_font_family.clone())
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(snapshot.chrome.transparent_surface)
            .relative()
            .on_children_prepainted(move |bounds, _, cx| {
                let Some(panel) = panel_entity.upgrade() else {
                    return;
                };
                let banner_height = if has_banner {
                    bounds[0].size.height
                } else {
                    px(0.)
                };
                if panel.read(cx).composer_layout.banner_height != banner_height {
                    let measured_panel = panel.clone();
                    cx.defer(move |cx| {
                        measured_panel.update(cx, |panel, cx| {
                            if panel.composer_layout.banner_height != banner_height {
                                panel.composer_layout.banner_height = banner_height;
                                cx.notify();
                            }
                        })
                    });
                }
                // Every in-flow child spans the panel, so the widest child is
                // the panel's own width regardless of the window viewport.
                let width =
                    bounds
                        .iter()
                        .map(|bounds| bounds.size.width)
                        .fold(
                            px(0.),
                            |widest, width| if width > widest { width } else { widest },
                        );
                let layout = AiPanelLayout::from_width(width);
                let relayout = width > px(0.) && panel.read(cx).layout != layout;
                if !relayout && !panel.read(cx).picker_reveal_pending {
                    return;
                }
                // A mounted handle learns its viewport and overflow mode during
                // prepaint. Queue reveal only after those bounds are measured,
                // including when filtering moves a bottom-anchored popup.
                cx.defer(move |cx| {
                    panel.update(cx, |panel, cx| {
                        if relayout && panel.layout != layout {
                            panel.layout = layout;
                            panel
                                .transcript_scroll
                                .update(cx, |state, cx| state.remeasure(cx));
                            cx.notify();
                        }
                        if !std::mem::take(&mut panel.picker_reveal_pending) {
                            return;
                        }
                        if let Some(snapshot) = panel.snapshot.as_ref() {
                            if snapshot.mention_open {
                                panel.mention_scroll.scroll_to_item(snapshot.mention_index);
                            }
                            if snapshot.discovery_menu_open {
                                panel
                                    .model_scroll
                                    .scroll_to_item(snapshot.discovery_index + 1);
                            }
                        }
                        cx.notify();
                    })
                });
            })
            .when_some(snapshot.detected_error.clone(), |this, detected| {
                this.child(self.ai_detected_error_banner(&snapshot, detected, cx))
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .w_full()
                    .relative()
                    .child(
                        div()
                            .id(SharedString::from("ai-transcript-scroll"))
                            .debug_selector(|| "ai-transcript-viewport".to_string())
                            .size_full()
                            .flex()
                            .flex_col()
                            .child(self.ai_transcript_body(&snapshot, cx)),
                    ),
            )
            .when_some(snapshot.acp_questions.as_ref(), |panel, questions| {
                panel.child(self.acp_questions_card(&snapshot, questions))
            })
            .child(self.ai_composer_resize_handle(&snapshot, cx))
            .child(self.ai_composer(&snapshot, window, cx))
            .child(
                gpui::canvas(
                    move |bounds, _, cx| {
                        let Some(panel) = viewport_entity.upgrade() else {
                            return;
                        };
                        let height = bounds.size.height;
                        if panel.read(cx).composer_layout.panel_height == height {
                            return;
                        }
                        cx.defer(move |cx| {
                            panel.update(cx, |panel, cx| {
                                if panel.composer_layout.panel_height != height {
                                    panel.composer_layout.panel_height = height;
                                    cx.notify();
                                }
                            })
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            // Absolute popovers must paint after the transcript and composer;
            // later siblings otherwise cover an open menu even though its
            // position is correct.
            .when(snapshot.history_open, |this| {
                this.child(self.ai_history_popover(&snapshot, cx))
            })
            .into_any_element()
    }

    fn ai_detected_error_banner(
        &self,
        snapshot: &AiPanelSnapshot,
        detected: AiDetectedErrorState,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let analyze_state = detected.clone();
        let weak = cx.weak_entity();
        let handler: views::Handler<views::ErrorAction> =
            std::rc::Rc::new(move |action, _window, cx| {
                let _ = weak.update(cx, |panel, cx| match action {
                    views::ErrorAction::Analyze => {
                        panel.with_app(cx, |app, cx| {
                            app.analyze_ai_detected_error(analyze_state.clone(), cx);
                        });
                    }
                    views::ErrorAction::Dismiss => {
                        panel.with_app(cx, |app, cx| {
                            app.dismiss_ai_detected_error(cx);
                        });
                    }
                });
            });
        views::ai_detected_error_banner(
            snapshot.chrome.palette,
            short_id(&detected.session_id).to_owned(),
            handler,
        )
        .into_any_element()
    }
    fn ai_quote_bar(
        &self,
        palette: ThemePalette,
        quoted_text: String,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let weak = cx.weak_entity();
        let handler: views::Handler<()> = std::rc::Rc::new(move |_, _window, cx| {
            let _ = weak.update(cx, |panel, cx| {
                panel.with_app(cx, |app, cx| {
                    app.clear_ai_quote(cx);
                });
            });
        });
        views::ai_quote_bar(palette, quoted_text, handler).into_any_element()
    }
    fn ai_mention_popover(
        &self,
        snapshot: &AiPanelSnapshot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let picker = snapshot.picker;
        let weak = cx.weak_entity();
        let handler: views::Handler<(usize, String)> =
            std::rc::Rc::new(move |(index, note_id), _window, cx| {
                let _ = weak.update(cx, |panel, cx| {
                    panel.with_app(cx, |app, cx| {
                        if picker == ComposerPicker::Notes {
                            app.pick_note(Some(&note_id), cx);
                            return;
                        }
                        if picker == ComposerPicker::Skills {
                            app.ai.skills.index = index;
                            app.pick_skill(cx);
                            return;
                        }
                        app.ai.set_chat_mention_index(index);
                        app.select_ai_mention_candidate(cx);
                    });
                });
            });
        views::ai_mention_popover(
            snapshot.chrome,
            &snapshot.mention_candidates,
            snapshot.mention_index,
            &self.mention_scroll,
            handler,
        )
        .into_any_element()
    }
    fn ai_model_selector(
        &self,
        snapshot: &AiPanelSnapshot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let weak = cx.weak_entity();
        let handler: views::Handler<()> = std::rc::Rc::new(move |_, window, cx| {
            let _ = weak.update(cx, |panel, cx| {
                panel.with_app(cx, |app, cx| {
                    app.toggle_ai_model_picker(window, cx);
                });
            });
        });
        views::ai_model_selector(snapshot.chrome, snapshot.model_label.clone(), handler)
            .into_any_element()
    }
    fn ai_model_menu(
        &self,
        snapshot: &AiPanelSnapshot,
        selected_id: Option<String>,
        model_search_input: Option<gpui::AnyElement>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let weak = cx.weak_entity();
        let handler: views::Handler<views::ModelAction> =
            std::rc::Rc::new(move |action, window, cx| {
                let _ = weak.update(cx, |panel, cx| match action {
                    views::ModelAction::ModelSettings => {
                        panel.with_app(cx, |app, cx| {
                            app.ai.close_discovery_menu();
                            app.open_settings_page(Some(SettingsTab::AiModels), cx);
                        });
                    }
                    views::ModelAction::Model(choice_index, model_id) => {
                        let model_id = model_id.clone();
                        panel.with_app(cx, move |app, cx| {
                            app.ai.set_discovery_index(choice_index);
                            app.ai.close_discovery_menu();
                            app.set_ai_default_model(model_id, cx);
                            app.focus_text_input_if_present("ai.chat.prompt", window, cx);
                        });
                    }
                });
            });
        views::ai_model_menu(
            views::AiModelMenuPresentation {
                chrome: snapshot.chrome,
                no_models: snapshot.enabled_models.is_empty(),
                model_choices: &snapshot.model_choices,
                discovery_index: snapshot.discovery_index,
                reasoning: (snapshot.selected_model_exists
                    && !snapshot.external_agent
                    && snapshot.reasoning_choices.len() > 1
                    && !snapshot.enabled_models.is_empty())
                .then(|| self.ai_reasoning_selector(snapshot, cx).into_any_element()),
                picker_height: self.picker_height(),
            },
            selected_id,
            model_search_input,
            &self.model_scroll,
            cx.listener(|panel, event: &gpui::MouseDownEvent, _, cx| {
                if event.button == MouseButton::Left
                    && !panel
                        .composer_layout
                        .toolbar
                        .is_some_and(|toolbar| toolbar.bounds().contains(&event.position))
                {
                    // A toolbar click owns the toggle/transition; dismissing on
                    // mouse-down would reopen the same menu on the later click.
                    panel.with_app(cx, |app, cx| {
                        app.ai.close_transient_menus();
                        app.defer_ai_panel_snapshot_flush(cx);
                    });
                }
            }),
            cx.listener(|panel, event: &gpui::KeyDownEvent, window, cx| {
                if panel.with_app(cx, |app, cx| {
                    let handled = app.handle_ai_model_search_key_down(event, cx);
                    if handled && !app.ai.discovery_menu_is_open() {
                        app.focus_text_input_if_present("ai.chat.prompt", window, cx);
                    }
                    handled
                }) {
                    cx.stop_propagation();
                }
            }),
            handler,
        )
        .into_any_element()
    }
    fn ai_transcript_body(
        &self,
        snapshot: &AiPanelSnapshot,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        if self.transcript_rows.is_empty() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .px_3()
                .py_2()
                .child(self.ai_empty_transcript(snapshot, cx))
                .into_any_element();
        }
        let panel = cx.weak_entity();
        let snapshot = snapshot.clone();
        let rows = Arc::clone(&self.transcript_rows);
        let mut row_style = gpui::StyleRefinement::default();
        row_style.padding.bottom = Some(px(8.).into());
        self.texts
            .scope
            .retain_selection(
                NyaMessageScroller::new(
                    "ai-transcript",
                    self.transcript_scroll.clone(),
                    move |index, _, cx| {
                        panel
                            .update(cx, |panel, cx| {
                                panel.ai_transcript_row(&snapshot, &rows[index], cx)
                            })
                            .unwrap_or_else(|_| div().into_any_element())
                    },
                )
                .size_full()
                .with_row_style(row_style)
                .with_jump_button_label(t!("ai.jumpToLatest")),
            )
            .into_any_element()
    }

    fn ai_empty_transcript(
        &self,
        snapshot: &AiPanelSnapshot,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let weak = cx.weak_entity();
        let handler: views::Handler<()> = std::rc::Rc::new(move |_, _window, cx| {
            let _ = weak.update(cx, |panel, cx| {
                panel.with_app(cx, |app, cx| {
                    app.open_settings_page(Some(SettingsTab::AiModels), cx);
                });
            });
        });
        views::ai_empty_transcript(
            snapshot.chrome.palette,
            snapshot.enabled,
            snapshot.external_agent
                || snapshot.selected_model_id.is_some()
                || !snapshot.enabled_models.is_empty(),
            handler,
        )
        .into_any_element()
    }
    fn ai_execution_mode_menu(
        &self,
        snapshot: &AiPanelSnapshot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = snapshot.chrome.palette;
        div()
            .id(SharedString::from("ai-execution-mode-menu"))
            .debug_selector(|| "ai-execution-mode-menu".to_string())
            .occlude()
            .w_full()
            .rounded(radius::CONTROL)
            .border_1()
            .border_color(rgb(palette.border))
            .bg(snapshot.chrome.surface)
            .shadow_lg()
            .py_1()
            .flex()
            .flex_col()
            .on_mouse_down_out(cx.listener(|panel, event: &gpui::MouseDownEvent, _, cx| {
                if event.button == MouseButton::Left
                    && !panel
                        .composer_layout
                        .toolbar
                        .is_some_and(|toolbar| toolbar.bounds().contains(&event.position))
                {
                    // A toolbar click owns the toggle/transition; dismissing on
                    // mouse-down would reopen the same menu on the later click.
                    panel.with_app(cx, |app, cx| {
                        app.ai.close_transient_menus();
                        app.defer_ai_panel_snapshot_flush(cx);
                    });
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .map(|menu| {
                if let Some(edit) = &snapshot.permission_edit {
                    return menu.child(self.permission_editor(edit, snapshot, cx));
                }
                let list = div().max_h(self.picker_height()).flex().flex_col();
                let list = if let Some(profile) = &snapshot.profile_policy {
                    list.child(self.profile_options(profile, snapshot, cx))
                } else {
                    list.child(
                        div()
                            .px_3()
                            .py_1()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(palette.text))
                            .child(t!("ai.agentCommandExecutionMode")),
                    )
                    .child(self.ai_execution_mode_item(
                        "ai-exec-confirm",
                        t!("ai.executionModeConfirmEach"),
                        t!("ai.executionModeConfirmEachDesc"),
                        AgentCommandExecutionMode::ConfirmEach,
                        snapshot,
                        cx,
                    ))
                    .child(self.ai_execution_mode_item(
                        "ai-exec-smart",
                        t!("ai.executionModeSmart"),
                        t!("ai.executionModeSmartDesc"),
                        AgentCommandExecutionMode::Smart,
                        snapshot,
                        cx,
                    ))
                    .child(self.ai_execution_mode_item(
                        "ai-exec-auto",
                        t!("ai.executionModeAuto"),
                        t!("ai.executionModeAutoDesc"),
                        AgentCommandExecutionMode::Auto,
                        snapshot,
                        cx,
                    ))
                };
                menu.child(
                    list.child(tab_menu_separator(palette))
                        .child(
                            div()
                                .px_3()
                                .py_1()
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(palette.text))
                                .child(t!("ai.executionMethod")),
                        )
                        .child(self.ai_background_execution_item(snapshot, cx))
                        .overflow_y_scrollbar(),
                )
            })
    }

    fn ai_background_execution_item(
        &self,
        snapshot: &AiPanelSnapshot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let weak = cx.weak_entity();
        let handler: views::Handler<()> = std::rc::Rc::new(move |_, _window, cx| {
            let _ = weak.update(cx, |panel, cx| {
                panel.with_app(cx, |app, cx| {
                    app.toggle_ai_background_execution(cx);
                });
            });
        });
        views::ai_background_execution_item(
            snapshot.chrome.palette,
            snapshot.background_execution_enabled,
            handler,
        )
        .into_any_element()
    }
    fn ai_execution_mode_item(
        &self,
        id: &'static str,
        title: impl Into<SharedString>,
        detail: impl Into<SharedString>,
        mode: AgentCommandExecutionMode,
        snapshot: &AiPanelSnapshot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selected = snapshot.command_execution_mode.as_ref() == Some(&mode);
        let kind = snapshot.agent_kind.clone();
        self.execution_option(id, title, detail, selected)
            .on_click(cx.listener(move |panel, _, window, cx| {
                let mode = mode.clone();
                let kind = kind.clone();
                panel.with_app(cx, move |app, cx| {
                    if app.ai.chat_agent_kind() != kind || app.ai.chat_or_agent_is_running() {
                        return;
                    }
                    let Some(current) = app.ai.command_execution_mode() else {
                        return;
                    };
                    if mode == AgentCommandExecutionMode::Auto && current != mode {
                        app.open_ai_auto_execution_confirm(window, cx);
                        return;
                    }
                    app.set_ai_command_mode(mode, cx);
                    app.ai.close_execution_menu();
                    app.focus_text_input_if_present("ai.chat.prompt", window, cx);
                });
            }))
    }

    fn execution_option(
        &self,
        id: &'static str,
        title: impl Into<SharedString>,
        detail: impl Into<SharedString>,
        selected: bool,
    ) -> gpui::Stateful<gpui::Div> {
        views::execution_option(self.palette(), id, title, detail, selected)
    }
    fn ai_history_popover(
        &self,
        snapshot: &AiPanelSnapshot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let weak = cx.weak_entity();
        let handler: views::Handler<views::HistoryAction> =
            std::rc::Rc::new(move |action, window, cx| {
                let _ = weak.update(cx, |panel, cx| match action {
                    views::HistoryAction::ClearQuery => {
                        panel.with_app(cx, |app, cx| {
                            app.ai.clear_history_query();
                            app.reset_text_input("ai.history-search", "", cx);
                        });
                    }
                    views::HistoryAction::Open(session_id) => {
                        let session_id = session_id.clone();
                        panel.with_app(cx, move |app, cx| {
                            app.load_ai_session_messages(session_id, cx);
                        });
                    }
                    views::HistoryAction::Delete(delete_id) => {
                        let delete_id = delete_id.clone();
                        panel.with_app(cx, move |app, cx| {
                            app.open_ai_delete_history_confirm(delete_id, window, cx);
                        });
                    }
                    views::HistoryAction::ClearHistory => {
                        panel.with_app(cx, |app, cx| {
                            if app.ai.history_actions_are_disabled() {
                                return;
                            }
                            app.open_ai_clear_history_confirm(window, cx);
                        });
                    }
                    views::HistoryAction::NewFromHistory => panel.with_app(cx, |app, cx| {
                        app.new_ai_chat_from_history(cx);
                        app.ai.close_history();
                        app.defer_ai_panel_snapshot_flush(cx);
                    }),
                });
            });
        views::ai_history_popover(
            views::AiHistoryPresentation {
                chrome: snapshot.chrome,
                history_sessions: &snapshot.history_sessions,
                history_query: &snapshot.history_query,
                history_pending: snapshot.history_pending,
                history_actions_disabled: snapshot.history_actions_disabled,
                history_error: snapshot.history_error.as_deref(),
                running: snapshot.running,
                history_running_ids: &snapshot.history_running_ids,
                current_ai_session_id: &snapshot.current_ai_session_id,
                agent_choices: &snapshot.agent_choices,
                owner_connection_id: snapshot.owner_connection_id.clone(),
                owner_terminal_id: snapshot.owner_terminal_id.clone(),
                history_search_input: snapshot.history_search_input.as_ref(),
                show_new: snapshot.agent_kind != AiAgentKind::Nyaterm
                    && !snapshot.messages.is_empty(),
            },
            &self.history_scroll,
            cx.listener(|panel, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    panel.with_app(cx, |app, cx| {
                        app.close_ai_history(window, cx);
                    });
                }
            }),
            cx.listener(|panel, event: &gpui::MouseDownEvent, window, cx| {
                if event.button == MouseButton::Left {
                    panel.with_app(cx, |app, cx| {
                        app.dismiss_floating_ai_menu_on_outside_press(window, cx);
                    });
                }
            }),
            handler,
        )
        .into_any_element()
    }
}

impl gpui::Render for AiPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| !snapshot.history_open)
            && let Some(app) = self.app.upgrade()
            && !app.read(cx).ai.history_is_open()
            && app.read(cx).ai.history_has_restore_focus()
        {
            let search_focused = app
                .read(cx)
                .existing_text_input("ai.history-search")
                .is_some_and(|field| {
                    let input = field.read(cx);
                    input.focus_handle().contains_focused(window, cx)
                        || input
                            .component_focus_handle(cx)
                            .contains_focused(window, cx)
                });
            let focus = app.update(cx, |app, _| {
                let focus = app.ai.take_history_focus();
                app.forget_text_inputs("ai.history-search");
                focus
            });
            if search_focused && let Some(focus) = focus {
                window.focus(&focus, cx);
            }
        }
        // An incoming background question must not interrupt typing. Only
        // move focus if it was inside a form that has just been dismissed.
        let current = self
            .snapshot
            .as_ref()
            .and_then(|s| s.acp_questions.as_ref())
            .map(|q| q.state.clone());
        if self.displayed_acp_form != current {
            if let Some(previous) = self.displayed_acp_form.take() {
                let focused = previous
                    .read(cx)
                    .focus_handle(cx)
                    .is_some_and(|handle| handle.contains_focused(window, cx));
                previous.update(cx, |state, cx| state.deactivate(window, cx));
                if focused && let Some(snapshot) = &self.snapshot {
                    window.focus(&snapshot.prompt_input.read(cx).focus_handle(), cx);
                }
            }
            self.displayed_acp_form = current;
        }
        if let Some((_, _, previous)) = &self.focused_question
            && self
                .snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.native_questionnaire.as_ref())
                != Some(previous)
        {
            previous.update(cx, |state, cx| state.deactivate(window, cx));
        }
        if let Some(snapshot) = &self.snapshot
            && let Some(view) = snapshot.native_run.as_ref().filter(|view| {
                view.status == nyaterm_core::ai::harness::AgentRunStatus::WaitingForUser
            })
            && let (Some(call_id), Some(questionnaire)) =
                (&view.call_id, snapshot.native_questionnaire.as_ref())
        {
            let key = (view.run_id.clone(), call_id.clone());
            if self
                .focused_question
                .as_ref()
                .is_none_or(|(run, call, _)| (run, call) != (&key.0, &key.1))
            {
                if let Some(index) = self.transcript_rows.iter().position(|row| {
                    matches!(row, AiTranscriptRow::NativeRun { run_id, .. } if run_id == &view.run_id)
                }) {
                    self.transcript_scroll.update(cx, |scroll, cx| {
                        scroll.scroll_to_item(index, cx);
                    });
                }
                questionnaire.update(cx, |state, cx| state.focus(window, cx));
                self.focused_question = Some((key.0, key.1, questionnaire.clone()));
            }
        } else if let Some((run_id, _, _)) = self.focused_question.take()
            && let Some(snapshot) = &self.snapshot
            && snapshot
                .native_run
                .as_ref()
                .is_some_and(|view| view.run_id == run_id)
        {
            window.focus(&snapshot.prompt_input.read(cx).focus_handle(), cx);
        }
        // The virtual list detects width changes itself. Font metrics and
        // translated labels also invalidate heights of off-screen rows.
        if std::mem::take(&mut self.texts.reset_selection) {
            self.texts.scope.clear(window, cx);
        }
        let text_style = (
            window.text_style(),
            window.rem_size(),
            nyaterm_i18n::current_locale(),
        );
        if self.transcript_text_style.as_ref() != Some(&text_style) {
            self.transcript_text_style = Some(text_style);
            self.transcript_scroll
                .update(cx, |state, cx| state.remeasure(cx));
        }
        #[cfg(test)]
        {
            self.paint_count += 1;
        }
        self.render_panel(window, cx)
    }
}

fn ai_agent_status_badge(snapshot: &AiPanelSnapshot) -> impl IntoElement {
    views::ai_agent_status_badge(
        snapshot.chrome.palette,
        snapshot.external_model_label.clone(),
    )
}
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::features) enum ComposerPicker {
    Sessions,
    Skills,
    Notes,
}
