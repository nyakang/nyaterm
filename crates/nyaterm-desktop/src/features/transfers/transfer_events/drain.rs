use crate::features::NyaTermApp;
use crate::models::{TransferJobEvent, TransferJobResult};
use futures::{FutureExt as _, StreamExt as _, select_biased};
use gpui::Context;
use std::collections::HashMap;
use std::time::Duration;

/// How long the event drain holds a progress batch open before entering GPUI.
///
/// A bounded UI coalescing cadence, not a display frame: it is about one frame at
/// 60Hz and rather less than one at 120 or 144Hz, and nothing here observes the
/// actual refresh rate. What it buys is the consumer-side bound that makes the UI
/// update rate independent of how many transfers are running -- the 50ms throttle
/// in `TransferProgressEventSender` is per job and cannot provide that. The value
/// is kept well under that 50ms so a lone transfer is no chunkier than before.
pub(super) const TRANSFER_UI_COALESCE_WINDOW: Duration = Duration::from_millis(16);

impl NyaTermApp {
    /// Deliver transfer job events -- start, progress, finish -- as they arrive.
    ///
    /// Started once at window open. Before this the runtime tick polled
    /// `try_recv_transfer_event`, so a progress update waited for the next tick
    /// and `runtime_quiet_tick_allowed` had to carry a `transfer` term to keep
    /// that wait short.
    ///
    /// Pin the owning window: child windows also read the app entity, so GPUI's
    /// current-window association changes as they render. Using that association
    /// would terminate the transfer event loop after the upload prompt closes.
    pub(in crate::features) fn start_transfer_event_drain(&mut self, cx: &mut Context<Self>) {
        let Some(mut rx) = self.transfer.take_transfer_event_receiver() else {
            return;
        };
        let owner_window = self.shell.main_window().map(Into::into);
        cx.spawn(async move |this, cx| {
            let Some(owner_window) = owner_window.or_else(|| {
                this.update_in(cx, |_, window, _| window.window_handle())
                    .ok()
            }) else {
                return;
            };
            while let Some(first) = rx.next().await {
                // Progress is already throttled per job at the source, but each job
                // gets its own 50ms phase and those phases stagger, so N concurrent
                // transfers wake this loop ~20N times a second. Draining only what is
                // already queued does not help: each wake finds one event and an empty
                // tail. Holding the batch open for a bounded window is what makes the
                // UI rate independent of the job count.
                let mut batch = vec![first];
                if batch
                    .iter()
                    .all(|event| matches!(event.event, TransferJobEvent::Progress(_)))
                {
                    // One deadline, taken from the first event of the batch and never
                    // extended. Re-arming it per event would let a steady stream hold
                    // the batch open indefinitely.
                    let mut deadline = cx
                        .background_executor()
                        .timer(TRANSFER_UI_COALESCE_WINDOW)
                        .fuse();
                    loop {
                        // The deadline is polled FIRST, and that ordering is the whole
                        // termination argument. `select_biased!` takes branches in
                        // written order, so with the receiver first a producer that
                        // keeps it ready would never let the deadline be polled at all,
                        // and the batch would grow without bound. Deadline-first means
                        // that once it is ready it wins the very next poll; while it is
                        // still pending it falls through to the receiver, so nothing is
                        // lost by checking it first.
                        select_biased! {
                            _ = deadline => break,
                            queued = rx.next().fuse() => {
                                let Some(event) = queued else { break };
                                // Anything that is not progress ends the batch now.
                                // `Finished` carries the directory listing, the resolved
                                // home dir, the synced cwd and editor payloads, and it
                                // drives the follow-up jobs and dialogs those open;
                                // delaying a lifecycle transition to smooth a progress
                                // bar is the wrong trade.
                                let terminal =
                                    !matches!(event.event, TransferJobEvent::Progress(_));
                                batch.push(event);
                                if terminal {
                                    break;
                                }
                            }
                        }
                    }
                }

                let mut latest = HashMap::new();
                let mut coalesced: Vec<TransferJobResult> = Vec::with_capacity(batch.len());
                for event in batch {
                    if matches!(event.event, TransferJobEvent::Progress(_)) {
                        if let Some(&index) = latest.get(&event.id) {
                            coalesced[index] = event;
                        } else {
                            latest.insert(event.id.clone(), coalesced.len());
                            coalesced.push(event);
                        }
                    } else {
                        latest.remove(&event.id);
                        coalesced.push(event);
                    }
                }
                let batch = coalesced;
                if owner_window
                    .update(cx, |_, window, cx| {
                        this.update(cx, |this, cx| {
                            // One transaction, one notify, however many events it took.
                            #[cfg(test)]
                            this.transfer.note_ui_batch(batch.len());
                            let progress_only = batch
                                .iter()
                                .all(|event| matches!(event.event, TransferJobEvent::Progress(_)));
                            let progress_ids = if progress_only {
                                batch
                                    .iter()
                                    .map(|event| event.id.clone())
                                    .collect::<Vec<_>>()
                            } else {
                                Vec::new()
                            };
                            let mut dirty = false;
                            for event in batch {
                                dirty |= this.apply_transfer_event(event, window, cx);
                            }
                            if !progress_only {
                                this.reconcile_bulk_transfer_jobs();
                            }
                            let workspaces = this.file_manager.all_workspaces().collect::<Vec<_>>();
                            if progress_only {
                                let rows = progress_ids
                                    .iter()
                                    .filter_map(|id| {
                                        this.transfer.transfer_job(id).map(|job| {
                                            (
                                                job.row_snapshot(),
                                                this.transfer.file_operation(id).cloned(),
                                            )
                                        })
                                    })
                                    .collect::<Vec<_>>();
                                if dirty {
                                    this.transfer_panel.update(cx, |panel, cx| {
                                        panel.update_queue_progress(
                                            rows.iter().map(|(row, _)| row.clone()).collect(),
                                            cx,
                                        )
                                    });
                                }
                                for workspace in workspaces {
                                    workspace.update(cx, |workspace, cx| {
                                        workspace.update_queue_progress(&rows, cx)
                                    });
                                }
                            } else if dirty {
                                // Only the transfers panel. An app-wide notify here would
                                // repaint the whole shell twenty times a second for a
                                // progress bar, which is the pump this batching exists to
                                // remove; `set_snapshot` notifies the panel and nothing
                                // else. Events that change something outside the panel
                                // still notify the app from their own handlers.
                                this.flush_transfer_panel_snapshot(cx);
                                for workspace in workspaces {
                                    workspace
                                        .update(cx, |workspace, cx| workspace.invalidate_queue(cx));
                                }
                            }
                        })
                    })
                    .and_then(|result| result)
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }
}
