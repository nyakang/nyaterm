//! Per-window presentation of the application's shared screen lock.

mod view;

use gpui::{
    AnyView, App, AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Styled as _, Subscription, Window, div,
};
use nyaterm_core::SecretString;
use nyaterm_store::{StoreDomain, store_request};
use nyaterm_ui::root::replacement::{self, RootReplacement};
use nyaterm_ui::{NyaDialogWindowExt as _, NyaInputEvent, NyaInputKind, NyaInputState, NyaRoot};
use rust_i18n::t;

use super::NyaTermApp;

#[derive(Clone, Copy, PartialEq, Eq)]
struct LockEpoch {
    workspace: u64,
    process: u64,
}

/// A ticket never contains a password. Entity and window lifetimes are checked
/// separately when delivering its asynchronous result.
#[derive(Clone, Copy, PartialEq, Eq)]
struct UnlockTicket {
    epoch: LockEpoch,
    request: u64,
    input: u64,
}

struct WindowLock {
    app: Entity<NyaTermApp>,
    input: Entity<NyaInputState>,
    focus: FocusHandle,
    previous_focus: Option<FocusHandle>,
    previous_title: Option<String>,
    presented_epoch: Option<LockEpoch>,
    input_revision: u64,
    request: u64,
    pending: Option<UnlockTicket>,
    status: String,
    _subscriptions: Vec<Subscription>,
}

impl WindowLock {
    fn new(app: Entity<NyaTermApp>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            NyaInputState::new(cx, "")
                .kind(NyaInputKind::Password)
                .placeholder(t!("settings.masterPassword"))
        });
        let app_subscription = cx.observe_in(&app, window, |this, _, window, cx| {
            let epoch = this.epoch(cx);
            if epoch != this.presented_epoch {
                // Dismiss without accepting. The replacement also hides exit
                // animations and rejects dialogs from later background results.
                window.close_all_nya_dialogs(cx);
                this.sync(window, cx);
                cx.notify();
            }
        });
        let mut subscriptions = vec![app_subscription];
        if let Some(controller) = app
            .read(cx)
            .desktop_controller
            .as_ref()
            .and_then(|c| c.upgrade())
        {
            subscriptions.push(cx.observe_in(&controller, window, |this, _, window, cx| {
                if this.epoch(cx) != this.presented_epoch {
                    window.close_all_nya_dialogs(cx);
                    this.sync(window, cx);
                    cx.notify();
                }
            }));
        }
        let input_subscription =
            cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                NyaInputEvent::Changed(_) => {
                    this.input_revision = this.input_revision.wrapping_add(1);
                    this.pending = None;
                    this.status.clear();
                    cx.notify();
                }
                NyaInputEvent::Submitted(_) => this.submit(window, cx),
                NyaInputEvent::Blurred(_) => {}
            });
        subscriptions.push(input_subscription);
        Self {
            app,
            input,
            focus: cx.focus_handle(),
            previous_focus: None,
            previous_title: None,
            presented_epoch: None,
            input_revision: 0,
            request: 0,
            pending: None,
            status: String::new(),
            _subscriptions: subscriptions,
        }
    }

    fn epoch(&self, cx: &App) -> Option<LockEpoch> {
        let app = self.app.read(cx);
        let process = app.desktop_controller.as_ref().and_then(|c| c.upgrade());
        let locked = app.security.screen_locked()
            || process.as_ref().is_some_and(|c| c.read(cx).screen_locked());
        locked.then(|| LockEpoch {
            workspace: app.security.screen_lock_generation(),
            process: process.map_or(0, |c| c.read(cx).screen_lock_generation()),
        })
    }

    fn clear_input(&mut self, cx: &mut Context<Self>) {
        self.pending = None;
        self.input_revision = self.input_revision.wrapping_add(1);
        self.input.update(cx, |input, cx| {
            input.discard_content(cx);
            input.set_content_silent("", cx);
            input.set_disabled(false, cx);
        });
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let epoch = self.epoch(cx);
        if epoch != self.presented_epoch {
            if epoch.is_some() && self.presented_epoch.is_none() {
                self.previous_focus = window.focused(cx);
                let title = window.window_title();
                // GPUI's Windows/X11/Wayland backends do not expose get_title.
                // Child views restore their own title when mounted again.
                self.previous_title = Some(if title.is_empty() {
                    nyaterm_core::app_identity::AppFlavor::current()
                        .display_name()
                        .to_string()
                } else {
                    title
                });
            }
            self.clear_input(cx);
            self.status.clear();
            self.presented_epoch = epoch;
            if epoch.is_some() {
                let focus = if self.app.read(cx).settings.summary().has_master_password {
                    self.input.read(cx).focus_handle()
                } else {
                    self.focus.clone()
                };
                window.focus(&focus, cx);
            } else {
                if let Some(title) = self.previous_title.take() {
                    window.set_window_title(&title);
                }
                if let Some(focus) = self
                    .previous_focus
                    .take()
                    .filter(|_| window.is_window_active())
                {
                    window.focus(&focus, cx);
                }
            }
        }
        if epoch.is_some() {
            window.set_window_title(&format!("NyaTerm — {}", t!("lockScreen.title")));
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(epoch) = self.epoch(cx) else { return };
        if self.pending.is_some() {
            return;
        }
        if !self.app.read(cx).settings.summary().has_master_password {
            self.app.update(cx, |app, cx| app.unlock_app(cx));
            return;
        }
        self.request = self.request.wrapping_add(1);
        let ticket = UnlockTicket {
            epoch,
            request: self.request,
            input: self.input_revision,
        };
        self.pending = Some(ticket);
        self.status.clear();
        let password = SecretString::from(self.input.read(cx).value(cx));
        let source = cx.weak_entity();
        let origin = window.window_handle();
        let queued = self.app.update(cx, |app, cx| {
            app.submit_store_request(
                0,
                store_request(StoreDomain::Security, move |store| {
                    store.verify_master_password(password.expose_secret())
                }),
                move |_, event, cx| {
                    // The store callback borrows the workspace. Deliver outside that
                    // borrow, and only through the original, still-live window.
                    cx.defer(move |cx| {
                        let _ = origin.update(cx, |_, window, cx| {
                            let _ = source.update(cx, |form, cx| {
                                form.finish(ticket, event.outcome.map_err(|_| ()), window, cx);
                            });
                        });
                    });
                },
                cx,
            )
        });
        if !queued {
            self.clear_input(cx);
            self.status = t!("lockScreen.unlockFailed").to_string();
        }
        cx.notify();
    }

    fn finish(
        &mut self,
        ticket: UnlockTicket,
        result: Result<bool, ()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.epoch(cx) != Some(ticket.epoch)
            || self.pending != Some(ticket)
            || self.input_revision != ticket.input
        {
            return;
        }
        self.clear_input(cx);
        match result {
            Ok(true) => self.app.update(cx, |app, cx| app.unlock_app(cx)),
            Ok(false) => self.status = t!("lockScreen.wrongPassword").to_string(),
            Err(()) => self.status = t!("lockScreen.unlockFailed").to_string(),
        }
        if !matches!(result, Ok(true)) {
            window.focus(&self.input.read(cx).focus_handle(), cx);
        }
        cx.notify();
    }
}

impl RootReplacement for WindowLock {
    fn active(&self, cx: &App) -> bool {
        self.epoch(cx).is_some()
    }
    fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync(window, cx);
    }
}

/// Construct a protected child root before its first frame.
pub(crate) fn window_root(
    view: impl Into<AnyView>,
    app: Entity<NyaTermApp>,
    window: &mut Window,
    cx: &mut Context<NyaRoot>,
) -> NyaRoot {
    let content = cx.new(|_| WindowContent {
        app: app.clone(),
        view: view.into(),
    });
    let root = nyaterm_ui::nya_root(content, window, cx);
    let guard = cx.new(|cx| WindowLock::new(app, window, cx));
    guard.update(cx, |guard, cx| guard.sync(window, cx));
    replacement::install(&root, guard, cx);
    root
}

/// Main windows acquire their workspace after the bootstrap shell is mounted.
pub(crate) fn install_main(app: Entity<NyaTermApp>, window: &mut Window, cx: &mut App) {
    // Production shells use NyaRoot; lightweight shell fixtures can be hosted
    // directly and retain the existing in-view lock presentation.
    let Some(root) = window.root::<NyaRoot>().flatten() else {
        return;
    };
    let guard = cx.new(|cx| WindowLock::new(app, window, cx));
    root.update(cx, |root, cx| replacement::install(root, guard, cx));
}

struct WindowContent {
    app: Entity<NyaTermApp>,
    view: AnyView,
}
impl Render for WindowContent {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .capture_key_down(cx.listener(|this, _, _, cx| this.activity(cx)))
            .capture_any_mouse_down(cx.listener(|this, _, _, cx| this.activity(cx)))
            .on_mouse_move(cx.listener(|this, _, _, cx| this.activity(cx)))
            .on_scroll(cx.listener(|this, _, _, cx| this.activity(cx)))
            .child(self.view.clone())
    }
}
impl WindowContent {
    fn activity(&self, cx: &mut Context<Self>) {
        self.app.update(cx, |app, _| app.mark_user_activity());
    }
}

#[cfg(test)]
mod tests;
