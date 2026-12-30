use crate::features::formatting::{session_kind_label, short_id};
use crate::features::perf::record_gpui_perf_sample;
use crate::features::recording::state::RecordingPanelRowLayout;
use crate::features::{NyaTermApp, runtime_jobs::await_blocking_job, text_inputs::TextInputSetup};

use gpui::{
    AnyElement, App, ClickEvent, Context, FontWeight, IntoElement, KeyDownEvent, SharedString,
    Window, div, list, prelude::*, px, rgb, rgba, svg,
};

use nyaterm_i18n::t;
use nyaterm_recording::{
    library::{RecordingFileMetadata, RecordingLibrary, is_cast_path},
    recording::{RecordingMode, RecordingStatus, RecordingStatusState},
};
use nyaterm_transport::SessionInfo;
use nyaterm_ui::{NyaDropdownMenu, NyaMenuItem, NyaScrollable, NyaSearchInput};
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone)]
struct RecordingSessionPanelRow {
    session: SessionInfo,
    display_name: String,
    status: Option<RecordingStatus>,
    recording_file: Option<Arc<RecordingFileMetadata>>,
}

pub(in crate::features) struct RecordingSessionsPanelModel {
    total_count: usize,
    rows: Arc<Vec<RecordingSessionPanelRow>>,
    query_active: bool,
}

impl RecordingSessionsPanelModel {
    pub(in crate::features) fn count_label(&self) -> String {
        session_panel_count_label(self.total_count, self.rows.len(), self.query_active)
    }
}

impl NyaTermApp {
    pub(in crate::features) fn recording_sessions_panel_model(
        &mut self,
        cx: &mut Context<Self>,
    ) -> RecordingSessionsPanelModel {
        self.ensure_recording_library_scan(cx);
        let started_at = Instant::now();
        let sessions = self.sorted_active_sessions();
        let library_files = self.recording.library_files();
        let active_paths = self.recording.active_recording_paths();
        let history_files = library_files
            .iter()
            .filter(|file| !active_paths.contains(&file.path))
            .collect::<Vec<_>>();
        let total_count = sessions.len() + history_files.len();
        let query = self.recording_session_filter_query();
        let query_active = !query.is_empty();
        let mut rows = sessions
            .into_iter()
            .filter_map(|session| {
                let display_name = self.session.display_name_by_info(&session);
                recording_session_matches_query(&session, &display_name, &query).then_some(
                    RecordingSessionPanelRow {
                        status: self.recording.status(&session.id),
                        session,
                        display_name,
                        recording_file: None,
                    },
                )
            })
            .collect::<Vec<_>>();
        rows.extend(history_files.into_iter().filter_map(|file| {
            let display_name = recording_file_display_name(file);
            let session = recording_file_session_info(file);
            recording_session_matches_query(&session, &display_name, &query).then_some(
                RecordingSessionPanelRow {
                    session,
                    display_name,
                    status: None,
                    recording_file: Some(file.clone()),
                },
            )
        }));
        let model = RecordingSessionsPanelModel {
            total_count,
            rows: Arc::new(rows),
            query_active,
        };
        record_gpui_perf_sample(
            "recording_sessions_model",
            started_at.elapsed(),
            self.gpui_perf_context(model.rows.len(), None),
        );
        model
    }

    fn ensure_recording_library_scan(&mut self, cx: &mut Context<Self>) {
        let configured = self.settings.summary().recording_path.trim().to_owned();
        let Some(generation) = self.recording.begin_library_scan(configured.clone().into()) else {
            return;
        };
        let config_dir = self.runtime.config_dir().to_path_buf();
        let task = self
            .blocking_jobs
            .submit_task("recording-library-scan", move |_| {
                let root = Self::recording_base_path(&configured, &config_dir);
                RecordingLibrary::new(&root)
                    .scan()
                    .map(|files| (root, files))
                    .map_err(|error| error.to_string())
            });
        cx.spawn(async move |this, cx| {
            let result = await_blocking_job(task).await.and_then(|result| result);
            let _ = this.update(cx, |this, cx| {
                if this
                    .recording
                    .finish_library_scan(generation, result)
                    .is_err()
                {
                    this.shell
                        .set_status(t!("recording.scanFailed").to_string());
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn choose_recording(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("recording.openLog").into_owned().into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = picker.await
                && let Some(path) = paths.into_iter().next()
            {
                let _ = this.update(cx, |this, cx| {
                    if is_cast_path(&path) {
                        this.open_recording_playback(path, cx);
                    } else {
                        cx.open_with_system(&path);
                        this.shell.set_status(t!("recording.opened").to_string());
                    }
                });
            }
        })
        .detach();
    }

    pub(in crate::features) fn recording_panel(
        &mut self,
        model: RecordingSessionsPanelModel,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let RecordingSessionsPanelModel {
            total_count,
            rows,
            query_active: _,
        } = model;
        let palette = self.theme_palette();
        let active_session_id = self.session.active_id_owned();
        let no_sessions_label = t!("panel.noActiveSessions").to_string();
        let no_matches_label = t!("activeSessions.noMatches").to_string();
        let search_placeholder = t!("recording.searchPlaceholder").to_string();
        let search_draft = self.recording.search_draft().to_string();
        let search_field = self.text_input(
            "recording.search",
            &search_draft,
            TextInputSetup::placeholder(search_placeholder),
            cx,
        );

        let list_scroll = self.recording.panel_list(
            rows.iter()
                .map(|row| RecordingPanelRowLayout {
                    session_id: row.session.id.clone(),
                    has_path: row.recording_file.is_some()
                        || row
                            .status
                            .as_ref()
                            .and_then(|status| status.file_path.as_ref())
                            .is_some_and(|path| !path.as_os_str().is_empty()),
                    has_error: row.status.as_ref().is_some_and(|status| {
                        matches!(
                            status.state,
                            RecordingStatusState::Degraded | RecordingStatusState::Failed
                        )
                    }),
                })
                .collect(),
        );
        let session_list: AnyElement = if total_count == 0 {
            div()
                .id(SharedString::from("recording-session-list"))
                .flex_1()
                .min_h_0()
                .child(crate::widgets::empty_panel_with_icon(
                    no_sessions_label,
                    palette,
                    "icons/record.svg",
                ))
                .into_any_element()
        } else if rows.is_empty() {
            div()
                .id(SharedString::from("recording-session-list"))
                .flex_1()
                .min_h_0()
                .child(crate::widgets::empty_panel_with_icon(
                    no_matches_label,
                    palette,
                    "icons/record.svg",
                ))
                .into_any_element()
        } else {
            list(
                list_scroll.clone(),
                cx.processor(move |this, index: usize, _, cx| {
                    let row = rows[index].clone();
                    div()
                        .px_2()
                        .pb_1()
                        .flex_none()
                        .child(this.recording_session_row(row, active_session_id.as_deref(), cx))
                        .into_any_element()
                }),
            )
            .flex_1()
            .min_h_0()
            .into_any_element()
        };

        // Tauri RecordingPanel: PanelHeader(meta count) + search strip + dense session rows.
        // Shared stack already renders PanelHeader; body is search + list only.
        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(self.shell_transparent_color(palette.surface))
            .child(
                div()
                    .h(px(40.))
                    .flex_none()
                    .px_2()
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .bg(self.shell_transparent_color(palette.section_header))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().relative().flex_1().min_w_0().child(
                        NyaSearchInput::new("recording-session-search", &search_field).on_key_down(
                            cx.listener(|this, event: &KeyDownEvent, _, cx| {
                                if event.keystroke.key == "escape" {
                                    cx.stop_propagation();
                                    this.recording.clear_search_draft();
                                    this.reset_text_input("recording.search", "", cx);
                                    this.shell
                                        .set_status(t!("recording.searchCleared").to_string());
                                    cx.notify();
                                }
                            }),
                        ),
                    ))
                    .child(recording_action_svg_button(
                        palette,
                        "recording-open-file",
                        "icons/session/folder-open.svg",
                        rgb(palette.text_muted),
                        t!("recording.openLog"),
                        true,
                        cx.listener(|this, _, _, cx| this.choose_recording(cx)),
                    ))
                    .child(recording_action_svg_button(
                        palette,
                        "recording-refresh",
                        "icons/fe/refresh.svg",
                        rgb(palette.text_muted),
                        t!("common.refresh"),
                        true,
                        cx.listener(|this, _, _, cx| {
                            this.recording.mark_library_dirty();
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .py_2()
                    .child(session_list)
                    .vertical_scrollbar(&list_scroll),
            )
    }

    fn recording_session_row(
        &mut self,
        row: RecordingSessionPanelRow,
        active_session_id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let RecordingSessionPanelRow {
            session,
            display_name,
            status,
            recording_file,
        } = row;
        let palette = self.theme_palette();
        let session_id = session.id.clone();
        let start_session_id = session.id.clone();
        let select_session_id = session.id.clone();
        let menu_session_id = session.id.clone();
        let click_recording_file = recording_file.clone();
        let is_playback =
            recording_file.is_some() || crate::models::is_playback_session_id(&session.id);
        let finished = self.recording.playback_finished(&session.id);
        let paused = self.recording.playback_paused(&session.id);
        let play_path = recording_file.as_ref().map(|file| file.path.clone());
        let is_current = active_session_id == Some(session.id.as_str());
        let is_recording = status.is_some();
        let is_busy = self.recording.busy_action(&session.id).is_some();
        let is_problem = status.as_ref().is_some_and(|status| {
            matches!(
                status.state,
                RecordingStatusState::Degraded | RecordingStatusState::Failed
            )
        });
        let status_label = match status.as_ref().map(|status| status.state) {
            Some(RecordingStatusState::Failed) => t!("recording.failed"),
            Some(RecordingStatusState::Degraded) => t!("recording.degraded"),
            _ => t!("recording.recording"),
        }
        .to_string();
        let summary = if let Some(file) = recording_file.as_ref() {
            let compressed = if file.compressed { " · zstd" } else { "" };
            let graphics = if file.cast.has_binary_graphics {
                format!(" · {}", t!("recording.binaryGraphics"))
            } else {
                String::new()
            };
            format!(
                "{} · {} · {}{}{}",
                t!("recording.asciicast"),
                format_recording_duration(file.cast.duration),
                format_recording_bytes(file.size_bytes),
                compressed,
                graphics
            )
        } else if is_playback {
            if finished {
                t!("recording.finished").to_string()
            } else if paused {
                t!("recording.paused").to_string()
            } else {
                t!("recording.readOnly").to_string()
            }
        } else {
            status.as_ref().map_or_else(
                || short_id(&session.id).to_string(),
                |status| {
                    format!(
                        "{} · {}",
                        match status.mode {
                            RecordingMode::Transcript => "Transcript",
                            RecordingMode::Raw => "Raw",
                            RecordingMode::Asciicast => "Asciicast",
                        },
                        format_recording_bytes(status.written_bytes)
                    )
                },
            )
        };
        let path = recording_file
            .as_ref()
            .map(|file| file.path.clone())
            .or_else(|| status.as_ref().and_then(|status| status.file_path.clone()))
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let error = if is_problem {
            status
                .as_ref()
                .and_then(|status| status.last_error.clone())
                .filter(|error| !error.is_empty())
                .unwrap_or_else(|| status_label.clone())
        } else {
            String::new()
        };
        let app = cx.entity().downgrade();

        div()
            .id(SharedString::from(format!(
                "recording-session-row-{session_id}"
            )))
            .debug_selector({
                let session_id = session_id.clone();
                move || format!("recording-session-row-{session_id}")
            })
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .rounded_md()
            .p_2()
            .border_1()
            .border_color(if is_current {
                rgba((palette.primary << 8) | 0x73)
            } else {
                rgba(0x00000000)
            })
            .when(is_busy, |this| this.opacity(0.72))
            .flex()
            .items_start()
            .gap_2()
            .cursor_pointer()
            .hover(|this| this.bg(rgb(palette.hover)))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(path) = click_recording_file.as_ref().map(|file| file.path.clone()) {
                    this.open_recording_playback(path, cx);
                } else {
                    this.select_session(select_session_id.clone(), cx);
                }
            }))
            .child(
                div()
                    .id(SharedString::from(format!(
                        "recording-session-state-{session_id}"
                    )))
                    .mt(px(6.))
                    .size(px(8.))
                    .rounded_full()
                    .flex_none()
                    .bg(rgb(if is_problem {
                        palette.warning
                    } else if is_recording {
                        palette.danger
                    } else {
                        palette.success
                    }))
                    .when(is_recording, |this| {
                        this.tooltip(move |window, cx| {
                            nyaterm_ui::NyaTooltip::new(status_label.clone()).build(window, cx)
                        })
                    }),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .min_h(px(20.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                recording_text_line(
                                    format!("recording-session-name-{session_id}"),
                                    display_name,
                                    palette.text,
                                )
                                .flex_1()
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .font_weight(FontWeight(600.)),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .px_1()
                                    .rounded_sm()
                                    .bg(rgb(palette.hover))
                                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                    .text_color(rgb(palette.text_muted))
                                    .child(if is_playback {
                                        t!("recording.playbackTitle").to_string()
                                    } else {
                                        session_kind_label(session.kind).to_ascii_uppercase()
                                    }),
                            ),
                    )
                    .child(recording_text_line(
                        format!("recording-session-summary-{session_id}"),
                        summary,
                        palette.text_dimmed,
                    ))
                    .when(!path.is_empty(), |this| {
                        this.child(recording_text_line(
                            format!("recording-session-path-{session_id}"),
                            path,
                            palette.text_dimmed,
                        ))
                    })
                    .when(!error.is_empty(), |this| {
                        this.child(recording_text_line(
                            format!("recording-session-error-{session_id}"),
                            error,
                            palette.warning,
                        ))
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_0()
                    .child(recording_action_svg_button(
                        palette,
                        format!("recording-session-toggle-{session_id}"),
                        if is_playback {
                            if play_path.is_some() || finished || paused {
                                "icons/play.svg"
                            } else {
                                "icons/transfer/pause.svg"
                            }
                        } else if is_recording {
                            "icons/session/stop.svg"
                        } else {
                            "icons/session/record.svg"
                        },
                        rgb(if is_busy {
                            palette.warning
                        } else if is_recording {
                            palette.danger
                        } else {
                            palette.text_muted
                        }),
                        if play_path.is_some() {
                            t!("recording.openLog")
                        } else if finished {
                            t!("recording.restartPlayback")
                        } else if is_playback {
                            t!("recording.pauseResume")
                        } else if is_recording {
                            t!("recording.stop")
                        } else {
                            t!("recording.start")
                        }
                        .to_string(),
                        !is_busy,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(path) = &play_path {
                                this.open_recording_playback(path.clone(), cx);
                            } else if finished {
                                this.restart_recording_playback(&start_session_id, cx);
                            } else if is_playback {
                                this.recording.toggle_playback_pause(&start_session_id);
                                cx.notify();
                            } else {
                                this.toggle_recording_for_session(&start_session_id, cx);
                            }
                        }),
                    ))
                    .child(
                        NyaDropdownMenu::new(format!("recording-session-more-{session_id}"))
                            .icon("icons/session/more.svg")
                            .icon_size(px(16.))
                            .disabled(is_busy)
                            .on_trigger(|_, _, cx| cx.stop_propagation())
                            .items_dynamic(move |_, cx| {
                                app.update(cx, |this, cx| {
                                    this.recording_panel_menu_items(
                                        &menu_session_id,
                                        recording_file.clone(),
                                        cx,
                                    )
                                })
                                .unwrap_or_default()
                            }),
                    ),
            )
    }

    pub(in crate::features) fn recording_panel_menu_items(
        &self,
        session_id: &str,
        recording_file: Option<Arc<RecordingFileMetadata>>,
        cx: &mut Context<Self>,
    ) -> Vec<NyaMenuItem> {
        let mut items = Vec::new();
        if let Some(file) = recording_file {
            let path = file.path.clone();
            let open_path = path.clone();
            items.push(
                NyaMenuItem::action(t!("recording.openLog"))
                    .icon("icons/file/description.svg")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.open_recording_playback(open_path.clone(), cx);
                    })),
            );
            let reveal_path = path.clone();
            items.push(
                NyaMenuItem::action(t!("recording.showInFolder"))
                    .icon("icons/session/folder-open.svg")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        cx.reveal_path(&reveal_path);
                        this.shell
                            .set_status(t!("recording.folderRevealed").to_string());
                    })),
            );
            let rename_path = path.clone();
            items.push(
                NyaMenuItem::action(t!("recording.rename"))
                    .icon("icons/edit.svg")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_recording_rename_dialog(rename_path.clone(), window, cx);
                    })),
            );
            let delete_path = path;
            items.push(
                NyaMenuItem::action(t!("common.delete"))
                    .icon("icons/settings/trash.svg")
                    .danger()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_recording_delete_dialog(delete_path.clone(), window, cx);
                    })),
            );
            return items;
        }
        if crate::models::is_playback_session_id(session_id) {
            let pause_session_id = session_id.to_string();
            items.push(
                NyaMenuItem::action(t!("recording.pauseResume"))
                    .disabled(self.recording.playback_finished(session_id))
                    .icon("icons/transfer/pause.svg")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(paused) =
                            this.recording.toggle_playback_pause(&pause_session_id)
                        {
                            this.shell.set_status(if paused {
                                t!("recording.paused").to_string()
                            } else {
                                t!("recording.resumed").to_string()
                            });
                            cx.notify();
                        }
                    })),
            );
            let restart_session_id = session_id.to_string();
            items.push(
                NyaMenuItem::action(t!("recording.restartPlayback"))
                    .icon("icons/fe/refresh.svg")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.restart_recording_playback(&restart_session_id, cx);
                    })),
            );
            for (label, speed) in [("0.5×", 0.5), ("1×", 1.0), ("2×", 2.0)] {
                let speed_session_id = session_id.to_string();
                items.push(
                    NyaMenuItem::action(t!("recording.speed", speed = label)).on_click(
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if this.recording.set_playback_speed(&speed_session_id, speed) {
                                this.shell
                                    .set_status(t!("recording.speed", speed = label).to_string());
                                cx.notify();
                            }
                        }),
                    ),
                );
            }
            return items;
        }
        if let Some(status) = self.recording.status(session_id) {
            let open_path = status.file_path.clone();
            let reveal_path = status.file_path;
            items.push(
                NyaMenuItem::action(t!("recording.openLog"))
                    .icon("icons/file/description.svg")
                    .disabled(open_path.is_none())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(path) = &open_path {
                            if is_cast_path(path) {
                                this.open_recording_playback(path.clone(), cx);
                            } else {
                                cx.open_with_system(path);
                                this.shell.set_status(t!("recording.opened").to_string());
                            }
                        }
                    })),
            );
            items.push(
                NyaMenuItem::action(t!("recording.showInFolder"))
                    .icon("icons/session/folder-open.svg")
                    .disabled(reveal_path.is_none())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(path) = &reveal_path {
                            cx.reveal_path(path);
                            this.shell
                                .set_status(t!("recording.folderRevealed").to_string());
                        }
                    })),
            );
        } else {
            for (label, mode, icon) in [
                (
                    t!("recording.startTranscriptLog"),
                    RecordingMode::Transcript,
                    "icons/file/description.svg",
                ),
                (
                    t!("recording.startRawLog"),
                    RecordingMode::Raw,
                    "icons/session/record.svg",
                ),
                (
                    t!("recording.startAsciicast"),
                    RecordingMode::Asciicast,
                    "icons/record.svg",
                ),
            ] {
                let session_id = session_id.to_string();
                items.push(NyaMenuItem::action(label).icon(icon).on_click(cx.listener(
                    move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.start_recording_for_session(&session_id, mode, cx);
                    },
                )));
            }
            let id = session_id.to_string();
            items.push(
                NyaMenuItem::action(t!("recording.startZstd"))
                    .icon("icons/session/record.svg")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.start_compressed_cast(&id, cx);
                    })),
            );
        }
        let save_session_id = session_id.to_string();
        items.extend([
            NyaMenuItem::separator(),
            NyaMenuItem::action(t!("recording.saveTranscript"))
                .icon("icons/session/save.svg")
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.save_session_transcript_for_session(&save_session_id, cx);
                })),
        ]);
        let is_busy = self.recording.busy_action(session_id).is_some();
        if is_busy {
            items.into_iter().map(|item| item.disabled(true)).collect()
        } else {
            items
        }
    }

    fn recording_session_filter_query(&self) -> String {
        self.recording.search_draft().trim().to_lowercase()
    }
}

fn recording_file_display_name(file: &RecordingFileMetadata) -> String {
    file.header
        .title
        .as_deref()
        .filter(|title| !title.trim().is_empty())
        .map(str::to_owned)
        .or_else(|| {
            file.path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| t!("recording.asciicast").into_owned())
}

fn recording_file_session_info(file: &RecordingFileMetadata) -> SessionInfo {
    SessionInfo {
        id: format!("recording-file:{}", file.path.display()),
        name: recording_file_display_name(file),
        kind: nyaterm_transport::SessionKind::LocalPty,
        working_dir: file.path.parent().map(std::path::Path::to_path_buf),
        cols: file.header.term.cols,
        rows: file.header.term.rows,
    }
}

fn format_recording_duration(duration: std::time::Duration) -> String {
    let total_seconds = duration.as_secs();
    if total_seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            total_seconds / 3600,
            (total_seconds / 60) % 60,
            total_seconds % 60
        )
    } else {
        format!(
            "{}:{:02}.{:03}",
            total_seconds / 60,
            total_seconds % 60,
            duration.subsec_millis()
        )
    }
}

impl NyaTermApp {
    fn open_recording_rename_dialog(
        &mut self,
        path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(initial_name) = path
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_owned)
        else {
            self.shell
                .set_status(t!("recording.renameEmpty").to_string());
            return;
        };
        let input_id = "recording.rename";
        self.forget_text_inputs(input_id);
        let initial_for_render = initial_name.clone();
        self.open_form_dialog(
            (
                t!("recording.renameTitle").to_string(),
                420.,
                t!("recording.rename").to_string(),
                move |app, _, cx| {
                    div()
                        .p_3()
                        .child(app.text_input_box(
                            input_id,
                            &initial_for_render,
                            TextInputSetup::default().submit_on_enter(),
                            cx,
                        ))
                        .into_any_element()
                },
                move |app, _, cx| {
                    let value = app
                        .existing_text_input(input_id)
                        .map(|field| field.read(cx).value(cx))
                        .unwrap_or_else(|| initial_name.clone())
                        .trim()
                        .to_owned();
                    if value.is_empty() {
                        app.shell
                            .set_status(t!("recording.renameEmpty").to_string());
                        return false;
                    }
                    app.forget_text_inputs(input_id);
                    app.rename_recording(path.clone(), value, cx);
                    true
                },
                move |app, _| {
                    app.forget_text_inputs(input_id);
                },
            ),
            window,
            cx,
        );
    }

    fn open_recording_delete_dialog(
        &mut self,
        path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let display = path.display().to_string();
        self.open_confirm_dialog(
            (
                t!("recording.deleteTitle").to_string(),
                t!("recording.deleteConfirm", path = display).to_string(),
                t!("common.delete").to_string(),
                crate::features::view_widgets::dialogs::ConfirmationOptions::default_action(true),
                move |app, _, cx| {
                    app.delete_recording(path.clone(), cx);
                    true
                },
            ),
            window,
            cx,
        );
    }

    fn rename_recording(
        &mut self,
        source: std::path::PathBuf,
        requested_name: String,
        cx: &mut Context<Self>,
    ) {
        let mut destination_name =
            nyaterm_recording::recording::safe_recording_name(&requested_name);
        let source_name = source
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        if source_name.ends_with(".cast.zst") && !destination_name.ends_with(".cast.zst") {
            if destination_name.ends_with(".cast") {
                destination_name.push_str(".zst");
            } else {
                destination_name.push_str(".cast.zst");
            }
        } else if source_name.ends_with(".cast") && !destination_name.ends_with(".cast") {
            destination_name.push_str(".cast");
        }
        let Some(root) = self.recording.library_root() else {
            return;
        };
        let active_paths = self.recording.active_recording_paths();
        let task = self
            .blocking_jobs
            .submit_task("recording-rename", move |_| {
                RecordingLibrary::new(root).rename(source, &destination_name, active_paths)
            });
        cx.spawn(async move |this, cx| {
            let result = await_blocking_job(task)
                .await
                .and_then(|result| result.map_err(|error| error.to_string()));
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(path) => this
                        .shell
                        .set_status(t!("recording.renamed", path = path.display()).to_string()),
                    Err(error) => this
                        .shell
                        .set_status(t!("recording.renameFailed", error = error).to_string()),
                }
                this.recording.mark_library_dirty();
                cx.notify();
            });
        })
        .detach();
    }

    fn delete_recording(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        let Some(root) = self.recording.library_root() else {
            return;
        };
        let active_paths = self.recording.active_recording_paths();
        let task = self
            .blocking_jobs
            .submit_task("recording-delete", move |_| {
                RecordingLibrary::new(root).delete(path, active_paths)
            });
        cx.spawn(async move |this, cx| {
            let result = await_blocking_job(task)
                .await
                .and_then(|result| result.map_err(|error| error.to_string()));
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => this.shell.set_status(t!("recording.deleted").to_string()),
                    Err(error) => this
                        .shell
                        .set_status(t!("recording.deleteFailed", error = error).to_string()),
                }
                this.recording.mark_library_dirty();
                cx.notify();
            });
        })
        .detach();
    }
}

fn recording_session_matches_query(session: &SessionInfo, display_name: &str, query: &str) -> bool {
    query.is_empty()
        || format!(
            "{} {} {} {}",
            display_name,
            session.name,
            session_kind_label(session.kind),
            session.id
        )
        .to_lowercase()
        .contains(query)
}

fn session_panel_count_label(total: usize, visible: usize, query_active: bool) -> String {
    if query_active {
        format!("{visible}/{total}")
    } else {
        total.to_string()
    }
}

fn format_recording_bytes(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / 1024. / 1024.)
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.)
    } else {
        format!("{bytes} B")
    }
}

// GPUI shapes explicit newlines even on a nowrap element; flatten only the display copy.
fn recording_single_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn recording_text_line(id: String, text: String, color: u32) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .w_full()
        .min_w_0()
        .h(nyaterm_ui::typography::UI_MICRO_LINE)
        .flex_none()
        .line_height(nyaterm_ui::typography::UI_MICRO_LINE)
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(color))
        .truncate()
        .child(recording_single_line(&text))
        .when(!text.is_empty(), |this| {
            this.tooltip(move |window, cx| {
                nyaterm_ui::NyaTooltip::new(text.clone()).build(window, cx)
            })
        })
}

fn recording_action_svg_button(
    palette: crate::theme::ThemePalette,
    id: impl Into<String>,
    icon_path: &'static str,
    color: impl Into<gpui::Hsla>,
    tooltip: impl Into<String>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let color = color.into();
    let tooltip = tooltip.into();
    let id = id.into();
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .size(px(28.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .text_color(color)
        .when(enabled, |this| {
            this.cursor_pointer().hover(|this| {
                this.bg(rgb(palette.surface_elevated))
                    .text_color(rgb(palette.text))
            })
        })
        .when(!enabled, |this| this.opacity(0.4))
        .child(
            svg()
                .size(px(16.))
                .flex_none()
                .path(icon_path)
                .text_color(color),
        )
        .tooltip(move |window, cx| nyaterm_ui::NyaTooltip::new(tooltip.clone()).build(window, cx))
        .on_click(move |event, window, cx| {
            if enabled {
                on_click(event, window, cx);
            }
        })
}

#[cfg(test)]
mod tests {
    use super::{recording_session_matches_query, session_panel_count_label};
    use nyaterm_transport::{SessionInfo, SessionKind};

    fn session() -> SessionInfo {
        SessionInfo {
            id: "session-42".to_string(),
            name: "Production Recorder".to_string(),
            kind: SessionKind::Ssh,
            working_dir: None,
            cols: 80,
            rows: 24,
        }
    }

    #[test]
    fn recording_session_query_matches_dynamic_name_original_name_kind_and_id() {
        let session = session();

        assert!(recording_session_matches_query(
            &session,
            "Renamed Recorder",
            "renamed"
        ));
        assert!(recording_session_matches_query(
            &session,
            "Renamed Recorder",
            "production"
        ));
        assert!(recording_session_matches_query(
            &session,
            "Renamed Recorder",
            "ssh"
        ));
        assert!(recording_session_matches_query(
            &session,
            "Renamed Recorder",
            "session-42"
        ));
        assert!(!recording_session_matches_query(
            &session,
            "Renamed Recorder",
            "missing"
        ));
    }

    #[test]
    fn recording_session_count_label_tracks_filtered_and_unfiltered_counts() {
        assert_eq!(session_panel_count_label(100, 9, false), "100");
        assert_eq!(session_panel_count_label(100, 9, true), "9/100");
    }
}

#[cfg(test)]
mod layout_tests;
