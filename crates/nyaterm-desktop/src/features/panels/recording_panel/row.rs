use super::{RecordingRequest, RecordingRow, RowActions, recording_action_svg_button};
use crate::features::formatting::{session_kind_label, short_id};
use gpui::{AnyElement, FontWeight, SharedString, div, prelude::*, px, rgb, rgba};
use nyaterm_i18n::t;
use nyaterm_recording::{
    library::IndexState,
    recording::{RecordingMode, RecordingStatusState},
};
use nyaterm_ui::NyaDropdownMenu;

pub(super) fn recording_session_row(
    row: RecordingRow<'_>,
    palette: crate::theme::ThemePalette,
    actions: &std::rc::Rc<RowActions>,
) -> AnyElement {
    let (session, recording_file, opened, session_id, display_name) = match row {
        RecordingRow::Session(session) => (
            Some(session),
            None,
            false,
            session.id.clone(),
            session.display_name.clone(),
        ),
        RecordingRow::File(file, opened) => (
            None,
            Some(file.clone()),
            opened,
            SharedString::from(format!("recording-file:{}", file.path.display())),
            file.name.clone(),
        ),
    };
    let status = session.and_then(|row| row.status.as_ref());
    let playback = session.and_then(|row| row.playback.as_ref());
    let is_playback = recording_file.is_some() || playback.is_some();
    let finished = playback.is_some_and(|p| p.finished);
    let paused = playback.is_some_and(|p| p.paused);
    let is_current = session.is_some_and(|row| row.current);
    let is_recording = status.is_some();
    let is_busy = session.is_some_and(|row| row.busy);
    let start_session_id = session_id.clone();
    let select_session_id = session_id.clone();
    let menu_session_id = session_id.clone();
    let click_recording_file = recording_file.clone();
    let play_file = recording_file.clone();
    let is_problem = recording_file
        .as_ref()
        .is_some_and(|f| !matches!(f.state, IndexState::Ready | IndexState::Pending))
        || playback.is_some_and(|p| p.failed)
        || status.is_some_and(|status| {
            matches!(
                status.state,
                RecordingStatusState::Degraded | RecordingStatusState::Failed
            )
        });
    let status_label = match status.map(|status| status.state) {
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
        status.map_or_else(
            || short_id(&session_id).to_string(),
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
    let error = if let Some(status) = status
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
    let select = actions.clone();
    let toggle = actions.clone();
    let menu = actions.clone();
    let labels = actions.clone();
    let label_id = session_id.clone();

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
        .rounded(px(nyaterm_ui::tokens::RADIUS_CONTROL))
        .p_2()
        .border_1()
        .border_color(if is_current {
            rgba(palette.selection_border_rgba())
        } else {
            rgba(0x00000000)
        })
        .bg(if is_current {
            rgba(palette.selection_bg_rgba())
        } else {
            rgba(0x00000000)
        })
        .when(is_busy, |this| this.opacity(0.72))
        .flex()
        .items_start()
        .gap_2()
        .cursor_pointer()
        .hover(move |this| {
            this.bg(if is_current {
                rgba(palette.selection_hover_rgba())
            } else {
                rgb(palette.hover)
            })
        })
        .on_click(move |_, _, cx| {
            let request = match &click_recording_file {
                Some(file) => RecordingRequest::Open(file.clone()),
                None => RecordingRequest::Select(select_session_id.clone()),
            };
            select.request(request, cx);
        })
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
                                } else if status.is_some_and(|s| s.include_input) {
                                    t!("recording.inputPresent").into_owned()
                                } else if let Some(session) = session.filter(|_| !is_playback) {
                                    session_kind_label(session.kind).to_ascii_uppercase()
                                } else {
                                    "CAST".into()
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
                        if play_file.is_some() || finished || paused {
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
                    {
                        let file = play_file.is_some();
                        move |cx| {
                            if file {
                                t!("recording.openLog").into_owned()
                            } else if finished {
                                t!("recording.restartPlayback").into_owned()
                            } else if is_playback {
                                t!("recording.pauseResume").into_owned()
                            } else if is_recording {
                                t!("recording.stop").into_owned()
                            } else {
                                (labels.start_label)(&label_id, cx)
                            }
                        }
                    },
                    !is_busy,
                    move |_, _, cx| {
                        cx.stop_propagation();
                        let request = match &play_file {
                            Some(file) => RecordingRequest::Open(file.clone()),
                            None => RecordingRequest::Toggle(start_session_id.clone()),
                        };
                        toggle.request(request, cx);
                    },
                ))
                .child(
                    NyaDropdownMenu::new(format!("recording-session-more-{session_id}"))
                        .icon("icons/session/more.svg")
                        .icon_size(px(16.))
                        .disabled(is_busy)
                        .on_trigger(|_, _, cx| cx.stop_propagation())
                        .items_dynamic(move |_, cx| {
                            (menu.menu)(&menu_session_id, recording_file.clone(), cx)
                        }),
                ),
        )
        .into_any_element()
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
