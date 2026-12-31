//! Editing rules for interactive login steps. Runtime resolution and credential
//! selection stay with the caller. These edits never contain resolved secrets.
use super::{
    PostLoginCandidate, PostLoginMatchMode, PostLoginSend, PostLoginStep,
    default_post_login_step_timeout_ms,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Field {
    Timeout(usize),
    Pattern(usize, usize),
    Literal(usize, usize),
}

pub enum Edit {
    Interactive(bool),
    AddStep,
    MoveStep(usize, i8),
    RemoveStep(usize),
    ToggleOptional(usize),
    AddCandidate(usize),
    MoveCandidate(usize, usize, i8),
    RemoveCandidate(usize, usize),
    Match(usize, usize, PostLoginMatchMode),
    Send(usize, usize, PostLoginSend),
    ToggleEnter(usize, usize),
    ToggleEscapes(usize, usize),
    Text(Field, String),
}

fn new_step() -> PostLoginStep {
    PostLoginStep {
        candidates: vec![PostLoginCandidate::default()],
        timeout_ms: default_post_login_step_timeout_ms(),
        optional: false,
    }
}

fn move_item<T>(items: &mut [T], index: usize, direction: i8) -> Option<()> {
    let target = index.checked_add_signed(direction.signum() as isize)?;
    if target == index || index >= items.len() || target >= items.len() {
        return None;
    }
    items.swap(index, target);
    Some(())
}

fn remove_item<T>(items: &mut Vec<T>, index: usize) -> Option<()> {
    if items.len() <= 1 || index >= items.len() {
        return None;
    }
    items.remove(index);
    Some(())
}

impl Edit {
    pub fn changes_row_indices(&self) -> bool {
        matches!(
            self,
            Self::MoveStep(..)
                | Self::RemoveStep(..)
                | Self::MoveCandidate(..)
                | Self::RemoveCandidate(..)
        )
    }
    /// Ignore stale row indices and invalid transitions without partially editing the draft.
    pub fn apply(self, interactive: &mut bool, steps: &mut Vec<PostLoginStep>) -> bool {
        self.try_apply(interactive, steps).is_some()
    }

    fn try_apply(self, interactive: &mut bool, steps: &mut Vec<PostLoginStep>) -> Option<()> {
        match self {
            Self::Interactive(enabled) => {
                if enabled && steps.is_empty() {
                    steps.push(new_step());
                } else if *interactive == enabled {
                    return None;
                }
                *interactive = enabled;
            }
            Self::AddStep => steps.push(new_step()),
            Self::MoveStep(i, direction) => move_item(steps, i, direction)?,
            Self::RemoveStep(i) => remove_item(steps, i)?,
            Self::ToggleOptional(i) => {
                let step = steps.get_mut(i)?;
                step.optional = !step.optional;
            }
            Self::AddCandidate(i) => {
                let candidates = &mut steps.get_mut(i)?.candidates;
                if candidates
                    .iter()
                    .any(|c| c.match_mode == PostLoginMatchMode::Immediate)
                {
                    return None;
                }
                candidates.push(PostLoginCandidate::default());
            }
            Self::MoveCandidate(i, j, direction) => {
                move_item(&mut steps.get_mut(i)?.candidates, j, direction)?
            }
            Self::RemoveCandidate(i, j) => remove_item(&mut steps.get_mut(i)?.candidates, j)?,
            Self::Match(i, j, mode) => {
                let candidates = &mut steps.get_mut(i)?.candidates;
                if mode == PostLoginMatchMode::Immediate && candidates.len() > 1 {
                    return None;
                }
                let candidate = candidates.get_mut(j)?;
                if candidate.match_mode == mode {
                    return None;
                }
                candidate.match_mode = mode;
            }
            Self::Send(i, j, send) => {
                let current = &mut steps.get_mut(i)?.candidates.get_mut(j)?.send;
                if *current == send {
                    return None;
                }
                *current = send;
            }
            Self::ToggleEnter(i, j) => {
                let candidate = steps.get_mut(i)?.candidates.get_mut(j)?;
                candidate.append_enter = !candidate.append_enter;
            }
            Self::ToggleEscapes(i, j) => {
                let candidate = steps.get_mut(i)?.candidates.get_mut(j)?;
                candidate.interpret_escapes = !candidate.interpret_escapes;
            }
            Self::Text(Field::Timeout(i), text) => {
                let timeout = text.trim().parse::<u64>().ok()?;
                steps.get_mut(i)?.timeout_ms = timeout.min(86_400_000);
            }
            Self::Text(Field::Pattern(i, j), text) => {
                steps.get_mut(i)?.candidates.get_mut(j)?.pattern = text
            }
            Self::Text(Field::Literal(i, j), text) => {
                let PostLoginSend::Literal(value) =
                    &mut steps.get_mut(i)?.candidates.get_mut(j)?.send
                else {
                    return None;
                };
                *value = text;
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Edit, Field, PostLoginMatchMode, PostLoginSend};

    #[test]
    fn interactive_rules_retain_a_branch_and_isolate_immediate_steps() {
        let mut steps = Vec::new();
        let mut enabled = false;
        assert!(Edit::Interactive(true).apply(&mut enabled, &mut steps));
        assert!(enabled);
        assert_eq!(steps[0].timeout_ms, 30_000);
        assert_eq!(steps[0].candidates.len(), 1);
        for edit in [
            Edit::RemoveStep(0),
            Edit::RemoveCandidate(0, 0),
            Edit::Interactive(true),
            Edit::MoveStep(usize::MAX, -1),
            Edit::MoveCandidate(0, usize::MAX, 1),
        ] {
            assert!(!edit.apply(&mut enabled, &mut steps));
        }
        assert!(Edit::Match(0, 0, PostLoginMatchMode::Immediate).apply(&mut enabled, &mut steps));
        assert!(!Edit::AddCandidate(0).apply(&mut enabled, &mut steps));
        assert!(Edit::Match(0, 0, PostLoginMatchMode::Regex).apply(&mut enabled, &mut steps));
        assert!(Edit::AddCandidate(0).apply(&mut enabled, &mut steps));
        assert!(!Edit::Match(0, 1, PostLoginMatchMode::Immediate).apply(&mut enabled, &mut steps));
        assert!(Edit::MoveCandidate(0, 0, 1).apply(&mut enabled, &mut steps));
        assert_eq!(steps[0].candidates[1].match_mode, PostLoginMatchMode::Regex);
        assert!(Edit::Interactive(false).apply(&mut enabled, &mut steps));
        assert!(!enabled);
        assert_eq!(steps[0].candidates.len(), 2);
    }

    #[test]
    fn timeout_and_literal_changes_reject_invalid_or_stale_input() {
        let mut steps = Vec::new();
        let mut enabled = false;
        assert!(Edit::AddStep.apply(&mut enabled, &mut steps));
        let timeout = |text: &str| Edit::Text(Field::Timeout(0), text.to_owned());
        assert!(timeout(" 90000000 ").apply(&mut enabled, &mut steps));
        assert!(!timeout("").apply(&mut enabled, &mut steps));
        assert!(!timeout("-1").apply(&mut enabled, &mut steps));
        assert_eq!(steps[0].timeout_ms, 86_400_000);
        assert!(
            Edit::Send(
                0,
                0,
                PostLoginSend::Otp {
                    otp_id: "ref".into()
                }
            )
            .apply(&mut enabled, &mut steps)
        );
        assert!(!Edit::Text(Field::Literal(0, 0), "stale".into()).apply(&mut enabled, &mut steps));
        assert!(matches!(&steps[0].candidates[0].send,PostLoginSend::Otp{otp_id} if otp_id=="ref"));
    }
}
