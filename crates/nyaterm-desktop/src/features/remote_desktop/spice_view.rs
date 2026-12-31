use crate::features::NyaTermApp;
use gpui::{Context, Div};
use nyaterm_remote_desktop_gpui::spice::{SpiceAction, SpiceToolbar, Transfer};
impl NyaTermApp {
    pub(super) fn spice_toolbar(&self, id: &str, cx: &mut Context<Self>) -> Option<Div> {
        let spice = self.remote_desktop.sessions.get(id)?.spice.as_ref()?;
        let palette = self.theme_palette();
        let index = spice
            .monitors
            .iter()
            .position(|m| Some(m.id) == spice.selected)
            .unwrap_or(0)
            + 1;
        let count = spice.monitors.len().max(1);

        let target = id.to_owned();
        let toolbar = SpiceToolbar {
            input_enabled: self.spice_input_enabled(id),
            index,
            count,
            relative: self.spice_relative_input(id),
            owned: self.spice_pointer_owned(id),
            muted: spice.muted,
            audio: spice.capabilities.audio_playback,
            can_send: self.spice_files_allowed(id) && !spice.file_picker_open,
            transfer: spice.transfer.as_ref().map(|t| Transfer {
                completed: t.completed,
                total: t.total,
                state: &t.state,
            }),
        };
        let on_action = cx.listener(
            move |this, action: &SpiceAction, window, cx| match *action {
                SpiceAction::Shortcut(shortcut) => {
                    this.send_spice_shortcut(&target, shortcut);
                    this.focus_user_started_session_surface(
                        crate::features::session::SessionStartFocusTarget::RemoteDesktop,
                        window,
                        cx,
                    );
                }
                SpiceAction::Release => {
                    this.release_spice_pointer(window);
                    cx.notify();
                }
                SpiceAction::Menu(open) => {
                    if open {
                        this.release_spice_pointer(window);
                        this.release_remote_keys(&target);
                    } else {
                        this.focus_user_started_session_surface(
                            crate::features::session::SessionStartFocusTarget::RemoteDesktop,
                            window,
                            cx,
                        );
                    }
                }
                SpiceAction::NextMonitor => this.select_next_spice_monitor(&target, cx),
                SpiceAction::Mute => this.toggle_spice_mute(&target, cx),
                SpiceAction::Send => this.prompt_spice_files(&target, cx),
                SpiceAction::Cancel => this.cancel_spice_files(&target, cx),
            },
        );
        Some(toolbar.render(id, palette, on_action))
    }
}
