//! Per-connection protocol handler.
//!
//! Only two capabilities are exposed: an interactive shell and the `sftp`
//! subsystem. Exec, forwarding, agent, X11 and environment requests are refused
//! outright, and every accepted session channel is remembered so the shell task
//! can be handed the same channel object the client opened.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use portable_pty::PtySize;
use russh::server::{Auth, ChannelOpenHandle, Msg, Session};
use russh::{Channel, ChannelId, ChannelOpenFailure};
use tokio::sync::mpsc;

use super::context::SshContext;
use super::pty::{self, PtyRequest};
use tokio_util::sync::CancellationToken;

pub(super) struct SshSession {
    context: Arc<SshContext>,
    peer: String,
    scope: CancellationToken,
    authenticated: bool,
    channels: HashMap<ChannelId, Channel<Msg>>,
    pty: HashMap<ChannelId, PtyRequest>,
    /// Resize senders for live shell sessions. They share the PTY command
    /// channel with the shell task.
    resize: HashMap<ChannelId, mpsc::Sender<pty::PtyCommand>>,
    /// Channels that are already running a shell. These are per channel, not per
    /// connection: a client may keep a shell open while it also browses SFTP.
    shells: HashMap<ChannelId, CancellationToken>,
    /// Channels that are already serving the `sftp` subsystem.
    sftp: HashSet<ChannelId>,
}

impl SshSession {
    pub(super) fn new(context: Arc<SshContext>, peer: String, scope: CancellationToken) -> Self {
        Self {
            context,
            peer,
            scope,
            authenticated: false,
            channels: HashMap::new(),
            pty: HashMap::new(),
            resize: HashMap::new(),
            shells: HashMap::new(),
            sftp: HashSet::new(),
        }
    }

    /// A key is accepted when the user name matches, a keys file is configured,
    /// and the exact key data appears in it.
    fn key_allowed(&self, user: &str, key: &russh::keys::PublicKey) -> bool {
        let settings = &self.context.settings;
        if user.trim() != settings.username.trim() {
            return false;
        }
        if !settings.public_key_auth_available() {
            return false;
        }
        self.context
            .authorized_keys
            .iter()
            .any(|candidate| candidate.key_data() == key.key_data())
    }
}

impl russh::server::Handler for SshSession {
    type Error = anyhow::Error;

    async fn auth_none(&mut self, _user: &str) -> Result<Auth, Self::Error> {
        Ok(Auth::reject())
    }

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        if self.authenticated {
            return Ok(Auth::reject());
        }
        let settings = &self.context.settings;
        if user.trim() != settings.username.trim() || !settings.credentials_configured() {
            return Ok(Auth::reject());
        }
        if settings.verify_password(password) {
            self.authenticated = true;
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    async fn auth_publickey_offered(
        &mut self,
        user: &str,
        offer: russh::server::PublicKeyOffer<'_>,
    ) -> Result<Auth, Self::Error> {
        if self.authenticated || !self.key_allowed(user, offer.public_key) {
            return Ok(Auth::reject());
        }
        Ok(Auth::Accept)
    }

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: russh::server::VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        if self.authenticated || !self.key_allowed(user, key.public_key) {
            return Ok(Auth::reject());
        }
        self.authenticated = true;
        Ok(Auth::Accept)
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if !self.authenticated {
            reply
                .reject(ChannelOpenFailure::AdministrativelyProhibited)
                .await;
            return Ok(());
        }
        let id = channel.id();
        self.channels.insert(id, channel);
        reply.accept().await;
        Ok(())
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        term: &str,
        col_width: u32,
        row_height: u32,
        pix_width: u32,
        pix_height: u32,
        _modes: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if !self.authenticated || !self.context.settings.allow_shell {
            session.channel_failure(channel)?;
            return Ok(());
        }
        self.pty.insert(
            channel,
            PtyRequest {
                term: term.to_string(),
                size: PtySize {
                    rows: clamp_dimension(row_height, 24),
                    cols: clamp_dimension(col_width, 80),
                    pixel_width: pix_width.min(u32::from(u16::MAX)) as u16,
                    pixel_height: pix_height.min(u32::from(u16::MAX)) as u16,
                },
            },
        );
        session.channel_success(channel)?;
        Ok(())
    }

    async fn window_change_request(
        &mut self,
        channel: ChannelId,
        col_width: u32,
        row_height: u32,
        pix_width: u32,
        pix_height: u32,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if let Some(sender) = self.resize.get(&channel) {
            let _ = sender.try_send(pty::PtyCommand::Resize(PtySize {
                rows: clamp_dimension(row_height, 24),
                cols: clamp_dimension(col_width, 80),
                pixel_width: pix_width.min(u32::from(u16::MAX)) as u16,
                pixel_height: pix_height.min(u32::from(u16::MAX)) as u16,
            }));
        }
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if !self.authenticated
            || !self.context.settings.allow_shell
            || self.shells.contains_key(&channel)
        {
            session.channel_failure(channel)?;
            return Ok(());
        }
        // A channel we never accepted (or already consumed) has no stream.
        let Some(opened) = self.channels.remove(&channel) else {
            session.channel_failure(channel)?;
            return Ok(());
        };
        let request = self.pty.remove(&channel).unwrap_or_default();
        let (commands, command_queue) = mpsc::channel::<pty::PtyCommand>(64);
        self.resize.insert(channel, commands.clone());
        let scope = self.scope.child_token();
        self.shells.insert(channel, scope.clone());
        session.channel_success(channel)?;

        let context = Arc::clone(&self.context);
        let peer = self.peer.clone();
        let handle = session.handle();
        tokio::spawn(async move {
            pty::serve(
                context,
                peer,
                channel,
                opened,
                handle,
                request,
                commands,
                command_queue,
                scope,
            )
            .await;
        });
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        _data: &[u8],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        // Exec would run an arbitrary command without a shell or a jail.
        session.channel_failure(channel)?;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        channel: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        if name != "sftp"
            || !self.authenticated
            || !self.context.settings.allow_sftp
            || self.sftp.contains(&channel)
            || self.context.root.is_none()
        {
            session.channel_failure(channel)?;
            return Ok(());
        }
        let Some(opened) = self.channels.remove(&channel) else {
            session.channel_failure(channel)?;
            return Ok(());
        };
        self.sftp.insert(channel);
        session.channel_success(channel)?;

        let context = Arc::clone(&self.context);
        let peer = self.peer.clone();
        tokio::spawn(async move {
            let stream = opened.into_stream();
            let handler = super::sftp::SftpHandler::new(context, peer);
            russh_sftp::server::run(stream, handler).await;
        });
        Ok(())
    }

    async fn channel_eof(
        &mut self,
        channel: ChannelId,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        // The stream still has to drain what the client wrote; the shell exits on
        // its own once its input reaches end of file.
        self.pty.remove(&channel);
        Ok(())
    }

    async fn channel_close(
        &mut self,
        channel: ChannelId,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channels.remove(&channel);
        self.pty.remove(&channel);
        self.resize.remove(&channel);
        if let Some(scope) = self.shells.remove(&channel) {
            scope.cancel();
        }
        self.sftp.remove(&channel);
        Ok(())
    }
}

fn clamp_dimension(value: u32, fallback: u16) -> u16 {
    if value == 0 {
        fallback
    } else {
        value.min(u32::from(u16::MAX)) as u16
    }
}
