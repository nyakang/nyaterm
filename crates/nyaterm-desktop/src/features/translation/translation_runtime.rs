use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;

use futures::StreamExt as _;
use gpui::{Context, IntoElement, SharedString, Window, div, prelude::*, px, rgb};
use nyaterm_core::TranslationSettings;
use nyaterm_store::StoreDomain;
use nyaterm_ui::text::NyaTextStyle;
use nyaterm_ui::{NyaDialogWindowExt as _, NyaScrollable, NyaSelectableText};

use crate::features::NyaTermApp;
use crate::http::translation::translate_text;
use crate::models::TranslateInputField;
use crate::widgets::small_button;

use super::state::TranslateJobResult;
use super::state::settings::TranslationProvider;

impl NyaTermApp {
    pub(in crate::features) fn test_translation_connection(
        &mut self,
        provider: TranslationProvider,
        cx: &mut Context<Self>,
    ) {
        self.test_translation_connection_using(
            provider,
            |provider, settings| {
                // Drop provider errors here: they can contain response bodies or signed
                // request URLs. The settings projection receives only success/failure.
                translate_text(provider.id(), "Hello", &settings.target_language, &settings).is_ok()
            },
            cx,
        );
    }

    fn test_translation_connection_using(
        &mut self,
        provider: TranslationProvider,
        run: impl FnOnce(TranslationProvider, TranslationSettings) -> bool + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some((token, settings)) = self.translation.begin_connection_test(provider) else {
            return;
        };
        let task = self
            .blocking_jobs
            .submit_task("translation-connection-test", move |_| {
                run(provider, settings)
            });
        self.request_settings_panel_refresh(cx);
        match task {
            Ok(task) => {
                cx.spawn(async move |this, cx| {
                    let succeeded = matches!(task.await, Ok(true));
                    let _ = this.update(cx, |app, cx| {
                        app.translation.finish_connection_test(token, succeeded);
                        app.request_settings_panel_refresh(cx);
                    });
                })
                .detach();
            }
            Err(_) => {
                self.translation.finish_connection_test(token, false);
                self.request_settings_panel_refresh(cx);
            }
        }
    }

    pub(in crate::features) fn run_translation(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(request) = self.translation.begin_run() else {
            cx.notify();
            return;
        };
        let (tx, provider, target_language, text, settings) = request.into_parts();
        let rejected_tx = tx.clone();
        if let Err(error) = self.blocking_jobs.submit_detached("translation", move |_| {
            let result = translate_text(&provider, &text, &target_language, &settings);
            let _ = tx.unbounded_send(TranslateJobResult::new(result));
        }) {
            let _ = rejected_tx.unbounded_send(TranslateJobResult::new(Err(error.to_string())));
        }
        cx.notify();
    }

    pub(in crate::features) fn save_translation_settings(&mut self, cx: &mut Context<Self>) {
        let next = self.translation.pending_settings();
        if self.defer_settings_persistence(cx) {
            self.translation.settings_staged(next);
            return;
        }
        if let Some((generation, snapshot)) = self.translation.queue_settings_persistence() {
            self.submit_translation_settings_save(generation, snapshot, cx);
        }
        cx.notify();
    }

    fn submit_translation_settings_save(
        &mut self,
        generation: u64,
        snapshot: TranslationSettings,
        cx: &mut Context<Self>,
    ) {
        let request = nyaterm_store::store_mutation(StoreDomain::Settings, move |store| {
            store.save_translation_settings(snapshot)
        });
        let task = match self.store_ui.try_submit(generation, request) {
            Ok(task) => task,
            Err(error) => {
                self.translation
                    .finish_settings_persistence(generation, false);
                self.translation.settings_save_failed(error);
                self.settings
                    .update_store_status(self.translation.status().to_string(), false);
                cx.notify();
                return;
            }
        };
        cx.spawn(async move |this, cx| {
            let event = task.await;
            let _ = this.update(cx, |this, cx| {
                let mut completion = this
                    .translation
                    .finish_settings_persistence(event.generation, event.outcome.is_ok());
                if completion.apply_result()
                    && let Ok(saved) = event.outcome.as_ref()
                {
                    this.translation.settings_saved(saved.clone());
                    this.request_shared_state_refresh(
                        crate::app_shell::SharedStateDomain::Translation,
                        cx,
                    );
                }
                if completion.report_result() {
                    if let Err(error) = event.outcome {
                        this.translation.settings_save_failed(error);
                    }
                    this.settings.update_store_status(
                        this.translation.status().to_string(),
                        completion.apply_result(),
                    );
                }
                if let Some((generation, snapshot)) = completion.take_next() {
                    this.submit_translation_settings_save(generation, snapshot, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::features) fn clear_translation_secret(
        &mut self,
        provider: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.translation.clear_secret(provider);
        self.reset_translation_settings_inputs(cx);
        self.request_settings_panel_refresh(cx);
        cx.notify();
    }

    /// Apply an edit from one of the translation inputs.
    pub(in crate::features) fn apply_translate_input(
        &mut self,
        field: TranslateInputField,
        text: String,
        cx: &mut Context<Self>,
    ) {
        self.translation.edit_input(field, text);
        if field.is_settings_field() {
            self.request_settings_panel_refresh(cx);
        }
        cx.notify();
    }

    pub(in crate::features) fn open_translation_dialog(
        &mut self,
        text: String,
        provider: String,
        provider_label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.translation.open_dialog(text, provider, provider_label) {
            cx.notify();
            return;
        }
        self.open_content_dialog(
            t!("translation.title").to_string(),
            540.,
            |app, _, cx| app.translation_dialog_content(cx).into_any_element(),
            |app, cx| {
                app.translation.close_dialog();
                cx.notify();
            },
            window,
            cx,
        );
        // Kick off immediately (Tauri TranslationDialog behavior).
        if !self.translation.is_pending() {
            self.run_translation(window, cx);
        } else {
            cx.notify();
        }
    }

    pub(in crate::features) fn close_translation_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.translation.close_dialog() {
            window.close_nya_dialog(cx);
            cx.notify();
        }
    }

    pub(in crate::features) fn translation_dialog_content(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let Some(dialog) = self.translation.dialog_snapshot() else {
            return div().into_any_element();
        };
        let provider_label = dialog.provider_label.clone();
        let source = dialog.source_text.clone();
        let pending = self.translation.is_pending();
        let status = self.translation.status().to_string();
        let source_label = t!("translation.sourceText");
        let translated_label = t!("translation.translatedText");
        let loading_label = t!("translation.loading");
        let error_label = t!("translation.error");
        let copy_label = t!("translation.copy");
        let close_label = t!("translation.close");
        let copied_label = t!("translation.copied");
        let result = self.translation.result_snapshot();
        let detected = result
            .as_ref()
            .map(|item| item.detected_language.clone())
            .filter(|s| !s.trim().is_empty());
        let translated = result
            .as_ref()
            .map(|item| item.translated.clone())
            .unwrap_or_default();
        let can_copy = !translated.trim().is_empty();
        let error_detail = status
            .strip_prefix("translation failed:")
            .map(str::trim)
            .filter(|detail| !detail.is_empty());
        let detected_label = detected
            .as_ref()
            .map(|language| t!("translation.detectedLang", lang = language));

        let source_box = div()
            .id(SharedString::from("translation-dialog-source"))
            .debug_selector(|| "translation-dialog-source".to_string())
            .rounded(radius::SMALL)
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.input))
            .p_3()
            .max_h(px(120.))
            .overflow_y_scrollbar()
            .text_sm()
            .line_height(gpui::rems(1.25))
            .whitespace_normal()
            .text_color(rgb(palette.text))
            .child(
                div()
                    .min_w_0()
                    .w_full()
                    .debug_selector(|| "translation-dialog-source-text".to_string())
                    .child(
                        NyaSelectableText::new("translation-dialog-source-text-view", source)
                            .style(NyaTextStyle::default().foreground(palette.text)),
                    ),
            );

        let mut result_box = div()
            .id(SharedString::from("translation-dialog-result"))
            .debug_selector(|| "translation-dialog-result".to_string())
            .rounded(radius::SMALL)
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.input))
            .p_3()
            .min_h(px(60.))
            .max_h(px(200.))
            .overflow_y_scrollbar()
            .text_sm()
            .line_height(gpui::rems(1.25))
            .whitespace_normal()
            .text_color(rgb(palette.text));
        if pending {
            result_box = result_box.child(
                div()
                    .text_color(rgb(palette.text_muted))
                    .child(loading_label),
            );
        } else if let Some(detail) = error_detail {
            result_box = result_box.child(
                div()
                    .text_color(rgb(palette.danger))
                    .child(format!("{error_label}: {detail}")),
            );
        } else if !translated.is_empty() {
            result_box = result_box.child(
                div()
                    .min_w_0()
                    .w_full()
                    .debug_selector(|| "translation-dialog-result-text".to_string())
                    .child(
                        NyaSelectableText::new("translation-dialog-result-text-view", translated)
                            .style(NyaTextStyle::default().foreground(palette.text)),
                    ),
            );
        }

        div()
            .id(SharedString::from("translation-dialog-content"))
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div().flex().items_center().gap_2().child(
                    div()
                        .px_2()
                        .py(px(2.))
                        .rounded(radius::SMALL)
                        .bg(rgb(palette.surface))
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(provider_label),
                ),
            )
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(source_label),
            )
            .child(source_box)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(translated_label),
                    )
                    .when_some(detected_label, |this, label| {
                        this.child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .text_color(rgb(palette.text_dimmed))
                                .child(label),
                        )
                    }),
            )
            .child(result_box)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        div()
                            .when(!can_copy, |this| this.opacity(0.45))
                            .child(small_button(
                                palette,
                                "translation-dialog-copy",
                                copy_label,
                                cx.listener(move |this, _, _, cx| {
                                    if let Some(result) = this.translation.result_snapshot() {
                                        this.copy_text_with_feedback(
                                            "copy-translation",
                                            result.translated,
                                            cx,
                                        );
                                        this.translation
                                            .mark_result_copied(copied_label.to_string());
                                        cx.notify();
                                    }
                                }),
                            )),
                    )
                    .child(small_button(
                        palette,
                        "translation-dialog-close",
                        close_label,
                        cx.listener(|this, _, window, cx| {
                            this.close_translation_dialog(window, cx);
                        }),
                    )),
            )
            .into_any_element()
    }

    /// Deliver translation results as they arrive.
    ///
    /// Started once at window open. Before this the runtime tick polled
    /// `rx.try_recv`, which meant a result waited for the next tick and forced
    /// `runtime_quiet_tick_allowed` to carry a `translation` term to keep that
    /// wait short.
    pub(in crate::features) fn start_translation_event_drain(&mut self, cx: &mut Context<Self>) {
        let Some(mut rx) = self.translation.take_event_receiver() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            while let Some(event) = rx.next().await {
                if this
                    .update(cx, |this, cx| {
                        if this.translation.apply_event(event) {
                            this.shell.set_status(this.translation.status().to_string());
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests;
