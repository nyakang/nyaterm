//! Bypass trigger observer attached to a terminal frame session.

use nyaterm_core::automation::trigger_matcher::{TriggerMatcherSpec, TriggerTapEngine};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TriggerMatchSignal {
    pub(super) generation: u64,
    pub(super) rule_id: String,
}

#[derive(Debug)]
pub(super) struct TriggerTapState {
    generation: u64,
    engine: TriggerTapEngine,
}

impl TriggerTapState {
    pub(super) fn new(generation: u64, specs: &[TriggerMatcherSpec]) -> Option<Self> {
        let engine = TriggerTapEngine::compile(specs);
        if engine.is_empty() {
            None
        } else {
            Some(Self { generation, engine })
        }
    }

    pub(super) fn reset_buffer(&mut self) {
        self.engine.reset_buffer();
    }

    pub(super) fn observe(
        &mut self,
        text: &str,
        alternate_screen: bool,
        out: &mut Vec<TriggerMatchSignal>,
    ) {
        for rule_id in self.engine.push(text, alternate_screen) {
            out.push(TriggerMatchSignal {
                generation: self.generation,
                rule_id,
            });
        }
    }
}
