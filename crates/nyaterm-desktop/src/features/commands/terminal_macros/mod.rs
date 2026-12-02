use futures::channel::oneshot;
use gpui::Task;
use nyaterm_core::terminal_macro::{
    MacroCatalog, MacroStep, TerminalMacro, recorder::MacroRecorder, runner::MacroRunner,
};
use nyaterm_terminal_runtime::frame::{OutputObservation, OutputSubscription};
use std::collections::BTreeMap;
use std::time::Instant;
use zeroize::Zeroizing;

mod files;
mod runtime;
mod view;

#[derive(Default)]
pub(in crate::features) struct MacroFeatureState {
    pub catalog: MacroCatalog,
    pub open: bool,
    pub editor: Option<MacroEditor>,
    pub recording: Option<Recording>,
    pub running: Option<Running>,
    pub pending_run: Option<TerminalMacro>,
    pub pending_target: Option<(String, u64)>,
    pub variables: BTreeMap<String, String>,
    pub input: Zeroizing<String>,
    pub input_ready: bool,
    pub busy: bool,
    pub status: String,
    pub suppress_capture: bool,
    pub ticker: Option<Task<()>>,
}

impl MacroFeatureState {
    pub(in crate::features) fn modal_open(&self) -> bool {
        self.open
            || self.pending_run.is_some()
            || self
                .running
                .as_ref()
                .is_some_and(|run| run.prompt.is_some())
    }
}

pub(in crate::features) struct MacroEditor {
    pub document: TerminalMacro,
    pub expected: Option<TerminalMacro>,
    pub selected: usize,
    pub step_draft: Option<MacroStep>,
    pub number: String,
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
