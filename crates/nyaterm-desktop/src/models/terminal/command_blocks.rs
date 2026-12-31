use nyaterm_terminal::TerminalSnapshot;
use nyaterm_terminal::command_blocks::{CommandBlock, CommandBlockId};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct TerminalCommandBlockState {
    pub selected: Option<CommandBlockId>,
    pub collapsed: BTreeSet<CommandBlockId>,
    /// Session-local annotations keyed by the stable command-block identity.
    notes: BTreeMap<CommandBlockId, String>,
    /// Absolute row anchors for command blocks observed outside the current
    /// viewport. Notes remain searchable after the user scrolls away from the
    /// block, while the current snapshot still provides the freshest anchor.
    /// `retain` drops unannotated anchors on every frame, so this index is
    /// bounded by the user's retained notes and folds instead of terminal
    /// history churn.
    known_starts: BTreeMap<CommandBlockId, usize>,
    /// Small presentation details retained for annotated blocks so the notes
    /// panel can render without rescanning terminal history.
    note_details: BTreeMap<CommandBlockId, CommandNoteDetails>,
    /// Validation tags for requested folds, owned by this presentation state.
    collapsed_revisions: BTreeMap<CommandBlockId, u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CommandNoteAnchor {
    pub id: CommandBlockId,
    pub absolute_line: usize,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct CommandNoteDetails {
    pub command_preview: String,
    pub output_lines: usize,
    pub complete: bool,
}

fn update_note_details_in_map(
    note_details: &mut BTreeMap<CommandBlockId, CommandNoteDetails>,
    block: &CommandBlock,
    snapshot: &TerminalSnapshot,
) {
    if let Some(existing) = note_details.get_mut(&block.id) {
        if !existing.command_preview.is_empty()
            && existing.complete
            && block.complete
            && existing.output_lines == block.output_lines
        {
            return;
        }
        if (existing.command_preview.is_empty() || !existing.complete)
            && let Some(preview) = command_preview_from_snapshot(snapshot, block.rows.start)
        {
            existing.command_preview = preview;
        }
        existing.output_lines = block.output_lines;
        existing.complete = block.complete;
        return;
    }
    let command_preview =
        command_preview_from_snapshot(snapshot, block.rows.start).unwrap_or_default();
    note_details.insert(
        block.id,
        CommandNoteDetails {
            command_preview,
            output_lines: block.output_lines,
            complete: block.complete,
        },
    );
}

pub(crate) fn snapshot_source_start(snapshot: &TerminalSnapshot) -> usize {
    snapshot
        .total_rows
        .saturating_sub(snapshot.display_offset)
        .saturating_sub(snapshot.row_count())
}

pub(crate) fn command_preview_from_snapshot(
    snapshot: &TerminalSnapshot,
    absolute_start: usize,
) -> Option<String> {
    let source_start = snapshot_source_start(snapshot);
    let local_row = absolute_start.checked_sub(source_start)?;
    let text = snapshot.row(local_row)?.text.trim();
    if text.is_empty() {
        None
    } else {
        Some(text.chars().take(256).collect())
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum CommandBlockAction {
    Select(CommandBlockId),
    Toggle(CommandBlockId),
}

/// Late worker frames may still carry folds after the user disables the rail.
/// Keep their physical rows and no-wrap index, but remove the obsolete projection.
pub(crate) fn expanded_command_snapshot(
    mut snapshot: std::sync::Arc<nyaterm_terminal::TerminalSnapshot>,
) -> std::sync::Arc<nyaterm_terminal::TerminalSnapshot> {
    if snapshot
        .display_rows
        .as_ref()
        .is_some_and(|index| index.has_folds())
    {
        std::sync::Arc::make_mut(&mut snapshot).display_rows = None;
    }
    snapshot
}

impl TerminalCommandBlockState {
    pub fn note(&self, id: CommandBlockId) -> Option<&str> {
        self.notes.get(&id).map(String::as_str)
    }

    pub fn note_count(&self) -> usize {
        self.notes.len()
    }

    pub fn set_note(&mut self, id: CommandBlockId, note: &str) {
        let note = note.trim();
        if note.is_empty() {
            self.notes.remove(&id);
            if !self.collapsed.contains(&id) {
                self.known_starts.remove(&id);
                self.note_details.remove(&id);
            }
        } else {
            self.notes.insert(id, note.to_owned());
        }
    }

    pub fn observe_block(&mut self, id: CommandBlockId, snapshot: &TerminalSnapshot) {
        let Ok(index) = snapshot
            .command_blocks
            .binary_search_by_key(&id, |block| block.id)
        else {
            return;
        };
        let block = &snapshot.command_blocks[index];
        self.known_starts.insert(block.id, block.rows.start);
        if self.notes.contains_key(&block.id) {
            update_note_details_in_map(&mut self.note_details, block, snapshot);
        }
    }

    pub fn matching_notes(&self, pattern: &regex::Regex) -> impl Iterator<Item = CommandBlockId> {
        self.notes.iter().filter_map(|(&id, note)| {
            (self.known_starts.contains_key(&id) && pattern.is_match(note)).then_some(id)
        })
    }

    #[cfg(test)]
    pub fn observe_snapshot(&mut self, snapshot: &TerminalSnapshot) {
        for block in snapshot.command_blocks.iter() {
            self.known_starts.insert(block.id, block.rows.start);
            if self.notes.contains_key(&block.id) {
                update_note_details_in_map(&mut self.note_details, block, snapshot);
            }
        }
    }

    /// Update only tracked (annotated or collapsed) blocks in `O(k log N)` with zero heap churn.
    pub fn observe_tracked_snapshot(&mut self, snapshot: &TerminalSnapshot) {
        if self.notes.is_empty() && self.collapsed.is_empty() {
            return;
        }
        let blocks = &snapshot.command_blocks;
        if blocks.is_empty() {
            return;
        }
        for &id in self.notes.keys() {
            if let Ok(index) = blocks.binary_search_by_key(&id, |block| block.id) {
                let block = &blocks[index];
                self.known_starts.insert(id, block.rows.start);
                update_note_details_in_map(&mut self.note_details, block, snapshot);
            }
        }
        for &id in &self.collapsed {
            if self.notes.contains_key(&id) {
                continue;
            }
            if let Ok(index) = blocks.binary_search_by_key(&id, |block| block.id) {
                self.known_starts.insert(id, blocks[index].rows.start);
            }
        }
    }

    /// Combined per-frame fast-path: `O(1)` when no notes, folds, or selection exist.
    pub fn sync_snapshot(&mut self, snapshot: &TerminalSnapshot) {
        if self.notes.is_empty() && self.collapsed.is_empty() && self.selected.is_none() {
            return;
        }
        self.observe_tracked_snapshot(snapshot);
        self.retain(&snapshot.command_blocks);
    }

    pub fn known_start(&self, id: CommandBlockId) -> Option<usize> {
        self.known_starts.get(&id).copied()
    }

    pub fn note_details(&self, id: CommandBlockId) -> Option<&CommandNoteDetails> {
        self.note_details.get(&id)
    }

    pub fn is_collapsed(&self, id: CommandBlockId) -> bool {
        self.collapsed.contains(&id)
    }

    pub fn note_anchors(&self) -> Vec<CommandNoteAnchor> {
        let mut anchors = self
            .notes
            .iter()
            .filter_map(|(&id, note)| {
                self.known_starts
                    .get(&id)
                    .copied()
                    .map(|absolute_line| CommandNoteAnchor {
                        id,
                        absolute_line,
                        note: note.clone(),
                    })
            })
            .collect::<Vec<_>>();
        anchors.sort_unstable_by_key(|anchor| (anchor.absolute_line, anchor.id));
        anchors
    }

    pub fn note_anchor_fingerprint(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for (&id, note) in &self.notes {
            id.hash(&mut hasher);
            self.known_starts.get(&id).hash(&mut hasher);
            note.hash(&mut hasher);
        }
        hasher.finish()
    }

    pub fn note_panel_fingerprint(&self) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for (&id, note) in &self.notes {
            id.hash(&mut hasher);
            self.known_starts.get(&id).hash(&mut hasher);
            note.hash(&mut hasher);
            self.collapsed.contains(&id).hash(&mut hasher);
            self.note_details.get(&id).hash(&mut hasher);
        }
        hasher.finish()
    }

    pub fn expand_all(&mut self) -> bool {
        let changed = !self.collapsed.is_empty();
        self.collapsed.clear();
        self.collapsed_revisions.clear();
        changed
    }

    pub fn retain(&mut self, blocks: &[CommandBlock]) {
        let retained =
            |id: &CommandBlockId| blocks.binary_search_by_key(id, |block| block.id).is_ok();
        self.collapsed.retain(|id| {
            blocks
                .binary_search_by_key(id, |block| block.id)
                .ok()
                .map(|index| &blocks[index])
                .is_some_and(|block| {
                    block.complete
                        && !block.output.is_empty()
                        && self.collapsed_revisions.get(id).copied().unwrap_or(0)
                            == block.collapse_revision
                })
        });
        self.collapsed_revisions
            .retain(|id, _| self.collapsed.contains(id));
        self.known_starts
            .retain(|id, _| self.notes.contains_key(id) || self.collapsed.contains(id));
        self.note_details
            .retain(|id, _| self.notes.contains_key(id) || self.collapsed.contains(id));
        if self.selected.is_some_and(|id| !retained(&id)) {
            self.selected = None;
        }
    }

    pub fn apply(
        &mut self,
        action: CommandBlockAction,
        blocks: &[CommandBlock],
        cursor: usize,
    ) -> bool {
        let (CommandBlockAction::Select(id) | CommandBlockAction::Toggle(id)) = action;
        let Some(block) = blocks
            .binary_search_by_key(&id, |block| block.id)
            .ok()
            .map(|index| &blocks[index])
        else {
            return false;
        };
        self.selected = Some(id);
        if matches!(action, CommandBlockAction::Toggle(_)) && block.can_collapse(cursor) {
            if !self.collapsed.remove(&id) {
                self.collapsed.insert(id);
                self.collapsed_revisions.insert(id, block.collapse_revision);
            } else {
                self.collapsed_revisions.remove(&id);
            }
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::{CommandBlockAction, TerminalCommandBlockState};
    use nyaterm_terminal::TerminalScreen;

    #[test]
    fn revoked_and_reclosed_regions_discard_stale_fold_requests() {
        use nyaterm_core::terminal::input_tracker::TerminalInputState;
        use nyaterm_terminal::command_navigation::command_submission_evidence;
        let mut screen = TerminalScreen::new(80, 8);
        screen.advance(b"$ echo hi");
        let evidence =
            command_submission_evidence(&screen.snapshot(), &TerminalInputState::new(), b"\r")
                .unwrap();
        screen.note_command_submission(evidence);
        screen.advance(b"\r\nhi\r\n$ ");
        let blocks = screen.snapshot().command_blocks;
        let id = blocks[0].id;
        let mut state = TerminalCommandBlockState::default();
        assert!(state.apply(CommandBlockAction::Toggle(id), &blocks, 2));
        // Coalescing may hide the intermediate reopened frame from desktop.
        screen.advance(b"\r\nlate output\r\n$ ");
        state.retain(&screen.snapshot().command_blocks);
        assert!(!state.collapsed.contains(&id));
        assert_eq!(state.selected, Some(id));
        assert!(state.apply(
            CommandBlockAction::Toggle(id),
            &screen.snapshot().command_blocks,
            4
        ));
        state.retain(&screen.snapshot().command_blocks);
        assert!(state.collapsed.contains(&id));
    }

    #[test]
    fn notes_follow_observed_command_blocks_and_empty_text_removes_them() {
        let mut screen = TerminalScreen::new(20, 8);
        screen.advance(
            b"$ \x1b]133;B\x07run\r\n\x1b]133;C\x07output\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ ",
        );
        let snapshot = screen.snapshot();
        let id = snapshot.command_blocks[0].id;
        let mut state = TerminalCommandBlockState::default();
        state.observe_snapshot(&snapshot);
        state.set_note(id, "  release check  ");
        let pattern = regex::Regex::new("release").unwrap();
        assert_eq!(state.matching_notes(&pattern).collect::<Vec<_>>(), vec![id]);
        assert!(state.apply(CommandBlockAction::Toggle(id), &snapshot.command_blocks, 2));
        state.expand_all();
        screen.resize(6, 8);
        let resized = screen.snapshot();
        state.observe_snapshot(&resized);
        state.retain(&resized.command_blocks);
        assert_eq!(state.note(id), Some("release check"));
        assert_eq!(state.matching_notes(&pattern).next(), Some(id));
        state.set_note(id, "   ");
        assert!(state.note(id).is_none());
        state.set_note(id, "another release");
        state.retain(&[]);
        assert_eq!(state.note(id), Some("another release"));
        assert_eq!(state.matching_notes(&pattern).next(), None);
    }

    #[test]
    fn notes_remain_searchable_after_their_block_leaves_the_viewport() {
        let mut screen = TerminalScreen::new(20, 5);
        screen.advance(
            b"$ \x1b]133;B\x07old\r\n\x1b]133;C\x07old output\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ ",
        );
        let first = screen.snapshot();
        let id = first.command_blocks[0].id;
        let mut state = TerminalCommandBlockState::default();
        state.observe_snapshot(&first);
        state.set_note(id, "keep me");
        screen.advance(b"\r\n");
        screen.advance(&b"history\r\n".repeat(20));
        screen.advance(b"$ ");
        let current = screen.viewport_snapshot(0);
        state.observe_snapshot(&current);
        // Retaining the current frame must keep note anchors even when the
        // command block is no longer present in that frame.
        state.retain(&[]);
        let pattern = regex::Regex::new("keep").unwrap();
        assert_eq!(state.matching_notes(&pattern).collect::<Vec<_>>(), vec![id]);
        assert!(state.known_start(id).is_some());
    }

    #[test]
    fn note_anchors_are_sorted_by_absolute_source_line() {
        let mut screen = TerminalScreen::new(20, 8);
        screen.advance(
            b"$ \x1b]133;B\x07one\r\n\x1b]133;C\x07out\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07two\r\n\x1b]133;C\x07out\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ ",
        );
        let snapshot = screen.snapshot();
        let mut state = TerminalCommandBlockState::default();
        state.observe_snapshot(&snapshot);
        state.set_note(snapshot.command_blocks[1].id, "second");
        state.set_note(snapshot.command_blocks[0].id, "first");
        let anchors = state.note_anchors();
        assert_eq!(anchors.len(), 2);
        assert!(anchors[0].absolute_line < anchors[1].absolute_line);
        assert_eq!(anchors[0].note, "first");
    }

    #[test]
    fn expanding_late_command_snapshots_preserves_text_and_no_wrap_metadata() {
        use super::expanded_command_snapshot;
        use std::sync::Arc;
        for no_wrap in [false, true] {
            let mut screen = TerminalScreen::new(20, 8);
            screen.set_logical_line_snapshots(no_wrap);
            screen.advance(b"$ \x1b]133;B\x07run\r\n\x1b]133;C\x07one\r\ntwo\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ ");
            let snapshot = screen.snapshot();
            let id = snapshot.command_blocks[0].id;
            screen.set_collapsed_commands([id].into());
            let folded = Arc::new(screen.viewport_snapshot(0));
            assert!(folded.display_rows.as_ref().unwrap().has_folds());
            let expanded = expanded_command_snapshot(folded.clone());
            assert!(expanded.display_rows.is_none());
            assert_eq!(expanded.rows(), folded.rows());
            assert_eq!(expanded.logical_lines.is_some(), no_wrap);
            assert!(Arc::ptr_eq(
                &expanded,
                &expanded_command_snapshot(expanded.clone())
            ));
            assert!(folded.display_rows.as_ref().unwrap().has_folds());
        }
    }

    #[test]
    fn selection_is_exclusive_and_running_blocks_do_not_collapse() {
        let mut screen = TerminalScreen::new(20, 8);
        screen.advance(b"$ \x1b]133;B\x07first\r\n\x1b]133;C\x07out\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ \x1b]133;B\x07second");
        let snapshot = screen.snapshot();
        let first = snapshot.command_blocks[0].id;
        let second = snapshot.command_blocks[1].id;
        let mut state = TerminalCommandBlockState::default();
        assert!(state.apply(
            CommandBlockAction::Toggle(first),
            &snapshot.command_blocks,
            2
        ));
        assert_eq!(state.selected, Some(first));
        assert!(state.collapsed.contains(&first));
        assert!(!state.apply(
            CommandBlockAction::Toggle(second),
            &snapshot.command_blocks,
            2
        ));
        assert_eq!(state.selected, Some(second));
        assert!(!state.collapsed.contains(&second));
        assert!(state.apply(
            CommandBlockAction::Toggle(first),
            &snapshot.command_blocks,
            2
        ));
        assert!(state.collapsed.is_empty());
        state.retain(&[]);
        assert_eq!(state, TerminalCommandBlockState::default());
    }

    #[test]
    fn sync_snapshot_uses_absolute_start_preserves_preview_and_updates_panel_fingerprint() {
        let mut screen = TerminalScreen::new(40, 6);
        screen.advance(&b"prior scrollback\r\n".repeat(12));
        screen.advance(
            b"$ \x1b]133;B\x07docker ps -a\r\n\x1b]133;C\x07c1\r\nc2\r\n\x1b]133;D;0\x07\x1b]133;A\x07$ ",
        );
        let snap1 = screen.viewport_snapshot(0);
        let block = snap1.command_blocks[0].clone();
        assert!(block.rows.start >= 12);

        let mut state = TerminalCommandBlockState::default();
        // Fast-path: no notes, folds, or selection leaves known_starts untouched.
        state.sync_snapshot(&snap1);
        assert!(state.known_start(block.id).is_none());

        state.set_note(block.id, "containers");
        state.observe_block(block.id, &snap1);
        assert_eq!(state.known_start(block.id), Some(block.rows.start));
        assert!(
            state
                .note_details(block.id)
                .is_some_and(|details| details.command_preview.contains("docker ps -a")),
            "expected command preview from viewport slice, got {:?}",
            state.note_details(block.id)
        );
        let fp_expanded = state.note_panel_fingerprint();

        // Advance past viewport so the block head leaves the visible window.
        screen.advance(&b"later log line\r\n".repeat(20));
        let snap2 = screen.viewport_snapshot(0);
        state.sync_snapshot(&snap2);
        assert_eq!(
            state.known_start(block.id),
            Some(snap2.command_blocks[0].rows.start)
        );
        assert!(
            state
                .note_details(block.id)
                .is_some_and(|details| details.command_preview.contains("docker ps -a")),
            "preview must be retained after block scrolls above viewport"
        );

        state.collapsed.insert(block.id);
        assert_ne!(state.note_panel_fingerprint(), fp_expanded);
    }
}
