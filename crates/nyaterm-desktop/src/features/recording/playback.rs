//! A cast has a terminal view and a frame worker, but no transport.
//! The reader sleeps on its control channel, so pausing, changing speed and
//! closing the tab take effect during long idle intervals as well.
use super::RecordingFeatureState;
use crate::features::{NyaTermApp, runtime_jobs::await_blocking_job};
use crate::models::{SessionLaunchConfig, SessionRuntimeMetadata, WorkspacePaneNode};
use futures::{SinkExt, StreamExt, channel::mpsc};
use gpui::Context;
use nyaterm_core::AiExecutionProfile;
use nyaterm_recording::asciicast::{AsciicastReader, parse_resize};
use nyaterm_terminal::playback::PlaybackTextFilter;
use nyaterm_transport::LocalSessionConfig;
use rust_i18n::t;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};
use uuid::Uuid;

enum Control {
    Pause(bool),
    Speed(f64),
}

enum Frame {
    Output(String),
    Resize(u16, u16),
    End(bool),
}

pub(super) struct PlaybackState {
    pub(super) path: PathBuf,
    generation: Uuid,
    control: Sender<Control>,
    paused: bool,
    finished: bool,
    speed: f64,
}

struct PlaybackClock {
    last: Instant,
    position: Duration,
    speed: f64,
    paused: bool,
}

impl PlaybackClock {
    fn advance(&mut self, now: Instant) {
        if !self.paused {
            self.position = self
                .position
                .saturating_add(now.duration_since(self.last).mul_f64(self.speed));
        }
        self.last = now;
    }

    fn wait_until(&mut self, target: Duration, commands: &Receiver<Control>) -> bool {
        loop {
            self.advance(Instant::now());
            let command = match commands.try_recv() {
                Ok(command) => command,
                Err(TryRecvError::Disconnected) => return false,
                Err(TryRecvError::Empty) if self.paused => {
                    let Ok(command) = commands.recv() else {
                        return false;
                    };
                    command
                }
                Err(TryRecvError::Empty) => {
                    let remaining = target.saturating_sub(self.position);
                    if remaining.is_zero() {
                        return true;
                    }
                    let wait = remaining.min(Duration::from_secs(3600)).div_f64(self.speed);
                    match commands.recv_timeout(wait) {
                        Ok(command) => command,
                        Err(RecvTimeoutError::Disconnected) => return false,
                        Err(RecvTimeoutError::Timeout) => continue,
                    }
                }
            };
            self.advance(Instant::now());
            match command {
                Control::Pause(paused) => self.paused = paused,
                Control::Speed(speed) => self.speed = speed,
            }
        }
    }
}

fn play(
    mut reader: AsciicastReader,
    commands: Receiver<Control>,
    mut frames: mpsc::Sender<Frame>,
    speed: f64,
) {
    let mut clock = PlaybackClock {
        last: Instant::now(),
        position: Duration::ZERO,
        speed,
        paused: false,
    };
    let mut filter = PlaybackTextFilter::default();
    loop {
        let frame = match reader.next_event() {
            Ok(Some(event)) => {
                if !clock.wait_until(event.at, &commands) {
                    return;
                }
                match event.code.as_str() {
                    "o" => Frame::Output(filter.push(&event.data)),
                    "r" => match parse_resize(&event.data) {
                        Ok((cols, rows)) => Frame::Resize(cols, rows),
                        Err(_) => Frame::End(false),
                    },
                    // Inputs are for audit only. They must never enter a PTY.
                    _ => continue,
                }
            }
            Ok(None) => Frame::End(true),
            Err(_) => Frame::End(false),
        };
        let done = matches!(frame, Frame::End(_));
        if futures::executor::block_on(frames.send(frame)).is_err() || done {
            return;
        }
    }
}

impl RecordingFeatureState {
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
        if let Some(state) = self.recording.playbacks.get(id) {
            self.load_playback(
                state.path.clone(),
                Some((id.to_owned(), state.generation)),
                cx,
            );
        }
    }

    pub(in crate::features) fn open_recording_playback(
        &mut self,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        self.load_playback(path, None, cx);
    }

    fn load_playback(
        &mut self,
        path: PathBuf,
        restart: Option<(String, Uuid)>,
        cx: &mut Context<Self>,
    ) {
        let source = path.clone();
        let task = self
            .blocking_jobs
            .submit_task("recording-open", move |_| AsciicastReader::open(source));
        cx.spawn(async move |this, cx| {
            let result = await_blocking_job(task).await;
            let _ = this.update(cx, |this, cx| {
                if let Some((id, previous)) = &restart
                    && this
                        .recording
                        .playbacks
                        .get(id)
                        .is_none_or(|state| state.generation != *previous)
                {
                    return;
                }
                if let Ok(Ok(reader)) = result {
                    this.begin_playback(path, reader, restart.map(|(id, _)| id), cx);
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
        path: PathBuf,
        reader: AsciicastReader,
        restart: Option<String>,
        cx: &mut Context<Self>,
    ) {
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
        let speed = restart
            .as_ref()
            .and_then(|id| self.recording.playbacks.get(id))
            .map_or(1.0, |p| p.speed);
        let (control, commands) = channel();
        let (tx, mut frames) = mpsc::channel(2);
        if std::thread::Builder::new()
            .name("nyaterm-cast-reader".into())
            .spawn(move || play(reader, commands, tx, speed))
            .is_err()
        {
            self.shell
                .set_status(t!("recording.playbackOpenFailed").to_string());
            cx.notify();
            return;
        }
        let session_id = if let Some(id) = restart {
            // Seed keeps revisions monotonic, including across rapid restarts.
            self.seed_terminal_frame_session(&id, String::new(), "UTF-8");
            self.shell.set_status(t!("recording.restarted").to_string());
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
            self.shell
                .set_status(t!("recording.binaryGraphicsNotice", name = name).to_string());
            id
        };
        self.recording.playbacks.insert(
            session_id.clone(),
            PlaybackState {
                path,
                generation,
                control,
                paused: false,
                finished: false,
                speed,
            },
        );
        let pipeline = self.terminal.frame_pipeline();
        pipeline.resize_session(&session_id, cols, rows);
        cx.spawn(async move |this, cx| {
            while let Some(frame) = frames.next().await {
                let active = this.update(cx, |this, cx| {
                    let Some(state) = this.recording.playbacks.get_mut(&session_id) else {
                        return false;
                    };
                    if state.generation != generation {
                        return false;
                    }
                    match frame {
                        Frame::Output(text) => {
                            pipeline.submit_playback_output(session_id.clone(), text)
                        }
                        Frame::Resize(cols, rows) => {
                            pipeline.resize_session(&session_id, cols, rows)
                        }
                        Frame::End(success) => {
                            state.finished = true;
                            state.paused = false;
                            if !success {
                                this.shell
                                    .set_status(t!("recording.playbackOpenFailed").to_string());
                            }
                            cx.notify();
                            return false;
                        }
                    }
                    true
                });
                if !matches!(active, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
}
