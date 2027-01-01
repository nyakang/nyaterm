use futures::channel::oneshot;
use gpui::Task;
use nyaterm_core::terminal_macro::{
    MacroCatalog, MacroStep, editor::MacroEditor, recorder::MacroRecorder, runner::MacroRunner,
};
use nyaterm_terminal_runtime::frame::{OutputObservation, OutputSubscription};
use std::time::Instant;
use zeroize::Zeroizing;

mod files;
mod runtime;
mod variables;
mod view;

#[derive(Default)]
pub(in crate::features) struct MacroFeatureState {
    pub catalog: MacroCatalog,
    pub loading: bool,
    pub load_error: bool,
    pub editor: Option<MacroEditor>,
    pub(super) step_scroll: gpui::UniformListScrollHandle,
    pub recording: Option<Recording>,
    pub running: Option<Running>,
    pub pending_run: Option<variables::PendingMacroRun>,
    pub input: Zeroizing<String>,
    pub input_ready: bool,
    pub busy: bool,
    pub status: String,
    pub suppress_capture: bool,
    pub ticker: Option<Task<()>>,
}

impl MacroFeatureState {
    pub(in crate::features) fn editor_is_dirty(&self) -> bool {
        self.editor.as_ref().is_some_and(MacroEditor::dirty)
    }
}

pub(in crate::features) struct Recording {
    pub(in crate::features) session: String,
    instance: u64,
    started: Instant,
    pub recorder: MacroRecorder,
}

pub(in crate::features) struct Running {
    pub(in crate::features) session: String,
    instance: u64,
    run_id: u64,
    started: Instant,
    pub runner: MacroRunner,
    pub name: String,
    arm_started: Option<Instant>,
    boundary: Option<(String, usize, MacroStep)>,
    subscription: Option<(usize, OutputSubscription)>,
    result: Option<(usize, oneshot::Receiver<OutputObservation>)>,
    pub prompt: Option<(String, bool, bool)>,
}
