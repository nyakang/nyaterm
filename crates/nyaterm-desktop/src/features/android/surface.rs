use crate::features::NyaTermApp;
use crate::models::event_wake::{ANY_INTEREST, EventWake};
use futures::StreamExt as _;
use gpui::{
    AnyWindowHandle, Context, IntoElement, Render, Subscription, Task, WeakEntity, Window, div,
};
use std::sync::Arc;

pub(super) struct AndroidSurface {
    app: WeakEntity<NyaTermApp>,
    id: String,
    wake: EventWake,
    bound_attempt: Option<u64>,
    owner_window: Option<AnyWindowHandle>,
    presentation: PresentationSchedule,
    _visibility: Option<Subscription>,
    _observe: Option<Subscription>,
    _events: Task<()>,
}
impl AndroidSurface {
    pub(super) fn new(app: WeakEntity<NyaTermApp>, id: String, cx: &mut Context<Self>) -> Self {
        let observe = app.upgrade().map(|app| {
            cx.observe(&app, |surface, app, cx| {
                if app
                    .read(cx)
                    .android
                    .screens
                    .get(&surface.id)
                    .is_some_and(|screen| {
                        surface.bound_attempt != Some(screen.attempt) && screen.handle.is_some()
                    })
                {
                    surface.wake();
                }
                cx.notify();
            })
        });
        let (wake, mut rx) = EventWake::new();
        let event_wake = wake.clone();
        let event_app = app.clone();
        let event_id = id.clone();
        let events = cx.spawn(async move |this, cx| {
            loop {
                event_wake.arm(ANY_INTEREST);
                // Startup/reconnect can finish while the owner stops drawing.
                // Bind before draining so its frame credit can still be returned.
                if this
                    .update(cx, |surface, cx| surface.bind_handle(cx))
                    .is_err()
                {
                    break;
                }
                let Ok(changed) =
                    event_app.update(cx, |app, cx| app.poll_android_screen(&event_id, cx))
                else {
                    break;
                };
                let Ok(owner) = this.read_with(cx, |surface, _| surface.owner_window) else {
                    break;
                };
                if let Some(owner) = owner {
                    if !matches!(
                        owner.update(cx, |_, window, cx| {
                            this.update(cx, |surface, cx| {
                                surface.schedule_presentation(window, cx);
                                if changed {
                                    cx.notify();
                                }
                            })
                        }),
                        Ok(Ok(()))
                    ) {
                        break;
                    }
                } else if changed && this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
                if rx.next().await.is_none() {
                    break;
                }
            }
        });
        Self {
            app,
            id,
            wake,
            bound_attempt: None,
            owner_window: None,
            presentation: PresentationSchedule::default(),
            _visibility: None,
            _observe: observe,
            _events: events,
        }
    }

    pub(super) fn wake(&self) {
        self.wake.signal(ANY_INTEREST);
    }

    fn bind_handle(&mut self, cx: &mut Context<Self>) -> bool {
        let bound_attempt = self.bound_attempt;
        let wake = self.wake.clone();
        let attempt = self
            .app
            .read_with(cx, |app, _| {
                let screen = app.android.screens.get(&self.id)?;
                if bound_attempt == Some(screen.attempt) {
                    return None;
                }
                let handle = screen.handle.as_ref()?;
                handle.set_waker(Arc::new(move || {
                    wake.signal(ANY_INTEREST);
                }));
                Some(screen.attempt)
            })
            .ok()
            .flatten();
        if let Some(attempt) = attempt {
            self.bound_attempt = Some(attempt);
            true
        } else {
            false
        }
    }

    fn schedule_presentation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.owner_window != Some(window.window_handle()) || !window.is_visible() {
            self.presentation.cancel();
            return;
        }
        let attempt = self
            .app
            .read_with(cx, |app, _| {
                app.android.screens.get(&self.id).and_then(|screen| {
                    (screen.visible && screen.error.is_none() && screen.frame.is_some())
                        .then_some(screen.attempt)
                })
            })
            .ok()
            .flatten();
        let Some(attempt) = attempt else {
            self.presentation.cancel();
            return;
        };
        let Some(ticket) = self.presentation.reserve(attempt) else {
            return;
        };
        let surface = cx.weak_entity();
        // Register from the receive task, before draw. Registering from render
        // first paints the old texture and adds another frame to the ACK cycle.
        window.on_next_frame(move |window, cx| {
            let _ = surface.update(cx, |surface, cx| {
                if surface.owner_window != Some(window.window_handle())
                    || !surface.presentation.finish(ticket)
                {
                    return;
                }
                let _ = surface.app.update(cx, |app, cx| {
                    if app
                        .android
                        .screens
                        .get(&surface.id)
                        .is_none_or(|screen| screen.attempt != ticket.attempt)
                    {
                        return;
                    }
                    app.poll_android_screen(&surface.id, cx);
                    app.prepare_android_texture(&surface.id, window);
                });
                cx.notify();
            });
        });
    }
}
impl Render for AndroidSurface {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut kick = self.bind_handle(cx);
        if self.owner_window != Some(window.window_handle()) {
            self.owner_window = Some(window.window_handle());
            self.presentation.cancel();
            self._visibility = Some(cx.observe_window_visibility(
                window,
                |surface, _, window, cx| {
                    let _ = surface.app.update(cx, |app, cx| {
                        app.sync_android_visibility(window, cx);
                    });
                    if !window.is_visible() {
                        surface.presentation.cancel();
                    }
                    surface.wake();
                    cx.notify();
                },
            ));
            kick = true;
        }
        let _ = self.app.update(cx, |app, _| {
            if let Some(screen) = app.android.screens.get_mut(&self.id) {
                if screen.requested_format.is_none()
                    && let Some(handle) = &screen.handle
                {
                    let format = if window.supports_video_textures() {
                        nyaterm_android::ipc::PixelFormat::I420
                    } else {
                        nyaterm_android::ipc::PixelFormat::Bgra
                    };
                    if handle
                        .send(nyaterm_android::ipc::Control::FrameFormat { format })
                        .is_ok()
                    {
                        screen.requested_format = Some(format);
                        kick = true;
                    }
                }
            }
        });
        if kick {
            self.wake();
        }
        self.app
            .update(cx, |app, cx| {
                app.android_screen_content(self.id.clone(), cx)
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PresentationTicket {
    attempt: u64,
    serial: u64,
}

#[derive(Default)]
struct PresentationSchedule {
    serial: u64,
    pending: Option<PresentationTicket>,
}

impl PresentationSchedule {
    fn reserve(&mut self, attempt: u64) -> Option<PresentationTicket> {
        if self.pending.is_some_and(|ticket| ticket.attempt == attempt) {
            return None;
        }
        self.serial = self
            .serial
            .checked_add(1)
            .expect("presentation sequence exhausted");
        let ticket = PresentationTicket {
            attempt,
            serial: self.serial,
        };
        self.pending = Some(ticket);
        Some(ticket)
    }

    fn finish(&mut self, ticket: PresentationTicket) -> bool {
        if self.pending != Some(ticket) {
            return false;
        }
        self.pending = None;
        true
    }

    fn cancel(&mut self) {
        self.pending = None;
    }
}

#[cfg(test)]
mod scheduling_tests;

#[cfg(test)]
mod tests {
    use super::PresentationSchedule;

    #[test]
    fn wake_bursts_share_one_upload_and_old_callbacks_cannot_claim_a_reconnect() {
        let mut schedule = PresentationSchedule::default();
        let old = schedule.reserve(1).unwrap();
        for _ in 0..100 {
            assert!(schedule.reserve(1).is_none());
        }
        let current = schedule.reserve(2).unwrap();
        assert!(!schedule.finish(old));
        assert!(schedule.reserve(2).is_none());
        assert!(schedule.finish(current));
        assert!(schedule.reserve(2).is_some());
    }

    #[test]
    fn hidden_callback_cannot_consume_upload_scheduled_after_restore() {
        let mut schedule = PresentationSchedule::default();
        let hidden = schedule.reserve(1).unwrap();
        schedule.cancel();
        let restored = schedule.reserve(1).unwrap();
        assert!(!schedule.finish(hidden));
        assert!(schedule.finish(restored));
        assert!(!schedule.finish(restored));
    }
}
