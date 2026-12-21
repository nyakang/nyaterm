use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::sftp::session::SftpSessionFactory;
use crate::sftp::{OpenSftpSession, SftpTransferControl, close_sftp_session};

pub(super) struct Pool {
    idle: Mutex<Vec<Idle>>,
    permits: Arc<Semaphore>,
    sequence: AtomicU64,
}

struct Idle {
    id: u64,
    session: Option<OpenSftpSession>,
    runtime: tokio::runtime::Handle,
}

impl Drop for Idle {
    fn drop(&mut self) {
        if let Some(session) = self.session.take() {
            self.runtime.spawn(async move {
                let _ =
                    tokio::time::timeout(Duration::from_secs(2), close_sftp_session(session)).await;
            });
        }
    }
}

impl Default for Pool {
    fn default() -> Self {
        Self {
            idle: Mutex::new(Vec::new()),
            permits: Arc::new(Semaphore::new(2)),
            sequence: AtomicU64::new(0),
        }
    }
}

pub(super) struct Lease {
    idle: Idle,
    pool: Arc<Pool>,
    _permit: OwnedSemaphorePermit,
}

impl Lease {
    pub(super) fn session(&self) -> &OpenSftpSession {
        self.idle.session.as_ref().expect("leased session")
    }

    pub(super) fn recycle(mut self) {
        let Some(session) = self.idle.session.take() else {
            return;
        };
        if session.persistent {
            // Compatibility mode owns its own channel and operation gate.
            return;
        }
        let id = self.pool.sequence.fetch_add(1, Ordering::Relaxed);
        self.pool
            .idle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(Idle {
                id,
                session: Some(session),
                runtime: self.idle.runtime.clone(),
            });
        let pool = Arc::downgrade(&self.pool);
        self.idle.runtime.spawn(async move {
            tokio::time::sleep(Duration::from_secs(30)).await;
            if let Some(pool) = pool.upgrade() {
                let mut idle = pool.idle.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(index) = idle.iter().position(|entry| entry.id == id) {
                    idle.swap_remove(index);
                }
            }
        });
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
        let idle = self.idle.lock().unwrap_or_else(|e| e.into_inner()).pop();
        let idle = match idle {
            Some(idle) => idle,
            None => Idle {
                id: 0,
                session: Some(control.until_cancelled(factory.open()).await??),
                runtime: tokio::runtime::Handle::current(),
            },
        };
        Ok(Lease {
            idle,
            pool: self.clone(),
            _permit: permit,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Idle, Pool};
    use crate::sftp::session::SftpSessionFactory;
    use crate::sftp::{OpenSftpConnection, OpenSftpSession, SftpTransferControl};
    use russh_sftp::client::SftpSession;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test(start_paused = true)]
    async fn successful_browse_reuses_a_channel_and_idle_expiry_releases_it() {
        let (client, mut peer) = tokio::io::duplex(65536);
        let handshake = async {
            let size = peer.read_u32().await.unwrap();
            let mut init = vec![0; size as usize];
            peer.read_exact(&mut init).await.unwrap();
            assert_eq!(init[0], 1);
            peer.write_all(&[0, 0, 0, 5, 2, 0, 0, 0, 3]).await.unwrap();
        };
        let (session, ()) = tokio::join!(SftpSession::new(client), handshake);
        let sftp = Arc::new(session.unwrap());
        let pool = Arc::new(Pool::default());
        pool.idle.lock().unwrap().push(Idle {
            id: 99,
            runtime: tokio::runtime::Handle::current(),
            session: Some(OpenSftpSession {
                sftp: sftp.clone(),
                connection: Arc::new(Mutex::new(Some(OpenSftpConnection::Multiplex))),
                persistent: false,
            }),
        });
        let factory = SftpSessionFactory::new(Default::default(), None, None, None);
        let lease = pool
            .acquire(&factory, &SftpTransferControl::new())
            .await
            .unwrap();
        assert!(Arc::ptr_eq(&lease.session().sftp, &sftp));
        lease.recycle();
        assert_eq!(pool.idle.lock().unwrap().len(), 1);
        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_secs(31)).await;
        tokio::task::yield_now().await;
        assert!(pool.idle.lock().unwrap().is_empty());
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
        assert!(pool.idle.lock().unwrap().is_empty());
    }
}
