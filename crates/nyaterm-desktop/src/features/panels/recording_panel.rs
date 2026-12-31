use crate::features::formatting::{session_kind_label, short_id};
use crate::features::perf::record_gpui_perf_sample;
use crate::features::{NyaTermApp, runtime_jobs::await_blocking_job, text_inputs::TextInputSetup};

use gpui::{
    AnyElement, App, AppContext as _, ClickEvent, Context, Entity, EventEmitter, FontWeight,
    IntoElement, KeyDownEvent, Render, SharedString, Window, div, list, prelude::*, px, rgb, rgba,
    svg,
};

use nyaterm_i18n::t;
use nyaterm_recording::{
    library::{IndexState, IndexedRecording, RecordingLibrary, is_cast_path},
    recording::{RecordingMode, RecordingStatus, RecordingStatusState},
};
use nyaterm_transport::SessionInfo;
use nyaterm_ui::{
    NyaConfirmDialog, NyaDialogFooter, NyaDialogWindowExt as _, NyaDropdownMenu, NyaInputShell,
    NyaMenuItem, NyaScrollable, NyaSearchInput,
};
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone)]
struct RecordingSessionPanelRow {
    session: SessionInfo,
    display_name: String,
    status: Option<RecordingStatus>,
    recording_file: Option<Arc<IndexedRecording>>,
}

impl RecordingSessionPanelRow {
    fn optional_lines(&self) -> (bool, bool) {
        let path = self
            .status
            .as_ref()
            .and_then(|s| s.file_path.as_ref())
            .is_some_and(|path| !path.as_os_str().is_empty());
        let error = self.status.as_ref().is_some_and(|s| {
            matches!(
                s.state,
                RecordingStatusState::Degraded | RecordingStatusState::Failed
            )
        });
        (path, error)
    }
}

const SEARCH: &str = "recording.search";

struct RecordingSessionsPanelModel {
    total_count: usize,
    rows: Arc<Vec<RecordingSessionPanelRow>>,
    // The feature owns the filtered history. A hidden panel cannot pin a previous scan.
    history: std::sync::Weak<Vec<Arc<IndexedRecording>>>,
    palette: crate::theme::ThemePalette,
    background: gpui::Rgba,
    header_background: gpui::Rgba,
    scanning: bool,
    scan_failed: bool,
    legacy_downloads: Option<bool>,
}

impl RecordingSessionsPanelModel {
    fn visible_count(&self) -> usize {
        self.rows.len() + self.history.upgrade().map_or(0, |files| files.len())
    }
}

struct RecordingCount(SharedString);

impl Render for RecordingCount {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.0.clone()
    }
}

enum RecordingRequest {
    Search,
    Clear,
    Choose,
    Refresh,
    ToggleSource,
}

type RowRenderer = std::rc::Rc<dyn Fn(RecordingSessionPanelRow, &mut App) -> AnyElement>;

pub(in crate::features) struct RecordingPanel {
    controls: crate::features::local_form::LocalForm,
    query: SharedString,
    model: RecordingSessionsPanelModel,
    count: Entity<RecordingCount>,
    timer_pending: bool,
    list_scroll: gpui::ListState,
    render_row: RowRenderer,
}

impl EventEmitter<RecordingRequest> for RecordingPanel {}

impl RecordingPanel {
    fn new(
        model: RecordingSessionsPanelModel,
        render_row: RowRenderer,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut controls = crate::features::local_form::LocalForm::default();
        controls.input(
            SEARCH.into(),
            "",
            TextInputSetup::placeholder(t!("recording.searchPlaceholder")),
            |panel: &mut RecordingPanel, text, cx| {
                let query = text.trim().to_lowercase();
                if panel.query.as_ref() != query {
                    panel.query = query.into();
                    cx.emit(RecordingRequest::Search);
                }
            },
            cx,
        );
        let count = cx.new(|_| RecordingCount(SharedString::default()));
        let panel = RecordingPanel {
            controls,
            query: SharedString::default(),
            list_scroll: gpui::ListState::new(
                model.visible_count(),
                gpui::ListAlignment::Top,
                px(100.),
            ),
            model,
            count,
            timer_pending: false,
            render_row,
        };
        panel.update_count(cx);
        panel
    }

    fn sync(&mut self, model: RecordingSessionsPanelModel, cx: &mut Context<Self>) {
        // Compare the existing snapshots directly. No separate vector of
        // cloned session IDs is needed to invalidate measured row heights.
        if !self.model.history.ptr_eq(&model.history)
            || !self
                .model
                .rows
                .iter()
                .map(|row| &row.session.id)
                .eq(model.rows.iter().map(|row| &row.session.id))
        {
            self.list_scroll.reset(model.visible_count());
        } else {
            for (index, (old, new)) in self.model.rows.iter().zip(model.rows.iter()).enumerate() {
                if old.optional_lines() != new.optional_lines() {
                    self.list_scroll.remeasure_items(index..index + 1);
                }
            }
        }
        self.model = model;
        self.update_count(cx);
        self.controls
            .field(SEARCH)
            .unwrap()
            .update(cx, |input, cx| {
                input.set_placeholder(t!("recording.searchPlaceholder"), cx);
            });
    }

    fn update_count(&self, cx: &mut Context<Self>) {
        let label = session_panel_count_label(
            self.model.total_count,
            self.model.visible_count(),
            !self.query.is_empty(),
        );
        if self.count.read(cx).0.as_ref() != label {
            self.count.update(cx, |count, cx| {
                count.0 = label.into();
                cx.notify();
            });
        }
    }

    // A tick only redraws the virtual list. Hidden panels do not render and
    // therefore cannot schedule a second tick.
    fn schedule_clock(&mut self, cx: &mut Context<Self>) {
        if self.timer_pending
            || !self.model.rows.iter().any(|row| {
                row.status.as_ref().is_some_and(|status| {
                    status.started_at.is_some() && status.state != RecordingStatusState::Failed
                })
            })
        {
            return;
        }
        self.timer_pending = true;
        cx.spawn(async move |panel, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(1))
                .await;
            let _ = panel.update(cx, |panel, cx| {
                panel.timer_pending = false;
                cx.notify();
            });
        })
        .detach();
    }
}

impl NyaTermApp {
    pub(in crate::features) fn recording_panel(
        &mut self,
        cx: &mut Context<Self>,
    ) -> (AnyElement, AnyElement) {
        self.ensure_recording_library_scan(cx);
        let panel = if let Some(panel) = self
            .recording
            .panel
            .as_ref()
            .map(|(panel, _)| panel.clone())
        {
            let query = panel.read(cx).query.clone();
            let model = self.recording_sessions_panel_model(&query);
            panel.update(cx, |panel, cx| panel.sync(model, cx));
            panel
        } else {
            let model = self.recording_sessions_panel_model("");
            let owner = cx.weak_entity();
            let panel = cx.new(|cx: &mut Context<RecordingPanel>| {
                RecordingPanel::new(
                    model,
                    std::rc::Rc::new(move |row, cx| {
                        owner
                            .update(cx, |app, cx| {
                                app.recording_session_row(row, cx).into_any_element()
                            })
                            .unwrap_or_else(|_| div().into_any_element())
                    }),
                    cx,
                )
            });
            let subscription = cx.subscribe(
                &panel,
                |app, panel, request: &RecordingRequest, cx| match request {
                    RecordingRequest::Search | RecordingRequest::Clear => {
                        let query = panel.read(cx).query.clone();
                        let model = app.recording_sessions_panel_model(&query);
                        panel.update(cx, |panel, cx| {
                            panel.sync(model, cx);
                            cx.notify();
                        });
                        if matches!(request, RecordingRequest::Clear) {
                            app.shell
                                .set_status(t!("recording.searchCleared").to_string());
                            cx.notify();
                        }
                    }
                    RecordingRequest::Choose => app.choose_recording(cx),
                    RecordingRequest::Refresh => {
                        app.recording.mark_library_dirty();
                        cx.notify();
                    }
                    RecordingRequest::ToggleSource => {
                        app.recording.legacy_downloads = !app.recording.legacy_downloads;
                        cx.notify();
                    }
                },
            );
            self.recording.panel = Some((panel.clone(), subscription));
            panel
        };
        let count = panel.read(cx).count.clone();
        (count.into_any_element(), panel.into_any_element())
    }

    fn recording_sessions_panel_model(&mut self, query: &str) -> RecordingSessionsPanelModel {
        let started_at = Instant::now();
        let sessions = self.sorted_active_sessions();
        let total_count = sessions.len() + self.recording.index().files().len();
        let rows = sessions
            .into_iter()
            .filter_map(|session| {
                let display_name = self.session.display_name_by_info(&session);
                recording_session_matches_query(&session, &display_name, query).then(|| {
                    RecordingSessionPanelRow {
                        status: self.recording.status(&session.id),
                        session,
                        display_name,
                        recording_file: None,
                    }
                })
            })
            .collect::<Vec<_>>();
        let history = self.recording.visible_history(query);
        let palette = self.theme_palette();
        let model = RecordingSessionsPanelModel {
            total_count,
            rows: Arc::new(rows),
            history: Arc::downgrade(&history),
            palette,
            background: self.shell_transparent_color(palette.surface),
            header_background: self.shell_transparent_color(palette.section_header),
            scanning: self.recording.scanning(),
            scan_failed: self.recording.scan_failed,
            legacy_downloads: self
                .settings
                .summary()
                .recording_path
                .trim()
                .is_empty()
                .then_some(self.recording.legacy_downloads),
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
        let legacy = configured.is_empty() && self.recording.legacy_downloads;
        let key = if legacy {
            "<downloads>".into()
        } else {
            configured.clone()
        };
        let Some(generation) = self.recording.begin_library_scan(key.into()) else {
            return;
        };
        let config_dir = self.runtime.config_dir().to_path_buf();
        let old = Arc::clone(self.recording.index().files());
        let active = self.recording.writing_paths();
        let (preview, rx) = futures::channel::oneshot::channel();
        let task = self
            .blocking_jobs
            .submit_task("recording-library-scan", move |cancel| {
                let root = Self::recording_base_path(
                    &configured,
                    &config_dir,
                    if legacy {
                        RecordingMode::Transcript
                    } else {
                        RecordingMode::Asciicast
                    },
                );
                RecordingLibrary::new(&root)
                    .scan_incremental(
                        &old,
                        &active,
                        || cancel.is_cancelled(),
                        |files| {
                            let _ = preview.send((root.clone(), files));
                        },
                    )
                    .map(|files| (root, files))
                    .map_err(|error| error.to_string())
            });
        if let Ok(job) = &task {
            self.recording.track_scan(job.cancellation_handle());
        }
        cx.spawn(async move |this, cx| {
            if let Ok((root, files)) = rx.await {
                let _ = this.update(cx, |app, cx| {
                    if app.recording.preview_scan(generation, root, files) {
                        cx.notify();
                    }
                });
            }
        })
        .detach();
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
}

impl Render for RecordingPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.schedule_clock(cx);
        let rows = self.model.rows.clone();
        let history = self.model.history.upgrade().unwrap_or_default();
        let total_count = self.model.total_count;
        let palette = self.model.palette;
        let scanning = self.model.scanning;
        let no_sessions_label = if scanning {
            t!("recording.scanning")
        } else if self.model.scan_failed {
            t!("recording.scanFailed")
        } else {
            t!("recording.empty")
        }
        .to_string();
        let active_count = rows.len();
        let item_count = active_count + history.len();
        let no_matches_label = t!("activeSessions.noMatches").to_string();
        let search_field = self.controls.field(SEARCH).expect("mounted search");
        let list_scroll = self.list_scroll.clone();
        let render_row = self.render_row.clone();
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
        } else if item_count == 0 {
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
            list(list_scroll.clone(), move |index: usize, _, cx| {
                let (row, heading) = if index < active_count {
                    (
                        rows[index].clone(),
                        (index == 0 && !history.is_empty())
                            .then(|| format!("{} · {}", t!("recording.sessions"), active_count)),
                    )
                } else {
                    let n = index - active_count;
                    let file = &history[n];
                    let heading = if n == 0 {
                        Some(format!(
                            "{} · {}   {}",
                            t!("recording.library"),
                            history.len(),
                            file.date
                        ))
                    } else if history[n - 1].date != file.date {
                        Some(file.date.clone())
                    } else {
                        None
                    };
                    (
                        RecordingSessionPanelRow {
                            session: recording_file_session_info(file),
                            display_name: file.name.clone(),
                            recording_file: Some(Arc::clone(file)),
                            status: None,
                        },
                        heading,
                    )
                };
                div()
                    .px_2()
                    .pb_1()
                    .flex_none()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .when_some(heading, |el, label| {
                        el.child(
                            div()
                                .py_1()
                                .px_2()
                                .text_xs()
                                .text_color(rgb(palette.text_muted))
                                .child(label),
                        )
                    })
                    .child(render_row(row, cx))
                    .into_any_element()
            })
            .flex_1()
            .min_h_0()
            .into_any_element()
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(self.model.background)
            .child(
                div()
                    .h(px(40.))
                    .flex_none()
                    .px_2()
                    .border_b_1()
                    .border_color(rgb(palette.border))
                    .bg(self.model.header_background)
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().relative().flex_1().min_w_0().child(
                        NyaSearchInput::new("recording-session-search", &search_field).on_key_down(
                            cx.listener(|this, event: &KeyDownEvent, _, cx| {
                                if event.keystroke.key == "escape" {
                                    cx.stop_propagation();
                                    this.controls
                                        .field(SEARCH)
                                        .unwrap()
                                        .update(cx, |input, cx| input.set_content_silent("", cx));
                                    this.query = SharedString::default();
                                    cx.emit(RecordingRequest::Clear);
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
                        cx.listener(|_, _, _, cx| cx.emit(RecordingRequest::Choose)),
                    ))
                    .child(recording_action_svg_button(
                        palette,
                        "recording-refresh",
                        "icons/fe/refresh.svg",
                        rgb(palette.text_muted),
                        t!("common.refresh"),
                        true,
                        cx.listener(|_, _, _, cx| cx.emit(RecordingRequest::Refresh)),
                    )),
            )
            .when_some(self.model.legacy_downloads, |el, legacy| {
                el.child(
                    nyaterm_ui::NyaButton::new(
                        "recording-source",
                        if legacy {
                            t!("recording.ownFolder")
                        } else {
                            t!("recording.legacy")
                        },
                    )
                    .compact()
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(RecordingRequest::ToggleSource))),
                )
            })
            .when(scanning && item_count > 0, |el| {
                el.child(
                    div()
                        .px_2()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("recording.scanning")),
                )
            })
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
}

impl NyaTermApp {
    fn recording_session_row(
        &mut self,
        row: RecordingSessionPanelRow,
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
        let is_current = self.session.active_id() == Some(session.id.as_str());
        let is_recording = status.is_some();
        let is_busy = self.recording.busy_action(&session.id).is_some();
        let opened = recording_file
            .as_ref()
            .is_some_and(|f| self.recording.is_playback_path(&f.path));
        let is_problem = recording_file
            .as_ref()
            .is_some_and(|f| !matches!(f.state, IndexState::Ready | IndexState::Pending))
            || self.recording.playback_failed(&session.id)
            || status.as_ref().is_some_and(|status| {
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
            match file.state {
                IndexState::Pending => t!("recording.scanning").into_owned(),
                IndexState::InvalidHeader => t!("recording.invalidHeader").into_owned(),
                IndexState::Unreadable => t!("recording.playbackOpenFailed").into_owned(),
                IndexState::Incomplete { line } => {
                    format!(
                        "{} · {}",
                        t!("recording.damaged", line = line),
                        format_recording_duration(file.cast.duration)
                    )
                }
                IndexState::Ready => {
                    let mut details = vec![
                        file.time.clone(),
                        format_recording_duration(file.cast.duration),
                        format_recording_bytes(file.size_bytes),
                    ];
                    if file.compressed {
                        details.push("zstd".into());
                    }
                    if file.cast.has_binary_graphics {
                        details.push(t!("recording.binaryGraphics").into_owned());
                    }
                    if let Some((_, part)) = &file.segment
                        && *part > 0
                    {
                        details.push(format!("#{}", part.saturating_add(1)));
                    }
                    details.join(" · ")
                }
            }
        } else if is_playback {
            if is_problem {
                t!("recording.playbackOpenFailed").to_string()
            } else if finished {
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
                    let mut parts = vec![
                        match status.mode {
                            RecordingMode::Transcript => "Transcript",
                            RecordingMode::Raw => "Raw",
                            RecordingMode::Asciicast
                                if status.file_path.as_ref().is_some_and(|path| {
                                    path.extension().is_some_and(|ext| ext == "zst")
                                }) =>
                            {
                                "CAST zstd"
                            }
                            RecordingMode::Asciicast => "Asciicast",
                        }
                        .to_string(),
                    ];
                    if status.state != RecordingStatusState::Failed
                        && let Some(started) = status.started_at
                    {
                        parts.push(format_recording_duration(
                            (time::OffsetDateTime::now_utc() - started)
                                .try_into()
                                .unwrap_or_default(),
                        ));
                    }
                    let bytes = format_recording_bytes(status.written_bytes);
                    parts.push(if status.mode == RecordingMode::Asciicast {
                        t!("recording.logicalBytes", bytes = bytes).into_owned()
                    } else {
                        bytes
                    });
                    parts.join(" · ")
                },
            )
        };
        let path = recording_file
            .as_ref()
            .map(|file| {
                if file.title.is_empty() {
                    file.path.display().to_string()
                } else {
                    format!("{} · {}", file.title, file.path.display())
                }
            })
            .or_else(|| {
                status
                    .as_ref()
                    .and_then(|status| status.file_path.as_ref().map(|p| p.display().to_string()))
            })
            .unwrap_or_default();
        let error = if let Some(status) = &status
            && status.dropped_bytes > 0
        {
            format!(
                "{} · {}",
                t!("recording.dropped", count = status.dropped_bytes),
                status.last_error.as_deref().unwrap_or(&status_label)
            )
        } else if is_problem && status.is_some() {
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
                    } else if recording_file.is_some() || is_playback {
                        if opened || is_current {
                            palette.primary
                        } else {
                            palette.text_muted
                        }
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
                                    .child(if let Some(file) = &recording_file {
                                        if file.cast.input_bytes > 0 {
                                            t!("recording.inputPresent").into_owned()
                                        } else if opened {
                                            t!("recording.inUse").into_owned()
                                        } else {
                                            "CAST".into()
                                        }
                                    } else if status.as_ref().is_some_and(|s| s.include_input) {
                                        t!("recording.inputPresent").into_owned()
                                    } else if is_playback {
                                        "CAST".into()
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
                            self.recording_start_label(&session_id).into()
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
        recording_file: Option<Arc<IndexedRecording>>,
        cx: &mut Context<Self>,
    ) -> Vec<NyaMenuItem> {
        let mut items = Vec::new();
        if let Some(file) = recording_file {
            let path = file.path.clone();
            let opened = self.recording.is_playback_path(&path);
            let open_path = path.clone();
            items.push(
                NyaMenuItem::action(t!("recording.openLog"))
                    .icon("icons/file/description.svg")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.open_recording_playback(open_path.clone(), cx);
                    })),
            );
            if let Some((group, _)) = &file.segment
                && let Some(paths) = self.recording.index().segment_paths(group)
            {
                items.push(
                    NyaMenuItem::action(t!("recording.playParts"))
                        .icon("icons/play.svg")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.open_recording_parts(paths.clone(), cx);
                        })),
                );
            }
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
            let source = path.clone();
            items.push(
                NyaMenuItem::action(t!("recording.exportOutput"))
                    .disabled(file.state != IndexState::Ready)
                    .icon("icons/session/save.svg")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.export_recording_output(source.clone(), cx);
                    })),
            );
            let rename_path = path.clone();
            items.push(
                NyaMenuItem::action(t!("recording.rename"))
                    .disabled(opened)
                    .icon("icons/edit.svg")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.open_recording_rename_dialog(rename_path.clone(), window, cx);
                    })),
            );
            let delete_path = path;
            items.push(
                NyaMenuItem::action(t!("common.delete"))
                    .disabled(opened)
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
            for (label, speed) in [
                ("0.25×", 0.25),
                ("0.5×", 0.5),
                ("1×", 1.0),
                ("2×", 2.0),
                ("4×", 4.),
                ("8×", 8.),
            ] {
                let speed_session_id = session_id.to_string();
                items.push(
                    NyaMenuItem::action(t!("recording.speed", speed = label))
                        .checked(self.recording.playback_speed(session_id) == speed)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if this.recording.set_playback_speed(&speed_session_id, speed) {
                                this.shell
                                    .set_status(t!("recording.speed", speed = label).to_string());
                                cx.notify();
                            }
                        })),
                );
            }
            return items;
        }
        if let Some(status) = self.recording.status(session_id) {
            let reveal_path = status.file_path;
            items.push(self.active_recording_open_item(
                session_id,
                status.mode,
                reveal_path.clone(),
                cx,
            ));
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

    pub(in crate::features) fn active_recording_open_item(
        &self,
        id: &str,
        mode: RecordingMode,
        path: Option<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) -> NyaMenuItem {
        let id = id.to_owned();
        let cast = mode == RecordingMode::Asciicast;
        NyaMenuItem::action(if cast {
            t!("recording.stopPlay")
        } else {
            t!("recording.openLog")
        })
        .icon(if cast {
            "icons/play.svg"
        } else {
            "icons/file/description.svg"
        })
        .disabled(path.is_none())
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            if let Some(path) = &path {
                if cast {
                    if this
                        .recording
                        .status(&id)
                        .and_then(|s| s.file_path)
                        .as_ref()
                        == Some(path)
                    {
                        this.finish_recording(&id, true, cx);
                    }
                } else {
                    cx.open_with_system(path);
                    this.shell.set_status(t!("recording.opened").to_string());
                }
            }
        }))
    }
}

fn recording_file_session_info(file: &IndexedRecording) -> SessionInfo {
    SessionInfo {
        id: format!("recording-file:{}", file.path.display()),
        name: file.name.clone(),
        kind: nyaterm_transport::SessionKind::LocalPty,
        working_dir: file.path.parent().map(std::path::Path::to_path_buf),
        cols: 0,
        rows: 0,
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

// A confirmation belongs to one library, even if the workspace changes
// sources while the dialog is still open. Consume it at most once.
struct LibraryTarget {
    root: std::path::PathBuf,
    source: std::cell::Cell<Option<std::path::PathBuf>>,
}

impl LibraryTarget {
    fn new(app: &NyaTermApp, path: std::path::PathBuf) -> Option<Self> {
        if app.security.screen_locked() {
            return None;
        }
        Some(Self {
            root: app.recording.library_root()?,
            source: std::cell::Cell::new(Some(path)),
        })
    }

    fn take(&self, app: &NyaTermApp) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
        let source = self.source.take()?;
        let root = app.recording.library_root()?;
        (!app.security.screen_locked() && self.root == root).then_some((root, source))
    }
}

impl NyaTermApp {
    fn export_recording_output(&mut self, path: std::path::PathBuf, cx: &mut Context<Self>) {
        let Some(root) = self.recording.library_root() else {
            return;
        };
        let task = self
            .blocking_jobs
            .submit_task("recording-export", move |cancel| {
                RecordingLibrary::new(root).export_output(&path, || cancel.is_cancelled())
            });
        cx.spawn(async move |this, cx| {
            let result = await_blocking_job(task).await;
            let _ = this.update(cx, |app, cx| {
                if let Ok(Ok(path)) = result {
                    app.recording.mark_library_dirty();
                    app.shell.set_status(
                        t!("recording.reviewOutput", path = path.display()).to_string(),
                    );
                    cx.reveal_path(&path);
                } else {
                    app.shell.set_status(t!("recording.saveFailed").to_string());
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_recording_rename_dialog(
        &mut self,
        path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(initial_name) = path.file_name().and_then(|name| name.to_str()) else {
            self.shell
                .set_status(t!("recording.renameEmpty").to_string());
            return;
        };
        let field = TextInputSetup::default()
            .submit_on_enter()
            .create(initial_name, None, cx);
        let Some(target) = LibraryTarget::new(self, path) else {
            return;
        };
        let target = std::rc::Rc::new(target);
        let owner = cx.weak_entity();
        let input = field.clone();
        window.open_nya_dialog(cx, move |dialog, _, cx| {
            let submit = owner.clone();
            let target = target.clone();
            let field = input.clone();
            let mut shell = NyaInputShell::new("recording.rename", &field);
            if let Some(app) = owner.upgrade() {
                shell = shell.metrics(app.read(cx).effective_ui_metrics());
            }
            NyaConfirmDialog::new(
                dialog
                    .title(t!("recording.renameTitle").to_string())
                    .width(420.),
                NyaDialogFooter::new(
                    t!("common.cancel").to_string(),
                    t!("recording.rename").to_string(),
                ),
            )
            .content(div().p_3().child(shell))
            .on_confirm(move |_, _, cx| {
                submit
                    .update(cx, |app, cx| {
                        let name = field.read(cx).value(cx);
                        if name.trim().is_empty() {
                            app.shell
                                .set_status(t!("recording.renameEmpty").to_string());
                            cx.notify();
                            return false;
                        }
                        if let Some((root, source)) = target.take(app) {
                            app.rename_recording(root, source, name, cx);
                        }
                        true
                    })
                    .unwrap_or(true)
            })
            .into_dialog()
        });
        field.update(cx, |field, cx| field.focus_with_cursor_at_end(window, cx));
    }

    fn open_recording_delete_dialog(
        &mut self,
        path: std::path::PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let display = path.display().to_string();
        let Some(target) = LibraryTarget::new(self, path) else {
            return;
        };
        self.open_confirm_dialog(
            (
                t!("recording.deleteTitle").to_string(),
                t!("recording.deleteConfirm", path = display).to_string(),
                t!("common.delete").to_string(),
                crate::features::view_widgets::dialogs::ConfirmationOptions::default_action(true),
                move |app, _, cx| {
                    if let Some((root, source)) = target.take(app) {
                        app.delete_recording(root, source, cx);
                    }
                    true
                },
            ),
            window,
            cx,
        );
    }

    fn rename_recording(
        &mut self,
        root: std::path::PathBuf,
        source: std::path::PathBuf,
        requested_name: String,
        cx: &mut Context<Self>,
    ) {
        let active_paths = self.recording.active_recording_paths();
        let task = self
            .blocking_jobs
            .submit_task("recording-rename", move |_| {
                RecordingLibrary::new(root).rename_from_display_name(
                    &source,
                    &requested_name,
                    active_paths,
                )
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

    fn delete_recording(
        &mut self,
        root: std::path::PathBuf,
        path: std::path::PathBuf,
        cx: &mut Context<Self>,
    ) {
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
