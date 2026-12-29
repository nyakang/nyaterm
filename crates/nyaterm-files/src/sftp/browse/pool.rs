use std::sync::Arc;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::sftp::endpoint_lane;
use crate::sftp::session::SftpSessionFactory;
use crate::sftp::{OpenSftpSession, SftpTransferControl};

/// Bounded concurrency for one file service. The channels themselves are
/// retained per endpoint by [`endpoint_lane`], which is what keeps a device that
/// allows a single SFTP session working across features.
const POOL_SIZE: usize = 2;

pub(super) struct Pool {
    permits: Arc<Semaphore>,
}

impl Default for Pool {
    fn default() -> Self {
        Self {
            permits: Arc::new(Semaphore::new(POOL_SIZE)),
        }
    }
}

pub(super) struct Lease {
    session: Option<OpenSftpSession>,
    _permit: OwnedSemaphorePermit,
}

impl Lease {
    pub(super) fn session(&self) -> &OpenSftpSession {
        self.session.as_ref().expect("leased session")
    }

    pub(super) fn recycle(mut self) {
        let Some(session) = self.session.take() else {
            return;
        };
        if session.persistent {
            // Compatibility mode owns its own channel and operation gate.
            return;
        }
        if let Some(session) = endpoint_lane::retain(session) {
            endpoint_lane::close_detached(session);
        }
    }
}

impl Pool {
    pub(super) async fn acquire(
        self: &Arc<Self>,
        factory: &SftpSessionFactory,
        control: &SftpTransferControl,
    ) -> anyhow::Result<Lease> {
        let permit = control
            .until_cancelled(self.permits.clone().acquire_owned())
            .await??;
        // `open` picks up the endpoint's retained channel when there is one, so
        // a second consumer never asks the server for another subsystem.
        let session = control.until_cancelled(factory.open()).await??;
        Ok(Lease {
            session: Some(session),
            _permit: permit,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Pool;
    use crate::sftp::endpoint_lane;
    use crate::sftp::session::SftpSessionFactory;
    use crate::sftp::{OpenSftpConnection, OpenSftpSession, SftpTransferControl};
    use russh_sftp::client::SftpSession;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn fake_session(
        key: Option<endpoint_lane::EndpointKey>,
    ) -> (OpenSftpSession, tokio::io::DuplexStream) {
        let (client, mut peer) = tokio::io::duplex(65536);
        let handshake = async {
            let size = peer.read_u32().await.unwrap();
            let mut init = vec![0; size as usize];
            peer.read_exact(&mut init).await.unwrap();
            assert_eq!(init[0], 1);
            peer.write_all(&[0, 0, 0, 5, 2, 0, 0, 0, 3]).await.unwrap();
        };
        let (session, ()) = tokio::join!(SftpSession::new(client), handshake);
        let session = OpenSftpSession {
            sftp: Arc::new(session.unwrap()),
            connection: Arc::new(Mutex::new(Some(OpenSftpConnection::Multiplex))),
            persistent: false,
            lane: key,
            lane_handle: None,
            lane_permit: None,
            keeps_connection: false,
            owner: None,
        };
        (session, peer)
    }

    /// A finished browse hands its channel to the endpoint lane, and the next
    /// consumer of that endpoint takes the same channel instead of opening one.
    #[tokio::test(start_paused = true)]
    async fn recycled_channel_is_retained_for_the_endpoint() {
        let key = endpoint_lane::EndpointKey::for_test("recycled");
        let (session, peer) = fake_session(Some(key.clone())).await;
        let sftp = Arc::clone(&session.sftp);
        endpoint_lane::retain(session);

        let mut slot = endpoint_lane::acquire(Some(&key), endpoint_lane::SlotIntent::Unique).await;
        let reused = slot.take_channel().expect("retained channel");
        assert!(Arc::ptr_eq(&reused.sftp, &sftp));
        drop(peer);
    }

    /// A retained channel expires so a device's SFTP slot is released without
    /// waiting for the owning session to end.
    #[tokio::test(start_paused = true)]
    async fn retained_channel_expires_after_its_idle_lifetime() {
        let key = endpoint_lane::EndpointKey::for_test("expiry");
        let (session, peer) = fake_session(Some(key.clone())).await;
        endpoint_lane::retain(session);
        tokio::task::yield_now().await;

        tokio::time::advance(Duration::from_secs(11)).await;
        tokio::task::yield_now().await;
        let mut slot = endpoint_lane::acquire(Some(&key), endpoint_lane::SlotIntent::Unique).await;
        assert!(slot.take_channel().is_none());
        drop(peer);
    }

    /// A channel on an SFTP-only connection is never closed while it is idle:
    /// closing it would end the connection that exists only for SFTP.
    #[tokio::test(start_paused = true)]
    async fn a_channel_of_an_sftp_only_connection_is_kept() {
        let key = endpoint_lane::EndpointKey::for_test("sftp_only");
        let (mut session, peer) = fake_session(Some(key.clone())).await;
        session.keeps_connection = true;
        let sftp = Arc::clone(&session.sftp);
        endpoint_lane::retain(session);
        tokio::task::yield_now().await;

        tokio::time::advance(Duration::from_secs(120)).await;
        tokio::task::yield_now().await;
        let mut slot = endpoint_lane::acquire(Some(&key), endpoint_lane::SlotIntent::Unique).await;
        let kept = slot.take_channel().expect("kept channel");
        assert!(Arc::ptr_eq(&kept.sftp, &sftp));
        drop(peer);
    }

    /// A channel the lane may not keep comes back to its caller, so ordinary
    /// operations still close what they opened.
    #[tokio::test]
    async fn channels_that_are_not_eligible_come_back_for_closing() {
        let (session, peer) = fake_session(None).await;
        assert!(endpoint_lane::retain(session).is_some());
        drop(peer);
    }

    /// A parked channel whose service is gone is never handed out: on a
    /// companion connection nothing else would report the loss.
    #[tokio::test(start_paused = true)]
    async fn a_channel_of_a_gone_service_is_not_handed_out() {
        let key = endpoint_lane::EndpointKey::for_test("gone_owner");
        let (mut session, peer) = fake_session(Some(key.clone())).await;
        let token = Arc::new(());
        session.keeps_connection = true;
        session.owner = Some(endpoint_lane::LaneOwner::new(7, Arc::downgrade(&token)));
        endpoint_lane::retain(session);

        drop(token);
        let mut slot = endpoint_lane::acquire(Some(&key), endpoint_lane::SlotIntent::Unique).await;
        assert!(slot.take_channel().is_none());
        drop(peer);
    }

    /// The service takes its own parked channel down when it goes away, instead
    /// of holding a connection open until something else visits the endpoint.
    #[tokio::test(start_paused = true)]
    async fn a_service_sweeps_the_channel_it_parked() {
        let key = endpoint_lane::EndpointKey::for_test("swept_owner");
        let (mut session, peer) = fake_session(Some(key.clone())).await;
        let token = Arc::new(());
        session.keeps_connection = true;
        session.owner = Some(endpoint_lane::LaneOwner::new(11, Arc::downgrade(&token)));
        endpoint_lane::retain(session);

        endpoint_lane::sweep_owner(11);
        let mut slot = endpoint_lane::acquire(Some(&key), endpoint_lane::SlotIntent::Unique).await;
        assert!(slot.take_channel().is_none());
        drop(peer);
    }

    /// A second consumer waits for the endpoint's channel instead of opening
    /// its own, and picks up that channel once the first one parks it.
    #[tokio::test(start_paused = true)]
    async fn a_busy_endpoint_waits_for_its_only_channel() {
        let key = endpoint_lane::EndpointKey::for_test("serialized");
        let (mut session, peer) = fake_session(Some(key.clone())).await;
        let sftp = Arc::clone(&session.sftp);

        let first = endpoint_lane::acquire(Some(&key), endpoint_lane::SlotIntent::Unique).await;
        session.lane_permit = first.permit();
        drop(first);

        let waiter = {
            let key = key.clone();
            tokio::spawn(async move {
                endpoint_lane::acquire(Some(&key), endpoint_lane::SlotIntent::Unique).await
            })
        };
        tokio::task::yield_now().await;
        assert!(!waiter.is_finished(), "the waiter queues for the channel");

        endpoint_lane::retain(session);
        let mut next = waiter.await.expect("waiter task");
        assert!(next.key().is_some());
        let reused = next.take_channel().expect("retained channel");
        assert!(Arc::ptr_eq(&reused.sftp, &sftp));
        drop(peer);
    }

    /// A channel held by a long operation eventually lets the next request open
    /// a channel of its own, so a transfer never blocks browsing forever.
    #[tokio::test(start_paused = true)]
    async fn a_long_hold_falls_back_to_a_private_channel() {
        let key = endpoint_lane::EndpointKey::for_test("saturated");
        let (mut session, peer) = fake_session(Some(key.clone())).await;
        let first = endpoint_lane::acquire(Some(&key), endpoint_lane::SlotIntent::Unique).await;
        session.lane_permit = first.permit();
        drop(first);

        let waiter = {
            let key = key.clone();
            tokio::spawn(async move {
                endpoint_lane::acquire(Some(&key), endpoint_lane::SlotIntent::Unique).await
            })
        };
        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_secs(3)).await;
        let mut fallback = waiter.await.expect("waiter task");
        assert!(
            fallback.key().is_none() && fallback.take_channel().is_none(),
            "the late request opens its own channel instead of the held one"
        );
        drop(peer);
    }

    /// Only a copy inside one endpoint is allowed a second channel while the
    /// first one is still in use.
    #[tokio::test]
    async fn a_parallel_request_may_open_a_second_channel() {
        let key = endpoint_lane::EndpointKey::for_test("parallel");
        let (mut session, peer) = fake_session(Some(key.clone())).await;
        let first = endpoint_lane::acquire(Some(&key), endpoint_lane::SlotIntent::Unique).await;
        session.lane_permit = first.permit();
        drop(first);

        let mut parallel =
            endpoint_lane::acquire(Some(&key), endpoint_lane::SlotIntent::Parallel).await;
        assert!(
            parallel.key().is_none() && parallel.take_channel().is_none(),
            "the parallel request opens its own channel"
        );
        drop(peer);
    }

    #[tokio::test]
    async fn cancelled_waiter_does_not_open_an_extra_channel() {
        let pool = Arc::new(Pool::default());
        let _first = pool.permits.clone().acquire_owned().await.unwrap();
        let _second = pool.permits.clone().acquire_owned().await.unwrap();
        let control = SftpTransferControl::new();
        control.cancel();
        let factory = SftpSessionFactory::new(Default::default(), None, None, None);
        assert!(pool.acquire(&factory, &control).await.is_err());
    }
}
