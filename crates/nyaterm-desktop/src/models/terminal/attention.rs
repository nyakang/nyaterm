use nyaterm_core::AppSettingsSummary;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum TabIndicator {
    #[default]
    None,
    Activity,
    Bell,
}

// Owned by the session view so a tab transfer moves pending attention with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TerminalAttentionState {
    pub(crate) indicator: TabIndicator,
    pub(crate) flash: bool,
}

impl TerminalAttentionState {
    pub(crate) fn observe(
        &mut self,
        settings: &AppSettingsSummary,
        active: bool,
        visible: bool,
        output: bool,
        bell: bool,
    ) -> bool {
        let before = *self;
        if active && visible {
            *self = Self::default();
        } else if bell {
            if settings.terminal_tab_bell_enabled {
                self.indicator = TabIndicator::Bell;
            }
            self.flash |=
                !active && settings.terminal_taskbar_flash_enabled && cfg!(any(windows, test));
        } else if output
            && settings.terminal_tab_activity_enabled
            && self.indicator == TabIndicator::None
        {
            self.indicator = TabIndicator::Activity;
        }
        *self != before
    }

    pub(crate) fn reconcile(&mut self, settings: &AppSettingsSummary, active: bool, viewed: bool) {
        if viewed
            || match self.indicator {
                TabIndicator::Bell => !settings.terminal_tab_bell_enabled,
                TabIndicator::Activity => !settings.terminal_tab_activity_enabled,
                TabIndicator::None => false,
            }
        {
            self.indicator = TabIndicator::None;
        }
        self.flash &= !active && settings.terminal_taskbar_flash_enabled;
    }
}

#[cfg(test)]
mod tests {
    use super::{TabIndicator, TerminalAttentionState};
    use nyaterm_core::AppSettingsSummary;

    #[test]
    fn terminal_attention_tracks_unseen_output_and_prioritizes_bells() {
        let mut state = TerminalAttentionState::default();
        let mut settings = AppSettingsSummary::default();
        assert!(!state.observe(&settings, true, false, true, false));
        settings.terminal_tab_activity_enabled = true;
        assert!(!state.observe(&settings, true, true, true, true));
        assert!(!state.observe(&settings, true, false, false, false));
        assert!(state.observe(&settings, true, false, true, false));
        assert_eq!(state.indicator, TabIndicator::Activity);
        assert!(!state.observe(&settings, true, false, true, false));
        assert!(state.observe(&settings, true, false, true, true));
        assert!(!state.observe(&settings, true, false, true, false));
        assert_eq!(state.indicator, TabIndicator::Bell);
        assert!(!state.flash);
        state.reconcile(&settings, true, true);
        assert_eq!(state, TerminalAttentionState::default());
    }

    #[test]
    fn terminal_attention_flash_is_independent_of_sound_and_badge() {
        let mut settings = AppSettingsSummary {
            terminal_bell_enabled: false,
            ..Default::default()
        };
        let mut state = TerminalAttentionState::default();
        assert!(state.observe(&settings, false, true, true, true));
        assert!(state.flash);
        assert!(!state.observe(&settings, false, true, true, true));
        state.reconcile(&settings, true, false);
        assert!(!state.flash);
        assert_eq!(state.indicator, TabIndicator::Bell);
        settings.terminal_tab_bell_enabled = false;
        state.reconcile(&settings, true, false);
        assert!(state.observe(&settings, false, false, true, true));
        assert_eq!(state.indicator, TabIndicator::None);
        settings.terminal_taskbar_flash_enabled = false;
        state.reconcile(&settings, false, false);
        assert!(!state.flash);
    }
}
