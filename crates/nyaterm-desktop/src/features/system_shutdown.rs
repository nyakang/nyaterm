//! Session owners wake the Windows controller only on lifecycle changes.
#[cfg(windows)]
use crate::features::NyaTermApp;
#[cfg(windows)]
use gpui::AppContext as _;
#[cfg(windows)]
use nyaterm_core::WorkspaceId;
#[cfg(windows)]
use nyaterm_transport::SessionKind;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(windows)]
pub(crate) struct SessionActivityChanged(pub WorkspaceId, pub std::sync::Arc<AtomicBool>);

#[derive(Clone, Default)]
pub(in crate::features) struct ActivitySignal {
    #[cfg(windows)]
    source: Option<(
        WorkspaceId,
        futures::channel::mpsc::UnboundedSender<SessionActivityChanged>,
        std::sync::Arc<AtomicBool>,
    )>,
}

impl ActivitySignal {
    #[cfg(windows)]
    pub(in crate::features) fn for_workspace(
        workspace: WorkspaceId,
        sender: futures::channel::mpsc::UnboundedSender<SessionActivityChanged>,
    ) -> Self {
        Self {
            source: Some((
                workspace,
                sender,
                std::sync::Arc::new(AtomicBool::new(false)),
            )),
        }
    }

    pub(in crate::features) fn changed(&mut self) {
        #[cfg(windows)]
        if let Some((id, sender, pending)) = &self.source
            && pending
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        {
            let _ = sender.unbounded_send(SessionActivityChanged(*id, pending.clone()));
        }
    }
}

#[cfg(windows)]
fn terminal(kind: SessionKind) -> bool {
    match kind {
        SessionKind::LocalPty
        | SessionKind::Ssh
        | SessionKind::Mosh
        | SessionKind::Et
        | SessionKind::Telnet
        | SessionKind::RawTcp
        | SessionKind::Serial
        | SessionKind::AdbShell => true,
        SessionKind::AdbFiles
        | SessionKind::AdbScreen
        | SessionKind::Ftp
        | SessionKind::Rdp
        | SessionKind::Vnc
        | SessionKind::Spice => false,
    }
}

#[cfg(windows)]
impl NyaTermApp {
    pub(crate) fn observe_session_activity(
        &mut self,
        workspace: WorkspaceId,
        sender: futures::channel::mpsc::UnboundedSender<SessionActivityChanged>,
    ) {
        let signal = ActivitySignal::for_workspace(workspace, sender);
        self.remote_desktop.observe_activity(signal.clone());
        self.session.activity = signal;
        self.session.activity.changed();
    }

    pub(crate) fn disconnect_for_system_shutdown(
        &mut self,
        tasks: &mut Vec<gpui::Task<()>>,
        cx: &mut gpui::Context<Self>,
    ) {
        // Dispatch disconnects before waiting for any worker, native RDP host
        // or persistence job. GPUI bounds all quit observers to one deadline.
        let remote_sessions = self
            .session
            .metadata_entries()
            .filter_map(|(id, meta)| {
                let kind = meta.launch_config.session_kind();
                matches!(
                    kind,
                    SessionKind::Rdp | SessionKind::Vnc | SessionKind::Spice
                )
                .then_some((id.to_owned(), kind))
            })
            .collect::<Vec<_>>();
        let remote = self
            .remote_desktop
            .request_system_disconnect(remote_sessions);
        tasks.push(cx.background_spawn(async move { remote() }));
        if self.session.shutdown_started() {
            return;
        }
        let manager = self.session.manager_handle();
        let ids: Vec<_> = self
            .session
            .metadata_entries()
            .filter(|(_, meta)| terminal(meta.launch_config.session_kind()))
            .map(|(id, _)| id.to_owned())
            .collect();
        tasks.push(cx.background_spawn(async move {
            for id in ids {
                let _ = manager.close_detached(&id);
            }
        }));
        tasks.push(self.shutdown_blocking_jobs(cx));
    }

    pub(crate) fn has_active_system_sessions(&self) -> bool {
        // Terminal metadata is registered on successful backend handoff.
        // Remote desktops register before connecting, so use their own state.
        self.session.metadata_entries().any(|(id, meta)| {
            !meta.disconnected
                && !self.session.session_is_busy(id)
                && terminal(meta.launch_config.session_kind())
        }) || self.remote_desktop.has_connected_sessions()
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::{ActivitySignal, SessionActivityChanged, terminal};
    use futures::channel::mpsc;
    use futures::stream::StreamExt as _;
    use nyaterm_core::WorkspaceId;
    use nyaterm_transport::SessionKind;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn only_terminal_kinds_are_shutdown_protected() {
        for kind in [
            SessionKind::LocalPty,
            SessionKind::Ssh,
            SessionKind::Mosh,
            SessionKind::Et,
            SessionKind::Telnet,
            SessionKind::RawTcp,
            SessionKind::Serial,
            SessionKind::AdbShell,
        ] {
            assert!(terminal(kind));
        }
        for kind in [
            SessionKind::AdbFiles,
            SessionKind::AdbScreen,
            SessionKind::Ftp,
            SessionKind::Rdp,
            SessionKind::Vnc,
            SessionKind::Spice,
        ] {
            assert!(!terminal(kind));
        }
    }

    #[test]
    fn activity_signal_coalesces_lifecycle_wakeups() {
        let (sender, mut receiver) = mpsc::unbounded();
        let workspace = WorkspaceId::legacy();
        let pending = std::sync::Arc::new(AtomicBool::new(false));
        let mut signal = ActivitySignal {
            source: Some((workspace, sender, pending)),
        };
        signal.changed();
        signal.changed();
        let event = futures::executor::block_on(receiver.next()).expect("one wakeup");
        assert_eq!(event.0, workspace);
        assert!(receiver.try_recv().is_err());
        let SessionActivityChanged(id, _) = event;
        assert_eq!(id, workspace);
    }

    #[test]
    fn disconnected_terminal_sessions_do_not_block_shutdown() {
        crate::preload_i18n().unwrap();
        let root = crate::test_support::TestConfigDir::new("nyaterm-shutdown-activity");
        let mut cx = gpui::TestAppContext::single();
        let _cleanup = crate::test_support::TestAppCleanup::new(&cx);
        let app = crate::features::test_support::app_with_visible_local_session(
            &mut cx,
            root.path(),
            "local",
        );
        app.update(&mut cx, |app, _| {
            assert!(app.has_active_system_sessions());
            app.session.mark_session_disconnected("local");
            assert!(!app.has_active_system_sessions());
        });
    }
}
