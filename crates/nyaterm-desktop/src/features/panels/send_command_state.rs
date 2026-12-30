//! Window-owned send tabs with independent composers, delivery options and runs.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{App, Entity};
use nyaterm_core::command_draft::{DraftOrigin, DraftProvenance};
use nyaterm_core::hex_document::{HexCopyFormat, format_hex};
use nyaterm_core::send_command::{SendCommandStatistics, TextSendStatistics};
use nyaterm_transport::SessionKind;
use nyaterm_ui::hex_editor::NyaHexEditorState;

#[cfg(test)]
use crate::send_command::SendCommandControlFocus;
use crate::send_command::{
    SendCommandDataType, SendCommandLineEnding, SendCommandMode, SendCommandTarget,
};

pub(in crate::features) struct SendCommandFeatureState {
    target_picker_open: bool,
    hovered_target: Option<String>,
    focused_target: Option<String>,
    preview_keyboard: bool,
    remembered_targets:
        std::collections::HashMap<String, super::send_command_targets::SendTargetRow>,
    target_picker_focus: gpui::FocusHandle,
    target_trigger_focus: gpui::FocusHandle,
    tabs: Vec<SendCommandTab>,
    active_tab: SendCommandTabId,
    next_tab_number: u64,
    viewport_width: f32,
    pub(in crate::features) tab_scroll: gpui::ScrollHandle,
    pub(in crate::features) tabs_overflow: bool,
    pub(in crate::features) tabs_viewport_width: f32,
    pub(in crate::features) reveal_active_tab: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::features) struct SendCommandTabId(u64);
impl SendCommandTabId {
    pub(in crate::features) fn input_id(self, control: &str) -> String {
        format!("send-command.tab.{}.{control}", self.0)
    }
    pub(in crate::features) fn parse_input(id: &str) -> Option<(Self, &str)> {
        let (number, control) = id.strip_prefix("send-command.tab.")?.split_once('.')?;
        Some((Self(number.parse().ok()?), control))
    }
}
struct SendCommandTab {
    id: SendCommandTabId,
    name: String,
    composer: SendCommandComposerState,
    options: SendCommandOptionsState,
    progress: SendCommandProgressState,
}

/// The payload being composed and where the caret is.
struct SendCommandComposerState {
    text_draft: String,
    text_statistics: TextSendStatistics,
    script_statistics: std::cell::RefCell<
        Vec<(
            SendCommandMode,
            SendCommandLineEnding,
            SendCommandStatistics,
        )>,
    >,
    provenance: DraftProvenance,
    hex: Entity<NyaHexEditorState>,
}

impl SendCommandComposerState {
    fn set_text(&mut self, text: String) {
        self.text_statistics = TextSendStatistics::from_text(&text);
        self.script_statistics.get_mut().clear();
        self.text_draft = text;
    }

    fn script_statistics(
        &self,
        mode: SendCommandMode,
        ending: SendCommandLineEnding,
    ) -> SendCommandStatistics {
        use nyaterm_core::send_command::{SendCommandPlan, TextInterpretation};

        // Mixed serial and shell targets can use different endings in the same frame.
        let mut cache = self.script_statistics.borrow_mut();
        if let Some((_, _, stats)) = cache.iter().find(|(m, e, _)| (*m, *e) == (mode, ending)) {
            return *stats;
        }
        let stats = SendCommandPlan::text(
            &self.text_draft,
            mode,
            ending,
            TextInterpretation::EscapedLines,
            std::time::Duration::ZERO,
        )
        .statistics();
        cache.push((mode, ending, stats));
        stats
    }
}

/// How the payload is interpreted and delivered.
#[derive(Clone)]
struct SendCommandOptionsState {
    data_type: SendCommandDataType,
    text_mode: SendCommandMode,
    interpret_escapes: bool,
    hex_mode: SendCommandMode,
    line_ending: SendCommandLineEnding,
    target: SendCommandTarget,
    count: Option<u32>,
    count_input: String,
    interval_ms: u64,
    interval_input: String,
}

/// In-flight send: cancellation flag and the counters shown in the bar.
#[derive(Default)]
struct SendCommandProgressState {
    // None retains an initially unavailable target; it must never join this run later.
    targets: Vec<(String, Option<u64>)>,
    sending: bool,
    run_id: Option<u64>,
    cancel: Option<Arc<AtomicBool>>,
    completed: u32,
    total: u32,
    round: u32,
    rounds: u32,
}

#[derive(Clone)]
pub(in crate::features) struct SendCommandPresentationState {
    pub tab_id: SendCommandTabId,
    pub draft: String,
    pub provenance: DraftProvenance,
    pub hex: Entity<NyaHexEditorState>,
    pub viewport_width: f32,
    pub data_type: SendCommandDataType,
    pub interpret_escapes: bool,
    pub mode: SendCommandMode,
    pub line_ending: SendCommandLineEnding,
    pub target: SendCommandTarget,
    pub count_input: String,
    pub interval_input: String,
    pub sending: bool,
    pub completed: u32,
    pub total: u32,
    pub round: u32,
    pub rounds: u32,
}

pub(in crate::features) struct SendCommandRunState {
    pub cancel: Arc<AtomicBool>,
    pub infinite: bool,
    pub rounds: u32,
    pub interval_ms: u64,
    pub raw_units: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::features) struct SendCommandProgressResult {
    pub completed: u32,
    pub total: u32,
    pub round: u32,
}

impl SendCommandFeatureState {
    pub(in crate::features) fn new(cx: &mut App) -> Self {
        Self {
            target_picker_open: false,
            hovered_target: None,
            focused_target: None,
            preview_keyboard: false,
            remembered_targets: Default::default(),
            target_picker_focus: cx.focus_handle(),
            target_trigger_focus: cx.focus_handle(),
            tabs: vec![SendCommandTab::new(SendCommandTabId(1), cx)],
            active_tab: SendCommandTabId(1),
            next_tab_number: 2,
            viewport_width: 0.,
            tab_scroll: gpui::ScrollHandle::new(),
            tabs_overflow: false,
            tabs_viewport_width: 0.,
            reveal_active_tab: true,
        }
    }

    pub(in crate::features) fn presentation(&self, cx: &App) -> SendCommandPresentationState {
        let mut snapshot = self.view_presentation(cx);
        if self.active().options.data_type == SendCommandDataType::Hex {
            snapshot.draft = self.draft_for_send(false, cx);
        }
        snapshot
    }

    pub(in crate::features) fn view_presentation(&self, _cx: &App) -> SendCommandPresentationState {
        SendCommandPresentationState {
            tab_id: self.active_tab,
            // Hex views already own decoded bytes; formatting the entire payload
            // is needed only when sending, not on every frame.
            draft: if self.active().options.data_type == SendCommandDataType::Text {
                self.active().composer.text_draft.clone()
            } else {
                String::new()
            },
            provenance: if self.active().options.data_type == SendCommandDataType::Text {
                self.active().composer.provenance.clone()
            } else {
                DraftProvenance::default()
            },
            hex: self.active().composer.hex.clone(),
            viewport_width: self.viewport_width,
            data_type: self.active().options.data_type,
            interpret_escapes: self.active().options.interpret_escapes,
            mode: self.active().options.mode(),
            line_ending: self.active().options.line_ending,
            target: self.active().options.target.clone(),
            count_input: self.active().options.count_input.clone(),
            interval_input: self.active().options.interval_input.clone(),
            sending: self.active_is_sending(),
            completed: self.active().progress.completed,
            total: self.active().progress.total,
            round: self.active().progress.round,
            rounds: self.active().progress.rounds,
        }
    }

    pub(in crate::features) fn set_viewport_width(&mut self, width: f32) -> bool {
        if (self.viewport_width - width).abs() <= 1. {
            return false;
        }
        self.viewport_width = width;
        true
    }

    pub(in crate::features) fn convert_to_hex(&mut self, cx: &mut App) -> bool {
        if self.active_is_sending() {
            return false;
        }
        let bytes = self.active().composer.text_draft.as_bytes().to_vec();
        self.active()
            .composer
            .hex
            .update(cx, |hex, cx| hex.set_bytes(bytes, cx));
        self.set_data_type(SendCommandDataType::Hex);
        true
    }

    pub(in crate::features) fn decode_utf8(&mut self, cx: &App) -> Result<(), ()> {
        if self.active_is_sending()
            || self
                .active_mut()
                .composer
                .hex
                .read(cx)
                .document()
                .pending_nibble()
                .is_some()
        {
            return Err(());
        }
        let text = std::str::from_utf8(self.active().composer.hex.read(cx).document().bytes())
            .map_err(|_| ())?
            .to_owned();
        self.active_mut().composer.set_text(text);
        self.active_mut().composer.provenance = DraftProvenance::default();
        self.set_data_type(SendCommandDataType::Text);
        Ok(())
    }

    pub(in crate::features) fn is_sending(&self) -> bool {
        self.tabs.iter().any(|tab| tab.progress.sending)
    }

    pub(in crate::features) fn target(&self) -> &SendCommandTarget {
        &self.active().options.target
    }

    #[cfg(test)]
    pub(in crate::features) fn apply_control_input(
        &mut self,
        control: SendCommandControlFocus,
        value: String,
    ) -> bool {
        if self.active_is_sending() {
            return false;
        }
        match control {
            SendCommandControlFocus::Count => {
                self.active_mut().options.count_input = value;
                self.active_mut().options.apply_count_input(true);
            }
            SendCommandControlFocus::Interval => {
                self.active_mut().options.interval_input = value;
                self.active_mut().options.apply_interval_input(true);
            }
        }
        true
    }

    #[cfg(test)]
    pub(in crate::features) fn synced_control_input(
        &mut self,
        control: SendCommandControlFocus,
    ) -> String {
        match control {
            SendCommandControlFocus::Count => self.sync_count_input(),
            SendCommandControlFocus::Interval => self.sync_interval_input(),
        }
    }

    pub(in crate::features) fn clear_draft(&mut self, cx: &mut App) {
        match self.active_mut().options.data_type {
            SendCommandDataType::Text => {
                self.active_mut().composer.set_text(String::new());
                self.active_mut().composer.provenance = DraftProvenance::default();
            }
            SendCommandDataType::Hex => self
                .active_mut()
                .composer
                .hex
                .update(cx, |hex, cx| hex.clear(cx)),
        }
    }

    /// Never discard edits made while an earlier payload was being sent.
    #[cfg(test)]
    pub(in crate::features) fn clear_sent_draft(
        &mut self,
        enabled: bool,
        completed_successfully: bool,
        sent_draft: &str,
        cx: &mut App,
    ) -> bool {
        if !enabled
            || !completed_successfully
            || self.draft_for_send(false, cx) != sent_draft
            || (self.active_mut().options.data_type == SendCommandDataType::Hex
                && self
                    .active_mut()
                    .composer
                    .hex
                    .read(cx)
                    .document()
                    .pending_nibble()
                    .is_some())
        {
            return false;
        }
        self.clear_draft(cx);
        true
    }

    #[cfg(test)]
    pub(in crate::features) fn apply_draft(&mut self, text: String) {
        if self.active_mut().composer.text_draft != text {
            self.active_mut().composer.provenance.edit(text.is_empty());
        }
        self.active_mut().composer.set_text(text);
    }

    pub(in crate::features) fn fill_plugin_draft(
        &mut self,
        text: String,
        origin: DraftOrigin,
        replace: bool,
    ) {
        let empty = self.active().composer.text_draft.is_empty();
        self.active_mut()
            .composer
            .provenance
            .fill(origin, replace, empty);
        self.active_mut().composer.set_text(text);
    }

    pub(in crate::features) fn draft_for_send(&self, append_enter: bool, cx: &App) -> String {
        let mut draft = match self.active().options.data_type {
            SendCommandDataType::Text => self.active().composer.text_draft.clone(),
            SendCommandDataType::Hex => format_hex(
                self.active().composer.hex.read(cx).document().bytes(),
                HexCopyFormat::Hex,
            ),
        };
        if append_enter && self.active().options.data_type == SendCommandDataType::Text {
            draft.push('\n');
        }
        draft
    }

    fn validate_for_send(&self, cx: &App) -> Result<(), String> {
        if nyaterm_core::send_command::parse_interval_ms(&self.active().options.interval_input)
            .is_none()
        {
            return Err(
                nyaterm_i18n::t!("quickCommands.errorSegmentedIntervalInvalid").to_string(),
            );
        }
        if self.active().options.data_type == SendCommandDataType::Hex
            && self.active().composer.hex.read(cx).error().is_some()
        {
            return Err("invalid paste: expected hexadecimal bytes".to_string());
        }
        if self.active().options.data_type == SendCommandDataType::Hex
            && self
                .active()
                .composer
                .hex
                .read(cx)
                .document()
                .pending_nibble()
                .is_some()
        {
            return Err("incomplete hexadecimal byte".to_string());
        }
        Ok(())
    }

    pub(in crate::features) fn payload_statistics(
        &self,
        kind: Option<SessionKind>,
        cx: &App,
    ) -> Result<SendCommandStatistics, String> {
        self.validate_for_send(cx)?;
        if self.active().options.data_type == SendCommandDataType::Hex {
            let bytes = self.active().composer.hex.read(cx).document().bytes().len();
            Ok(SendCommandStatistics {
                bytes,
                units: if self.active().options.mode() == SendCommandMode::Byte {
                    bytes
                } else {
                    usize::from(bytes > 0)
                },
            })
        } else {
            let tab = self.active();
            let ending = crate::send_command::target_line_ending(kind, tab.options.line_ending);
            let mode = tab.options.mode();
            Ok(if tab.options.interpret_escapes {
                tab.composer.script_statistics(mode, ending)
            } else {
                tab.composer.text_statistics.for_delivery(mode, ending)
            })
        }
    }

    pub(in crate::features) fn build_plan(
        &self,
        draft: &str,
        session_kind: Option<SessionKind>,
        cx: &App,
    ) -> Result<nyaterm_core::send_command::SendCommandPlan, String> {
        self.validate_for_send(cx)?;
        use nyaterm_core::send_command::{SendCommandPlan, TextInterpretation};
        let interval = std::time::Duration::from_millis(
            nyaterm_core::send_command::parse_interval_ms(&self.active().options.interval_input)
                .expect("validated interval"),
        );
        match self.active().options.data_type {
            SendCommandDataType::Hex => {
                SendCommandPlan::hex(draft, self.active().options.mode(), interval)
            }
            SendCommandDataType::Text => Ok(SendCommandPlan::text(
                draft,
                self.active().options.mode(),
                crate::send_command::target_line_ending(
                    session_kind,
                    self.active().options.line_ending,
                ),
                if self.active().options.interpret_escapes {
                    TextInterpretation::EscapedLines
                } else {
                    TextInterpretation::Plain
                },
                interval,
            )),
        }
    }

    pub(in crate::features) fn begin_send(&mut self, units_per_round: u32) -> SendCommandRunState {
        self.set_target_picker_open(false);
        let infinite = self.active_mut().options.count.is_none();
        let rounds = self.active_mut().options.count.unwrap_or(1).max(1);
        let cancel = Arc::new(AtomicBool::new(false));
        assert!(!self.active_is_sending(), "only one command send per tab");
        self.active_mut().progress = SendCommandProgressState {
            targets: Vec::new(),
            sending: true,
            run_id: None,
            cancel: Some(cancel.clone()),
            completed: 0,
            total: if infinite {
                0
            } else {
                units_per_round.saturating_mul(rounds)
            },
            round: 0,
            rounds: if infinite { 0 } else { rounds },
        };
        SendCommandRunState {
            cancel,
            infinite,
            rounds,
            interval_ms: self.active().options.interval_ms,
            raw_units: self.active_mut().options.data_type == SendCommandDataType::Hex,
        }
    }

    fn run_progress_mut(
        &mut self,
        tab: SendCommandTabId,
        run: u64,
    ) -> Option<&mut SendCommandProgressState> {
        self.tabs
            .iter_mut()
            .find(|entry| entry.id == tab)
            .map(|entry| &mut entry.progress)
            .filter(|progress| progress.sending && progress.run_id == Some(run))
    }

    pub(in crate::features) fn set_progress_round(
        &mut self,
        tab: SendCommandTabId,
        run: u64,
        round: u32,
    ) {
        if let Some(progress) = self.run_progress_mut(tab, run) {
            progress.round = round;
        }
    }

    pub(in crate::features) fn finish_send(
        &mut self,
        tab: SendCommandTabId,
        run: u64,
    ) -> Option<SendCommandProgressResult> {
        let progress = self.run_progress_mut(tab, run)?;
        progress.sending = false;
        progress.cancel = None;
        progress.run_id = None;
        Some(SendCommandProgressResult {
            completed: progress.completed,
            total: progress.total,
            round: progress.round,
        })
    }

    pub(in crate::features) fn freeze_targets(&mut self, targets: Vec<(String, Option<u64>)>) {
        self.active_mut().progress.targets = targets;
    }
    pub(in crate::features) fn frozen_targets(&self) -> Option<&[(String, Option<u64>)]> {
        self.active_is_sending()
            .then_some(self.active().progress.targets.as_slice())
    }
    pub(in crate::features) fn remembered_target(
        &self,
        id: &str,
    ) -> Option<&super::send_command_targets::SendTargetRow> {
        self.remembered_targets.get(id)
    }
    pub(in crate::features) fn remember_targets(
        &mut self,
        rows: Vec<super::send_command_targets::SendTargetRow>,
    ) {
        let selected = self
            .tabs
            .iter()
            .flat_map(|tab| match &tab.options.target {
                SendCommandTarget::Sessions(selection) => selection.ids().to_vec(),
                _ => Vec::new(),
            })
            .chain(
                self.tabs
                    .iter()
                    .flat_map(|tab| tab.progress.targets.iter().map(|(id, _)| id.clone())),
            )
            .collect::<std::collections::HashSet<_>>();
        self.remembered_targets
            .retain(|id, _| selected.contains(id));
        for row in rows
            .into_iter()
            .filter(|row| !row.closed && selected.contains(&row.id))
        {
            self.remembered_targets.insert(row.id.clone(), row);
        }
    }
    pub(in crate::features) fn preview_target(
        &mut self,
        id: &str,
        highlighted: bool,
        keyboard: bool,
    ) -> bool {
        if !self.target_picker_open {
            return false;
        }
        let slot = if keyboard {
            &mut self.focused_target
        } else {
            &mut self.hovered_target
        };
        if highlighted {
            if slot.as_deref() == Some(id) && self.preview_keyboard == keyboard {
                return false;
            }
            *slot = Some(id.to_string());
            self.preview_keyboard = keyboard;
        } else if slot.as_deref() == Some(id) {
            *slot = None;
        } else {
            return false;
        }
        true
    }
    pub(in crate::features) fn previewed_target(&self) -> Option<&str> {
        self.target_picker_open
            .then(|| {
                if self.preview_keyboard {
                    self.focused_target
                        .as_deref()
                        .or(self.hovered_target.as_deref())
                } else {
                    self.hovered_target
                        .as_deref()
                        .or(self.focused_target.as_deref())
                }
            })
            .flatten()
    }

    pub(in crate::features) fn set_run_id(&mut self, run_id: u64) {
        self.active_mut().progress.run_id = Some(run_id);
    }
    pub(in crate::features) fn run_id(&self) -> Option<u64> {
        self.active().progress.run_id
    }
    pub(in crate::features) fn complete_progress_units(
        &mut self,
        tab: SendCommandTabId,
        run: u64,
        units: u64,
    ) {
        if let Some(progress) = self.run_progress_mut(tab, run) {
            progress.completed = progress
                .completed
                .saturating_add(units.min(u32::MAX as u64) as u32);
        }
    }

    pub(in crate::features) fn request_cancel(&self) -> bool {
        let Some(cancel) = self.active().progress.cancel.as_ref() else {
            return false;
        };
        cancel.store(true, Ordering::SeqCst);
        true
    }

    pub(in crate::features) fn set_target(&mut self, target: SendCommandTarget) -> bool {
        if self.active_is_sending() {
            return false;
        }
        self.active_mut().options.target = target;
        true
    }

    pub(in crate::features) fn target_picker_focus(&self) -> &gpui::FocusHandle {
        &self.target_picker_focus
    }
    pub(in crate::features) fn target_trigger_focus(&self) -> &gpui::FocusHandle {
        &self.target_trigger_focus
    }

    pub(in crate::features) fn target_picker_open(&self) -> bool {
        self.target_picker_open
    }

    pub(in crate::features) fn set_target_picker_open(&mut self, open: bool) {
        self.target_picker_open = open;
        if !open {
            self.hovered_target = None;
            self.focused_target = None;
        }
    }

    pub(in crate::features) fn toggle_target_session(&mut self, id: String, kind: SessionKind) {
        if self.active_is_sending() {
            return;
        }
        if !crate::send_command::is_send_command_session_kind(kind) {
            return;
        }
        if !matches!(
            self.active_mut().options.target,
            SendCommandTarget::Sessions(_)
        ) {
            self.active_mut().options.target = SendCommandTarget::Sessions(Default::default());
        }
        if let SendCommandTarget::Sessions(selection) = &mut self.active_mut().options.target {
            selection.toggle(id, kind);
        }
    }

    pub(in crate::features) fn reset_default_interval(&mut self) -> String {
        self.active_mut().options.apply_default_interval();
        self.sync_interval_input()
    }

    pub(in crate::features) fn set_data_type(
        &mut self,
        data_type: SendCommandDataType,
    ) -> Option<String> {
        if self.active_is_sending() {
            return None;
        }
        self.active_mut().options.data_type = data_type;
        Some(self.reset_default_interval())
    }

    pub(in crate::features) fn set_interpret_escapes(&mut self, enabled: bool) {
        if !self.active_is_sending() && self.active().options.data_type == SendCommandDataType::Text
        {
            self.active_mut().options.interpret_escapes = enabled;
        }
    }

    pub(in crate::features) fn set_mode(&mut self, mode: SendCommandMode) -> Option<String> {
        if self.active_is_sending() {
            return None;
        }
        match (self.active_mut().options.data_type, mode) {
            (
                SendCommandDataType::Text,
                SendCommandMode::Packet | SendCommandMode::Line | SendCommandMode::Character,
            ) => self.active_mut().options.text_mode = mode,
            (SendCommandDataType::Hex, SendCommandMode::Byte | SendCommandMode::Packet) => {
                self.active_mut().options.hex_mode = mode
            }
            _ => return None,
        }
        Some(self.reset_default_interval())
    }

    pub(in crate::features) fn set_line_ending(
        &mut self,
        line_ending: SendCommandLineEnding,
    ) -> bool {
        if self.active_is_sending() {
            return false;
        }
        self.active_mut().options.line_ending = line_ending;
        true
    }

    #[cfg(test)]
    fn sync_count_input(&mut self) -> String {
        let label = self.active().options.count_label();
        self.active_mut().options.count_input = label;
        self.active_mut().options.count_input.clone()
    }

    fn sync_interval_input(&mut self) -> String {
        self.active_mut().options.sync_interval_input();
        self.active_mut().options.interval_input.clone()
    }
}

/// Option edits that only touch how the payload is interpreted and delivered.
impl SendCommandOptionsState {
    fn mode(&self) -> SendCommandMode {
        match self.data_type {
            SendCommandDataType::Text => self.text_mode,
            SendCommandDataType::Hex => self.hex_mode,
        }
    }

    /// Parses the repeat-count field.
    ///
    /// `live` means the user is still typing, so an unparsable value is left
    /// alone rather than snapped back to 1.
    fn apply_count_input(&mut self, live: bool) {
        let trimmed = self.count_input.trim();
        if trimmed == "∞" || trimmed.eq_ignore_ascii_case("inf") {
            self.count = None;
            return;
        }
        if let Ok(value) = trimmed.parse::<u32>() {
            self.count = Some(value.clamp(1, 9999));
        } else if !live {
            self.count = Some(1);
        }
    }

    fn sync_interval_input(&mut self) {
        self.interval_input = nyaterm_core::send_command::format_interval_ms(self.interval_ms);
    }

    fn count_label(&self) -> String {
        self.count
            .map(|count| count.to_string())
            .unwrap_or_else(|| "∞".to_string())
    }

    fn apply_interval_input(&mut self, live: bool) {
        if let Some(interval) = nyaterm_core::send_command::parse_interval_ms(&self.interval_input)
        {
            self.interval_ms = interval;
        } else if !live {
            self.apply_default_interval();
        }
    }

    fn apply_default_interval(&mut self) {
        self.interval_ms = match (self.data_type, self.mode()) {
            (SendCommandDataType::Hex, SendCommandMode::Byte) => 20,
            (_, SendCommandMode::Packet) | (SendCommandDataType::Hex, _) => 0,
            (SendCommandDataType::Text, SendCommandMode::Line) => 1_000,
            (SendCommandDataType::Text, _) => 20,
        };
    }
}

mod tabs;
#[cfg(test)]
mod tests;
