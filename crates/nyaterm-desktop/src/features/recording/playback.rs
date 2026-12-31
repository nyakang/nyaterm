//! A cast has a terminal view and a frame worker, but no transport.
//! The reader sleeps on its control channel, so pausing, changing speed and
//! closing the tab take effect during long idle intervals as well.
use super::RecordingFeatureState;
use crate::features::{NyaTermApp, runtime_jobs::await_blocking_job};
use crate::models::{SessionLaunchConfig, SessionRuntimeMetadata, WorkspacePaneNode};
use futures::{StreamExt, channel::mpsc};
use gpui::AppContext as _;
use nyaterm_ui::{NyaSliderEvent, NyaSliderState, NyaSliderValue};
use std::sync::Arc;
mod worker;
use gpui::Context;
use nyaterm_core::AiExecutionProfile;
use nyaterm_i18n::t;
use nyaterm_recording::asciicast::{AsciicastMetadata, AsciicastReader};
use nyaterm_transport::LocalSessionConfig;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};
use uuid::Uuid;
use worker::{Control, Frame, Options, play};

pub(super) struct PlaybackState {
    pub(super) paths: Arc<[PathBuf]>,
    generation: Uuid,
    pending: Option<Uuid>,
    control: Sender<Control>,
    pub(super) paused: bool,
    /// None fits the recorded grid. Explicit zoom uses a scrollable viewport.
    pub(super) zoom: Option<f32>,
    pub(super) finished: bool,
    pub(super) error: Option<u64>,
    pub(super) speed: f64,
    pub(super) position: Duration,
    pub(super) metadata: Option<Arc<AsciicastMetadata>>,
    pub(super) slider: gpui::Entity<NyaSliderState>,
    pub(super) dragging: bool,
    _subscription: gpui::Subscription,
    scan: Option<nyaterm_executor::blocking::JobCancellationHandle>,
}

impl Drop for PlaybackState {
    fn drop(&mut self) {
        if let Some(handle) = self.scan.take() {
            handle.cancel();
        }
    }
}

struct Restart {
    id: String,
    ticket: Uuid,
    position: Duration,
    resume: bool,
}

impl RecordingFeatureState {
    pub(in crate::features) fn playback_failed(&self, id: &str) -> bool {
        self.playbacks.get(id).is_some_and(|p| p.error.is_some())
    }
    pub(in crate::features) fn playback_speed(&self, id: &str) -> f64 {
        self.playbacks.get(id).map_or(1., |p| p.speed)
    }
    pub(in crate::features) fn skip_idle(&self, id: &str) {
        if let Some(p) = self.playbacks.get(id) {
            let _ = p.control.send(Control::Skip);
        }
    }
    pub(in crate::features) fn playback_finished(&self, id: &str) -> bool {
        self.playbacks.get(id).is_some_and(|p| p.finished)
    }

    pub(in crate::features) fn playback_paused(&self, id: &str) -> bool {
        self.playbacks.get(id).is_some_and(|p| p.paused)
    }

    pub(in crate::features) fn toggle_playback_pause(&mut self, id: &str) -> Option<bool> {
        let state = self.playbacks.get_mut(id)?;
        state.control.send(Control::Pause(!state.paused)).ok()?;
        state.paused = !state.paused;
        Some(state.paused)
    }

    pub(in crate::features) fn set_playback_speed(&mut self, id: &str, speed: f64) -> bool {
        let Some(state) = self.playbacks.get_mut(id) else {
            return false;
        };
        if !(0.1..=8.0).contains(&speed) {
            return false;
        }
        state.speed = speed;
        let _ = state.control.send(Control::Speed(speed));
        true
    }
}

impl NyaTermApp {
    pub(in crate::features) fn restart_recording_playback(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) {
        self.seek_playback(id, Duration::ZERO, true, cx);
    }

    pub(in crate::features) fn seek_playback(
        &mut self,
        id: &str,
        position: Duration,
        resume: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.recording.playbacks.get_mut(id) else {
            return;
        };
        let ticket = Uuid::new_v4();
        state.pending = Some(ticket);
        let position = state
            .metadata
            .as_ref()
            .map_or(position, |m| position.min(m.duration));
        let paths = Arc::clone(&state.paths);
        self.load_playback(
            paths,
            Some(Restart {
                id: id.into(),
                ticket,
                position,
                resume,
            }),
            cx,
        );
    }

    pub(in crate::features) fn open_recording_playback(
        &mut self,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        self.open_recording_parts(vec![path], cx);
    }

    pub(in crate::features) fn open_recording_parts(
        &mut self,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        if let Some((id, _)) = self.recording.playbacks.iter().find(|(_, p)| {
            p.paths.as_ref() == paths.as_slice()
                || (paths.len() == 1 && p.paths.contains(&paths[0]))
        }) {
            self.select_session(id.clone(), cx);
            return;
        }
        let writing = self.recording.writing_paths();
        if paths.iter().any(|p| writing.contains(p)) {
            self.shell.set_status(t!("recording.stopFirst").to_string());
            cx.notify();
            return;
        }
        self.load_playback(paths.into(), None, cx);
    }

    fn load_playback(
        &mut self,
        paths: Arc<[PathBuf]>,
        restart: Option<Restart>,
        cx: &mut Context<Self>,
    ) {
        let sources = Arc::clone(&paths);
        let writing = self.recording.writing_paths();
        let task = self.blocking_jobs.submit_task("recording-open", move |_| {
            // A file picker can return a different spelling or a hard link.
            if sources.iter().any(|source| {
                writing.iter().any(|active| {
                    source == active || same_file::is_same_file(source, active).unwrap_or(false)
                })
            }) {
                return None;
            }
            Some(AsciicastReader::open(&sources[0]))
        });
        cx.spawn(async move |this, cx| {
            let result = await_blocking_job(task).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(request) = &restart {
                    let Some(state) = this.recording.playbacks.get_mut(&request.id) else {
                        return;
                    };
                    if state.pending != Some(request.ticket) {
                        return;
                    }
                    state.pending = None;
                } else if let Some((id, _)) = this
                    .recording
                    .playbacks
                    .iter()
                    .find(|(_, p)| p.paths == paths)
                {
                    this.select_session(id.clone(), cx);
                    return;
                }
                if matches!(result, Ok(None))
                    || paths
                        .iter()
                        .any(|source| this.recording.is_writing_path(source))
                {
                    this.shell.set_status(t!("recording.stopFirst").to_string());
                    cx.notify();
                } else if let Ok(Some(Ok(reader))) = result {
                    this.begin_playback(paths, reader, restart, cx);
                } else {
                    this.shell
                        .set_status(t!("recording.playbackOpenFailed").to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn begin_playback(
        &mut self,
        paths: Arc<[PathBuf]>,
        reader: AsciicastReader,
        restart: Option<Restart>,
        cx: &mut Context<Self>,
    ) {
        let path = &paths[0];
        let header = reader.header();
        let (cols, rows) = (header.term.cols, header.term.rows);
        let title = header
            .title
            .as_deref()
            .filter(|title| !title.trim().is_empty())
            .or_else(|| path.file_name().and_then(|name| name.to_str()))
            .unwrap_or("Asciicast")
            .chars()
            .filter(|c| !c.is_control())
            .take(128)
            .collect::<String>();
        let name = format!("{} · {title}", t!("recording.playbackTitle"));
        let generation = Uuid::new_v4();
        let old = restart
            .as_ref()
            .and_then(|request| self.recording.playbacks.get(&request.id));
        let zoom = old.and_then(|p| p.zoom);
        let speed = old.map_or(1., |p| p.speed);
        let position = restart
            .as_ref()
            .map_or(Duration::ZERO, |request| request.position);
        let paused = old.is_some_and(|p| p.paused) && restart.as_ref().is_some_and(|r| !r.resume);
        let metadata = old.and_then(|p| p.metadata.clone()).or_else(|| {
            let files = self.recording.library_files();
            let mut combined = AsciicastMetadata::default();
            for path in paths.iter() {
                let entry = files.iter().find(|f| {
                    &f.path == path && f.state == nyaterm_recording::library::IndexState::Ready
                })?;
                combined.markers.extend(
                    entry
                        .cast
                        .markers
                        .iter()
                        .take(4096usize.saturating_sub(combined.markers.len()))
                        .map(|at| combined.duration.saturating_add(*at)),
                );
                combined.duration = combined.duration.saturating_add(entry.cast.duration);
                combined.input_bytes = combined.input_bytes.saturating_add(entry.cast.input_bytes);
                combined.has_binary_graphics |= entry.cast.has_binary_graphics;
            }
            Some(Arc::new(combined))
        });
        let source_paths = Arc::clone(&paths);
        let (control, commands) = channel();
        let (tx, mut frames) = mpsc::channel(0);
        if crate::thread_owner::spawn_joinable("nyaterm-cast-reader", move || {
            play(
                reader,
                source_paths,
                commands,
                tx,
                Options {
                    speed,
                    start: position,
                    paused,
                },
            )
        })
        .is_err()
        {
            self.shell
                .set_status(t!("recording.playbackOpenFailed").to_string());
            cx.notify();
            return;
        }
        let session_id = if let Some(request) = restart {
            let id = request.id;
            // Seed keeps revisions monotonic, including across rapid restarts.
            self.seed_terminal_frame_session(&id, String::new(), "UTF-8");
            if position.is_zero() {
                self.shell.set_status(t!("recording.restarted").to_string());
            }
            id
        } else {
            let id = format!("playback:{generation}");
            let config = LocalSessionConfig {
                name: name.clone(),
                shell_path: None,
                shell_args: Vec::new(),
                post_login: None,
                working_dir: None,
                encoding: "UTF-8".into(),
                cols,
                rows,
                pixel_width: 0,
                pixel_height: 0,
            };
            self.session.prepare_session_metadata_for_start(
                &id,
                SessionRuntimeMetadata {
                    temporary_encoding: None,
                    confirmed_ssh_runtime_mode: None,
                    pending_ssh_startup_command: None,
                    ssh_config: None,
                    ssh_multiplex_key: None,
                    source_connection_id: None,
                    ai_execution_profile: AiExecutionProfile::Disabled,
                    launch_config: SessionLaunchConfig::Local(config),
                    disconnected: false,
                },
                None,
                None,
            );
            self.shell
                .insert_workspace_pane_root(id.clone(), WorkspacePaneNode::leaf(&id));
            self.terminal.ensure_frame_session(
                id.clone(),
                "UTF-8".into(),
                self.terminal_scrollback_line_limit(),
            );
            self.reconcile_terminal_windows();
            self.select_session(id.clone(), cx);
            self.shell.set_status(t!("recording.readOnly").to_string());
            id
        };
        // Slider focus and metadata indexing belong to the tab, not to an individual seek.
        let previous = self.recording.playbacks.get_mut(&session_id);
        let slider = previous
            .as_ref()
            .map(|p| p.slider.clone())
            .unwrap_or_else(|| cx.new(|_| NyaSliderState::new().min(0.).max(10000.).step(1.)));
        let mut scan = previous.and_then(|p| p.scan.take());
        let id = session_id.clone();
        let subscription = cx.subscribe(&slider, move |this, _, event, cx| {
            let Some(p) = this.recording.playbacks.get_mut(&id) else {
                return;
            };
            match event {
                NyaSliderEvent::Change(_) => {
                    p.dragging = true;
                    cx.notify();
                }
                NyaSliderEvent::Release(NyaSliderValue::Single(value)) => {
                    p.dragging = false;
                    if let Some(meta) = &p.metadata {
                        let at = meta.duration.mul_f64(f64::from(*value) / 10000.);
                        this.seek_playback(&id, at, false, cx);
                    }
                }
                _ => {}
            }
        });
        if scan.is_none() && metadata.is_none() && paths.len() == 1 {
            let source = path.clone();
            let id = session_id.clone();
            let task = self
                .blocking_jobs
                .submit_task("recording-duration", move |cancel| {
                    let mut reader = AsciicastReader::open(source).ok()?;
                    let mut meta = AsciicastMetadata::default();
                    reader.scan_into(&mut meta, || cancel.is_cancelled()).ok()?;
                    Some(meta)
                });
            scan = task.as_ref().ok().map(|t| t.cancellation_handle());
            cx.spawn(async move |this, cx| {
                if let Ok(Some(meta)) = await_blocking_job(task).await {
                    let _ = this.update(cx, |this, cx| {
                        if let Some(p) = this.recording.playbacks.get_mut(&id) {
                            p.metadata = Some(Arc::new(meta));
                            cx.notify();
                        }
                    });
                }
            })
            .detach();
        }
        self.recording.playbacks.insert(
            session_id.clone(),
            PlaybackState {
                paths,
                generation,
                pending: None,
                control,
                paused,
                zoom,
                finished: false,
                error: None,
                speed,
                position,
                metadata,
                slider,
                dragging: false,
                _subscription: subscription,
                scan,
            },
        );
        let pipeline = self.terminal.frame_pipeline();
        pipeline.resize_session(&session_id, cols, rows);
        cx.spawn(async move |this, cx| {
            let mut last_hidden = Instant::now();
            let mut hidden_dirty = false;
            while let Some(frame) = frames.next().await {
                if matches!(frame, Frame::End { .. }) && hidden_dirty {
                    let Ok(Some(ack)) = this.update(cx, |this, _| {
                        this.recording
                            .playbacks
                            .get(&session_id)
                            .filter(|p| p.generation == generation)
                            .map(|_| {
                                pipeline.submit_playback_batch(
                                    session_id.clone(),
                                    String::new(),
                                    None,
                                    true,
                                )
                            })
                    }) else {
                        return;
                    };
                    if ack.await.is_err() {
                        break;
                    }
                }
                let result = this.update(cx, |this, cx| {
                    let visible = this.terminal_session_has_visible_surface(&session_id);
                    let state = this.recording.playbacks.get_mut(&session_id)?;
                    if state.generation != generation {
                        return None;
                    }
                    match frame {
                        Frame::Batch {
                            text,
                            resize,
                            paint,
                        } => {
                            let paint = paint
                                && (visible
                                    || state.paused
                                    || last_hidden.elapsed() >= Duration::from_millis(500));
                            hidden_dirty = !paint;
                            if paint {
                                last_hidden = Instant::now();
                            }
                            return Some(Some(pipeline.submit_playback_batch(
                                session_id.clone(),
                                text,
                                resize,
                                paint,
                            )));
                        }
                        Frame::End { at, error } => {
                            state.position = at;
                            state.error = error;
                            state.finished = true;
                            state.paused = false;
                            if let Some(line) = error {
                                this.shell
                                    .set_status(t!("recording.damaged", line = line).to_string());
                            }
                            cx.notify();
                            return None;
                        }
                        Frame::Progress(position) => {
                            state.position = position;
                            if visible {
                                cx.notify();
                            }
                            if hidden_dirty
                                && (visible
                                    || state.paused
                                    || last_hidden.elapsed() >= Duration::from_millis(500))
                            {
                                hidden_dirty = false;
                                last_hidden = Instant::now();
                                return Some(Some(pipeline.submit_playback_batch(
                                    session_id.clone(),
                                    String::new(),
                                    None,
                                    true,
                                )));
                            }
                        }
                        Frame::Graphics => {
                            this.shell.set_status(
                                t!("recording.binaryGraphicsNotice", name = name).to_string(),
                            );
                            cx.notify();
                        }
                    }
                    Some(None)
                });
                match result {
                    Ok(Some(Some(ack))) => {
                        if ack.await.is_err() {
                            break;
                        }
                    }
                    Ok(Some(None)) => {}
                    _ => return,
                }
            }
            let _ = this.update(cx, |this, cx| {
                if let Some(p) = this.recording.playbacks.get_mut(&session_id)
                    && p.generation == generation
                {
                    p.finished = true;
                    p.error = Some(0);
                    this.shell
                        .set_status(t!("recording.playbackOpenFailed").to_string());
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
}
