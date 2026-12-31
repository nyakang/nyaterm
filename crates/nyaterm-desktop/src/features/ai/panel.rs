use std::sync::Arc;

use nyaterm_i18n::t;

use gpui::{
    Context, Entity, FontWeight, IntoElement, MouseButton, RenderImage, Rgba, ScrollHandle,
    SharedString, Subscription, WeakEntity, Window, div, img, prelude::*, px, rgb, rgba, svg,
};
use nyaterm_core::{
    AgentCommandExecutionMode, AiAgentKind, AiCommandCard, AiMessage, AiModelConfigItem,
    AiProviderKind, AiReasoningEffort, AiSession, AiSessionScopeType, truncate_preview,
};
use nyaterm_ui::chat::{NyaMessageScroller, NyaMessageScrollerState};
use nyaterm_ui::{NyaScrollable, NyaSearchInput, NyaTooltip};

use crate::features::NyaTermApp;
use crate::features::capability_runtime::approvals::NativeCapabilityApproval;
use crate::features::formatting::{group_ai_sessions_by_date, short_id};
use crate::features::view_widgets::tab_menu_separator;
use crate::models::{AiDetectedErrorState, SettingsTab};
use crate::theme::ThemePalette;
use crate::widgets::{small_button, svg_icon_button};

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
pub(super) mod layout;
mod messages;
mod permissions;
mod reasoning;
mod snapshot;
mod texts;
mod tool_call;
mod transcript;
use components::ai_setup_step;
use layout::{AiComposerLayout, AiPanelLayout, COMPOSER_HEIGHT_MAX};
use transcript::{AiTranscriptRow, transcript_update};

/// Handle id shared by the snapshot chrome flags and the shell's delayed-hover
/// machinery, which lives on the app rather than inside this entity.
pub(in crate::features) const AI_COMPOSER_RESIZE_HANDLE_ID: &str = "ai-composer-height-resize";

#[derive(Clone, Copy)]
pub(in crate::features) struct AiPanelChrome {
    pub metrics: nyaterm_ui::sizing::UiMetrics,
    pub palette: ThemePalette,
    pub transparent_surface: Rgba,
    pub surface: Rgba,
    pub viewport_width: f32,
    pub viewport_height: f32,
}

#[derive(Clone)]
pub(in crate::features) struct AiModelChoice {
    pub model: AiModelConfigItem,
    pub provider_label: String,
    pub provider_kind: Option<AiProviderKind>,
    pub provider_icon: Option<Arc<RenderImage>>,
}

#[derive(Clone)]
pub(in crate::features) struct AiMentionCandidate {
    pub session_id: String,
    pub label: String,
    pub kind: String,
    pub selected: bool,
}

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
        let palette = snapshot.chrome.palette;
        let analyze_state = detected.clone();
        div()
            .flex_none()
            .border_b_1()
            .border_color(rgb(palette.border))
            .bg(rgba(0xf59e0b1a))
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_0()
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(0xd97706))
                            .child(t!("ai.errorDetected")),
                    )
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(format!("session {}", short_id(&detected.session_id))),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(small_button(
                        palette,
                        "ai-detected-error-analyze",
                        t!("ai.analyze"),
                        cx.listener(move |panel, _, _, cx| {
                            panel.with_app(cx, |app, cx| {
                                app.analyze_ai_detected_error(analyze_state.clone(), cx);
                            });
                        }),
                    ))
                    .child(small_button(
                        palette,
                        "ai-detected-error-close",
                        t!("common.close"),
                        cx.listener(|panel, _, _, cx| {
                            panel.with_app(cx, |app, cx| {
                                app.dismiss_ai_detected_error(cx);
                            });
                        }),
                    )),
            )
    }

    fn ai_quote_bar(
        &self,
        palette: ThemePalette,
        quoted_text: String,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .rounded_md()
            .border_1()
            .border_color(rgb(palette.link))
            .bg(rgb(palette.hover))
            .flex()
            .items_center()
            .gap_2()
            .overflow_hidden()
            .child(div().w(px(3.)).h(px(28.)).flex_none().bg(rgb(palette.link)))
            .child(
                div()
                    .flex_none()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.link))
                    .child(t!("ai.quote")),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .py_1()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .overflow_hidden()
                    .child(truncate_preview(quoted_text.trim(), 140)),
            )
            .child(
                div()
                    .id(SharedString::from("ai-quote-clear"))
                    .size(px(20.))
                    .mr_1()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_sm()
                    .text_color(rgb(palette.text_muted))
                    .cursor_pointer()
                    .hover(move |this| {
                        this.bg(rgb(palette.surface_elevated))
                            .text_color(rgb(palette.text))
                    })
                    .on_click(cx.listener(|panel, _, _, cx| {
                        panel.with_app(cx, |app, cx| {
                            app.clear_ai_quote(cx);
                        });
                    }))
                    .child(
                        svg()
                            .size(px(13.))
                            .path("icons/window/close.svg")
                            .text_color(rgb(palette.text_muted)),
                    ),
            )
    }

    fn ai_mention_popover(
        &self,
        snapshot: &AiPanelSnapshot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = snapshot.chrome.palette;
        let popover = div()
            .absolute()
            .bottom(gpui::relative(1.))
            .mb_1()
            .left_0()
            .right_0()
            .overflow_hidden()
            .rounded_md()
            .border_1()
            .border_color(rgb(palette.border))
            .bg(snapshot.chrome.surface)
            .shadow_lg()
            .flex()
            .flex_col()
            .p_1();
        if snapshot.mention_candidates.is_empty() {
            return popover
                .child(
                    div()
                        .h(px(44.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("ai.noSessions")),
                )
                .into_any_element();
        }
        let mut rows = div()
            .id("ai-mention-list")
            .max_h(px(192.))
            .overflow_y_scroll()
            .track_scroll(&self.mention_scroll)
            .flex()
            .flex_col();
        for (index, candidate) in snapshot.mention_candidates.iter().enumerate() {
            let focused = index == snapshot.mention_index;
            let picker = snapshot.picker;
            let note_id = candidate.session_id.clone();
            let candidate = candidate.clone();
            rows = rows.child(
                div()
                    .id(SharedString::from(format!(
                        "ai-mention-session-{}",
                        candidate.session_id
                    )))
                    .debug_selector(move || format!("ai-mention-row-{index}"))
                    .h(px(30.))
                    .flex_none()
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded_sm()
                    .bg(if focused || candidate.selected {
                        rgb(palette.hover)
                    } else {
                        rgba(0x00000000)
                    })
                    .cursor_pointer()
                    .hover(move |this| this.bg(rgb(palette.hover)))
                    .on_click(cx.listener(move |panel, _, _, cx| {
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
                    }))
                    .child(div().size(px(7.)).rounded_full().flex_none().bg(
                        if candidate.selected {
                            rgb(palette.link)
                        } else {
                            rgb(palette.text_dimmed)
                        },
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .overflow_hidden()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .font_weight(FontWeight(600.))
                            .text_color(rgb(palette.text))
                            .child(truncate_preview(&candidate.label, 34)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(candidate.kind),
                    ),
            );
        }
        popover
            .child(
                div()
                    .relative()
                    .child(rows)
                    .vertical_scrollbar(&self.mention_scroll),
            )
            .into_any_element()
    }

    fn ai_model_selector(
        &self,
        snapshot: &AiPanelSnapshot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = snapshot.chrome.palette;
        let control_height = snapshot.chrome.metrics.text_height(28., 1);
        let muted = palette.muted_text_on(palette.input_surface());
        let content = div()
            .min_w_0()
            .max_w_full()
            .overflow_hidden()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(snapshot.model_label.clone()),
            )
            .child(
                svg()
                    .size(px(11.))
                    .flex_none()
                    .path("icons/chevron-down.svg")
                    .text_color(rgb(muted)),
            );
        div().ml_auto().min_w_0().max_w(px(240.)).child(
            div()
                .debug_selector(|| "ai-model-control".to_string())
                .h(px(control_height))
                .min_w_0()
                .rounded(px(6.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    nyaterm_ui::NyaButton::new("ai-model-selector", snapshot.model_label.clone())
                        .metrics(snapshot.chrome.metrics)
                        .variant(nyaterm_ui::NyaButtonVariant::Ghost)
                        .small()
                        .height(px(control_height))
                        .radius(px(6.))
                        .compact()
                        .cursor_pointer()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(palette.text))
                        .rich_label(content)
                        .tooltip(snapshot.model_label.clone())
                        .on_click(cx.listener(|panel, _, window, cx| {
                            panel.with_app(cx, |app, cx| {
                                app.toggle_ai_model_picker(window, cx);
                            });
                        })),
                ),
        )
    }

    fn ai_model_menu(
        &self,
        snapshot: &AiPanelSnapshot,
        selected_id: Option<String>,
        model_search_input: Option<gpui::AnyElement>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = snapshot.chrome.palette;
        let mut menu = div()
            .id("ai-model-menu")
            .debug_selector(|| "ai-model-menu".to_string())
            .occlude()
            .w_full()
            .max_h(self.picker_height())
            .overflow_hidden()
            .rounded_md()
            .border_1()
            .border_color(rgb(palette.border))
            .bg(snapshot.chrome.surface)
            .shadow_lg()
            .p_1()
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
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if snapshot.enabled_models.is_empty() {
            return menu
                .child(
                    div()
                        .px_2()
                        .py_2()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(t!("ai.noEnabledModels")),
                )
                .child(
                    div()
                        .id(SharedString::from("ai-model-open-settings"))
                        .h(px(28.))
                        .px_2()
                        .flex()
                        .items_center()
                        .rounded_sm()
                        .cursor_pointer()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.link))
                        .hover(move |this| this.bg(rgb(palette.hover)))
                        .on_click(cx.listener(|panel, _, _, cx| {
                            panel.with_app(cx, |app, cx| {
                                app.ai.close_discovery_menu();
                                app.open_settings_page(Some(SettingsTab::AiModels), cx);
                            });
                        }))
                        .child(t!("ai.models")),
                );
        }
        if let Some(model_search_input) = model_search_input {
            menu = menu.child(
                div()
                    .mb_1()
                    .on_key_down(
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
                    )
                    .child(model_search_input),
            );
        }
        let show_reasoning = snapshot.selected_model_exists
            && !snapshot.external_agent
            && snapshot.reasoning_choices.len() > 1;
        if show_reasoning {
            menu = menu.child(self.ai_reasoning_selector(snapshot, cx));
        }
        let mut rows = div()
            .id(SharedString::from("ai-model-choice-list"))
            .min_h_0()
            .max_h((self.picker_height() - px(if show_reasoning { 76. } else { 48. })).max(px(28.)))
            .overflow_y_scroll()
            .track_scroll(&self.model_scroll)
            .flex()
            .flex_col()
            .child(ai_menu_heading(palette, t!("ai.models")));
        if snapshot.model_choices.is_empty() {
            rows = rows.child(
                div()
                    .px_2()
                    .py_2()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(t!("ai.noModelMatches")),
            );
        }
        for (index, choice) in snapshot.model_choices.iter().enumerate() {
            let model = choice.model.clone();
            let provider_label = choice.provider_label.clone();
            let model_id = model.id.clone();
            let is_selected = selected_id.as_deref() == Some(model.id.as_str());
            let choice_index = index;
            let focused = choice_index == snapshot.discovery_index;
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("ai-model-choice-{}", model.id)))
                    .debug_selector({
                        let model_id = model.id.clone();
                        move || format!("ai-model-choice-{model_id}")
                    })
                    .h(px(34.))
                    .flex_none()
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded_sm()
                    .bg(if focused || is_selected {
                        rgb(palette.hover)
                    } else {
                        rgba(0x00000000)
                    })
                    .cursor_pointer()
                    .hover(move |this| this.bg(rgb(palette.hover)))
                    .on_click(cx.listener(move |panel, _, window, cx| {
                        let model_id = model_id.clone();
                        panel.with_app(cx, move |app, cx| {
                            app.ai.set_discovery_index(choice_index);
                            app.ai.close_discovery_menu();
                            app.set_ai_default_model(model_id, cx);
                            app.focus_text_input_if_present("ai.chat.prompt", window, cx);
                        });
                    }))
                    .child(
                        div()
                            .size(px(14.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(rgb(palette.link))
                            .when(is_selected, |this| {
                                this.child(
                                    svg()
                                        .size(px(13.))
                                        .path("icons/check.svg")
                                        .text_color(rgb(palette.link)),
                                )
                            }),
                    )
                    .child(ai_model_provider_badge(
                        palette,
                        choice.provider_kind.as_ref(),
                        choice.provider_icon.as_ref(),
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .overflow_hidden()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .font_weight(FontWeight(600.))
                            .text_color(rgb(palette.text))
                            .child(truncate_preview(&model.name, 32)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .max_w(px(120.))
                            .overflow_hidden()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(truncate_preview(&provider_label, 24)),
                    ),
            );
        }
        menu.child(
            div()
                .relative()
                .min_h_0()
                .child(rows)
                .vertical_scrollbar(&self.model_scroll),
        )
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
        let palette = snapshot.chrome.palette;
        let has_model = snapshot.external_agent
            || snapshot.selected_model_id.is_some()
            || !snapshot.enabled_models.is_empty();
        if !snapshot.enabled {
            return div()
                .flex_1()
                .min_h(px(192.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .px_3()
                .child(
                    svg()
                        .size(px(36.))
                        .path("icons/ai.svg")
                        .text_color(rgb(palette.text_muted)),
                )
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(t!("ai.goToSettingsToEnable")),
                )
                .into_any_element();
        }
        if !has_model {
            return div()
                .flex_1()
                .min_h(px(240.))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .px_4()
                .child(
                    div()
                        .size(px(48.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgb(0x9e6a03))
                        .bg(rgb(0x3d2e00))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(crate::features::view_widgets::mono_icon(
                            "icons/warning.svg",
                            rgb(palette.warning).into(),
                            22.,
                        )),
                )
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(palette.text))
                        .child(t!("ai.setupTitle")),
                )
                .child(ai_setup_step(palette, "1", t!("ai.setupStep1")))
                .child(ai_setup_step(palette, "2", t!("ai.setupStep2")))
                .child(
                    div()
                        .id(SharedString::from("ai-empty-open-settings-setup"))
                        .mt_1()
                        .h(px(30.))
                        .px_3()
                        .rounded_md()
                        .bg(rgb(palette.success))
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .font_weight(FontWeight(600.))
                        .text_color(rgb(palette.text_on_fill(palette.success)))
                        .cursor_pointer()
                        .hover(move |this| this.bg(rgb(palette.hover_fill(palette.success))))
                        .on_click(cx.listener(|panel, _, _, cx| {
                            panel.with_app(cx, |app, cx| {
                                app.open_settings_page(Some(SettingsTab::AiGeneral), cx);
                            });
                        }))
                        .child(t!("ai.setupAction")),
                )
                .into_any_element();
        }
        div()
            .debug_selector(|| "ai-empty-transcript".to_string())
            .flex_1()
            .min_h(px(180.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .px_3()
            .child(
                svg()
                    .size(px(40.))
                    .path("icons/ai.svg")
                    .text_color(rgb(palette.text_muted)),
            )
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(t!("ai.empty")),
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
            .rounded_md()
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
        let palette = snapshot.chrome.palette;
        let enabled = snapshot.background_execution_enabled;
        div()
            .id(SharedString::from("ai-exec-background"))
            .px_3()
            .py_2()
            .flex()
            .items_start()
            .gap_2()
            .cursor_pointer()
            .hover(move |this| this.bg(rgb(palette.surface_elevated)))
            .on_click(cx.listener(|panel, _, _, cx| {
                panel.with_app(cx, |app, cx| {
                    app.toggle_ai_background_execution(cx);
                });
            }))
            .child(
                div()
                    .mt(px(1.))
                    .size(px(14.))
                    .rounded_sm()
                    .border_1()
                    .border_color(if enabled {
                        rgb(palette.link)
                    } else {
                        rgb(palette.border)
                    })
                    .bg(if enabled {
                        rgb(palette.link)
                    } else {
                        rgb(palette.input)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(palette.bg))
                    .when(enabled, |this| {
                        this.child(
                            svg()
                                .size(px(11.))
                                .path("icons/check.svg")
                                .text_color(rgb(palette.bg)),
                        )
                    }),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_0()
                    .child(
                        div()
                            .id("ai-background-execution-help")
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .font_weight(FontWeight(600.))
                            .text_color(rgb(palette.text))
                            .child(t!("ai.backgroundAgentExecution"))
                            .child(
                                svg()
                                    .size(px(12.))
                                    .path("icons/menu/info.svg")
                                    .text_color(rgb(palette.text_muted)),
                            )
                            .tooltip(|window, cx| {
                                NyaTooltip::new(t!("ai.backgroundAgentExecutionHelp"))
                                    .build(window, cx)
                            }),
                    )
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(t!("ai.backgroundAgentExecutionDesc")),
                    ),
            )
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
        let title: SharedString = title.into();
        let detail: SharedString = detail.into();
        let palette = self.palette();
        div()
            .id(SharedString::from(id))
            .debug_selector(move || id.to_string())
            .px_3()
            .py_2()
            .flex()
            .items_start()
            .gap_2()
            .cursor_pointer()
            .hover(move |this| this.bg(rgb(palette.surface_elevated)))
            .flex_none()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_0()
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .font_weight(FontWeight(600.))
                            .text_color(if selected {
                                rgb(palette.link)
                            } else {
                                rgb(palette.text)
                            })
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(detail),
                    ),
            )
            .child(
                div()
                    .size(px(14.))
                    .flex_none()
                    .text_color(rgb(palette.link))
                    .when(selected, |this| {
                        this.child(
                            svg()
                                .size(px(13.))
                                .path("icons/check.svg")
                                .text_color(rgb(palette.link)),
                        )
                    }),
            )
    }

    fn ai_history_popover(
        &self,
        snapshot: &AiPanelSnapshot,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = snapshot.chrome.palette;
        let query = snapshot.history_query.trim().to_lowercase();
        let filtered: Vec<_> = snapshot
            .history_sessions
            .iter()
            .filter(|session| {
                query.is_empty()
                    || session.title.to_lowercase().contains(&query)
                    || session.id.to_lowercase().contains(&query)
            })
            .cloned()
            .collect();
        let total_count = snapshot.history_sessions.len();
        let filtered_count = filtered.len();
        let mut grouped = [
            (t!("ai.historyCurrentTerminal"), Vec::new()),
            (t!("ai.historySameConnection"), Vec::new()),
            (t!("ai.historyOtherSessions"), Vec::new()),
        ];
        for session in filtered {
            let group = if session.scope.r#type == AiSessionScopeType::Terminal
                && session.scope.target_id == snapshot.owner_terminal_id
                && snapshot.owner_terminal_id.is_some()
            {
                0
            } else if snapshot
                .owner_connection_id
                .as_ref()
                .is_some_and(|connection_id| {
                    session.connection_id.as_ref() == Some(connection_id)
                        || session.scope.connection_ids.contains(connection_id)
                })
            {
                1
            } else {
                2
            };
            grouped[group].1.push(session);
        }
        let mut search_input = snapshot.history_search_input.as_ref().map(|field| {
            NyaSearchInput::new("ai-history-search", field)
                .metrics(snapshot.chrome.metrics)
                .on_key_down(
                    cx.listener(|panel, event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" {
                            cx.stop_propagation();
                            panel.with_app(cx, |app, cx| {
                                app.close_ai_history(window, cx);
                            });
                        }
                    }),
                )
        });
        if !snapshot.history_query.is_empty()
            && let Some(input) = search_input.take()
        {
            search_input = Some(
                input.trailing(
                    div()
                        .id(SharedString::from("ai-history-search-clear"))
                        .size(px(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_sm()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .cursor_pointer()
                        .hover(move |this| {
                            this.bg(rgb(palette.surface_elevated))
                                .text_color(rgb(palette.text))
                        })
                        .on_click(cx.listener(|panel, _, _, cx| {
                            panel.with_app(cx, |app, cx| {
                                app.ai.clear_history_query();
                                app.reset_text_input("ai.history-search", "", cx);
                            });
                        }))
                        .child(
                            svg()
                                .size(px(13.))
                                .path("icons/window/close.svg")
                                .text_color(rgb(palette.text_muted)),
                        ),
                ),
            );
        }

        let mut rows = div().flex().flex_col().gap_1().p_2();
        if filtered_count == 0 {
            rows = rows.child(
                div()
                    .py_4()
                    .text_center()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_dimmed))
                    .child(if snapshot.history_pending {
                        t!("ai.historyLoading")
                    } else if total_count == 0 {
                        t!("ai.noHistory")
                    } else {
                        t!("ai.noHistoryMatches")
                    }),
            );
        } else {
            for (group, sessions) in grouped {
                if sessions.is_empty() {
                    continue;
                }
                rows = rows.child(
                    div()
                        .px_2()
                        .py_1()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(palette.text_dimmed))
                        .child(group),
                );
                for (date, date_sessions) in group_ai_sessions_by_date(&sessions) {
                    rows = rows.child(
                        div()
                            .px_2()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_dimmed))
                            .child(t!(date.label_key())),
                    );
                    for session in date_sessions {
                        let session_id = session.id.clone();
                        let delete_id = session.id.clone();
                        let active = snapshot.current_ai_session_id == session.id;
                        let occupied = snapshot
                            .history_running_ids
                            .iter()
                            .any(|id| id == &session.id);
                        let open_disabled =
                            snapshot.history_pending || snapshot.running || occupied;
                        let delete_disabled = snapshot.history_pending || occupied;
                        rows = rows.child(
                            div()
                                .id(SharedString::from(format!("ai-session-{}", session.id)))
                                .debug_selector({
                                    let id = session.id.clone();
                                    move || format!("ai-history-session-{id}")
                                })
                                .min_h(px(snapshot.chrome.metrics.choose(32., 28.)))
                                .px_2()
                                .rounded_md()
                                .flex()
                                .items_center()
                                .gap_1()
                                .bg(if active {
                                    rgb(palette.hover)
                                } else {
                                    rgba(0x00000000)
                                })
                                .hover(move |this| this.bg(rgb(palette.surface_elevated)))
                                .child(
                                    div()
                                        .id(SharedString::from(format!(
                                            "ai-session-open-{}",
                                            session.id
                                        )))
                                        .min_w_0()
                                        .flex_1()
                                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                        .text_color(rgb(palette.text))
                                        .overflow_hidden()
                                        .when(!open_disabled, |this| this.cursor_pointer())
                                        .when(open_disabled, |this| this.opacity(0.5))
                                        .child(truncate_preview(&session.title, 28))
                                        .on_click(cx.listener(move |panel, _, _, cx| {
                                            if open_disabled {
                                                return;
                                            }
                                            let session_id = session_id.clone();
                                            panel.with_app(cx, move |app, cx| {
                                                app.load_ai_session_messages(session_id, cx);
                                            });
                                        })),
                                )
                                .child(
                                    div()
                                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                        .text_color(rgb(palette.text_dimmed))
                                        .child(format!(
                                            "{}{}",
                                            agent_kind_label(
                                                &session.agent_kind,
                                                &snapshot.agent_choices
                                            ),
                                            if occupied {
                                                t!("ai.historyInUse")
                                            } else if session.backend_metadata.as_ref().is_some_and(
                                                |metadata| metadata.external_binding.is_some()
                                            ) {
                                                t!("ai.historyResume")
                                            } else {
                                                "".into()
                                            }
                                        )),
                                )
                                .child(svg_icon_button(
                                    format!("ai-session-delete-{}", session.id),
                                    "icons/fe/delete.svg",
                                    14.,
                                    t!("common.delete").to_string(),
                                    palette,
                                    cx.listener(move |panel, _, window, cx| {
                                        if delete_disabled {
                                            return;
                                        }
                                        let delete_id = delete_id.clone();
                                        panel.with_app(cx, move |app, cx| {
                                            app.open_ai_delete_history_confirm(
                                                delete_id, window, cx,
                                            );
                                        });
                                    }),
                                )),
                        );
                    }
                }
            }
        }

        div()
            .id(SharedString::from("ai-history-popover"))
            .debug_selector(|| "ai-history-popover".to_string())
            .absolute()
            .top(px(4.))
            .left(px(8.))
            .right(px(8.))
            .h(px(if filtered_count == 0 { 156. } else { 352. }))
            .max_h(gpui::relative(0.95))
            .rounded_md()
            .border_1()
            .border_color(rgb(palette.border))
            .bg(snapshot.chrome.surface)
            .shadow_lg()
            .flex()
            .flex_col()
            .overflow_hidden()
            .occlude()
            .on_mouse_down_out(
                cx.listener(|panel, event: &gpui::MouseDownEvent, window, cx| {
                    if event.button == MouseButton::Left {
                        panel.with_app(cx, |app, cx| {
                            app.dismiss_floating_ai_menu_on_outside_press(window, cx);
                        });
                    }
                }),
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when_some(search_input, |this, search_input| {
                this.child(
                    div()
                        .flex_none()
                        .p_2()
                        .border_b_1()
                        .border_color(rgb(palette.border))
                        .child(search_input),
                )
            })
            .child(
                div()
                    .h(px(32.))
                    .flex_none()
                    .px_2()
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(palette.text))
                            .child(if snapshot.history_pending {
                                t!("ai.historyLoading")
                            } else {
                                t!("ai.history")
                            }),
                    )
                    .child(
                        div()
                            .id(SharedString::from("ai-history-clear-all"))
                            .h(px(22.))
                            .px_2()
                            .rounded_sm()
                            .flex()
                            .items_center()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(if snapshot.history_actions_disabled {
                                rgb(palette.border)
                            } else {
                                rgb(palette.text_muted)
                            })
                            .when(!snapshot.history_actions_disabled, |this| {
                                this.cursor_pointer().hover(move |this| {
                                    this.bg(rgb(palette.surface_elevated))
                                        .text_color(rgb(palette.text))
                                })
                            })
                            .on_click(cx.listener(|panel, _, window, cx| {
                                panel.with_app(cx, |app, cx| {
                                    if app.ai.history_actions_are_disabled() {
                                        return;
                                    }
                                    app.open_ai_clear_history_confirm(window, cx);
                                });
                            }))
                            .child(t!("ai.clearHistory")),
                    ),
            )
            .when(
                snapshot.agent_kind != AiAgentKind::Nyaterm && !snapshot.messages.is_empty(),
                |this| {
                    this.child(
                        div().px_2().py_1().child(
                            nyaterm_ui::NyaButton::new(
                                "ai-new-from-history",
                                t!("ai.acp.newFromHistory"),
                            )
                            .small()
                            .full_width()
                            .disabled(snapshot.running)
                            .on_click(cx.listener(
                                |panel, _, _, cx| {
                                    panel.with_app(cx, |app, cx| {
                                        app.new_ai_chat_from_history(cx);
                                        app.ai.close_history();
                                        app.defer_ai_panel_snapshot_flush(cx);
                                    })
                                },
                            )),
                        ),
                    )
                },
            )
            .when_some(snapshot.history_error.as_ref(), |this, error| {
                this.child(
                    div()
                        .flex_none()
                        .max_h(px(42.))
                        .overflow_hidden()
                        .px_2()
                        .py_1()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.danger))
                        .child(format!("{}: {error}", t!("ai.historyLoadFailed"))),
                )
            })
            .child(
                div()
                    .id(SharedString::from("ai-history-scroll"))
                    .debug_selector(|| "ai-history-viewport".to_string())
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(
                        div()
                            .id("ai-history-list")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.history_scroll)
                            .child(rows),
                    )
                    .vertical_scrollbar(&self.history_scroll),
            )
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
            rust_i18n::locale().to_string(),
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

fn agent_kind_label(kind: &AiAgentKind, choices: &[(AiAgentKind, String, bool)]) -> String {
    if let Some((_, name, _)) = choices
        .iter()
        .find(|(candidate, _, _)| nyaterm_core::ai::external_agents::same_agent(kind, candidate))
    {
        return name.clone();
    }
    match kind {
        AiAgentKind::Nyaterm => "NyaTerm",
        AiAgentKind::Acp(id) => return format!("ACP · {}", nyaterm_core::truncate_preview(id, 12)),
        AiAgentKind::Codex => "Codex",
        AiAgentKind::ClaudeCode => "Claude",
    }
    .into()
}

fn ai_agent_status_badge(snapshot: &AiPanelSnapshot) -> impl IntoElement {
    let palette = snapshot.chrome.palette;
    div()
        .min_w_0()
        .flex_1()
        .h(px(28.))
        .px_2()
        .flex()
        .items_center()
        .rounded_md()
        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
        .text_color(rgb(palette.text_muted))
        .child(
            div()
                .min_w_0()
                .text_ellipsis()
                .child(snapshot.external_model_label.clone()),
        )
}

fn ai_menu_heading(palette: ThemePalette, label: impl Into<SharedString>) -> impl IntoElement {
    div()
        .h(px(24.))
        .flex_none()
        .px_2()
        .flex()
        .items_center()
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(palette.text_muted))
        .child(label.into())
}

fn ai_model_provider_badge(
    palette: ThemePalette,
    kind: Option<&AiProviderKind>,
    image: Option<&Arc<RenderImage>>,
) -> gpui::AnyElement {
    if let Some(image) = image {
        return img(image.clone())
            .size(px(16.))
            .flex_none()
            .rounded_full()
            .into_any_element();
    }
    let path = match kind {
        Some(AiProviderKind::Openai) => "icons/settings/openai.svg",
        Some(AiProviderKind::Anthropic) => "icons/settings/anthropic.svg",
        Some(AiProviderKind::Gemini) => "icons/settings/gemini.svg",
        Some(AiProviderKind::Deepseek) => "icons/settings/deepseek.svg",
        Some(AiProviderKind::Xai) => "icons/settings/xai.svg",
        Some(AiProviderKind::Zai) => "icons/settings/zai.svg",
        Some(AiProviderKind::Ollama) => "icons/settings/ollama.svg",
        Some(AiProviderKind::Mimo) => "icons/settings/mimo.svg",
        _ => "icons/settings/cloud.svg",
    };
    div()
        .size(px(16.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .when(kind == Some(&AiProviderKind::Cohere), |this| {
            this.text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.accent))
                .child("C")
        })
        .when(kind != Some(&AiProviderKind::Cohere), |this| {
            this.child(
                svg()
                    .size(px(14.))
                    .path(path)
                    .text_color(rgb(palette.accent)),
            )
        })
        .into_any_element()
}

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::features) enum ComposerPicker {
    Sessions,
    Skills,
    Notes,
}
