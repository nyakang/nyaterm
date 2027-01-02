//! References are portable even when their targets are excluded from sync.
//! Never choose a replacement by name or fall back to a direct route.
use crate::{ProxyConfig, SavedConnection};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MissingDependency {
    Key,
    Account,
    Otp,
    Proxy,
    Jump,
    Connection,
}

impl MissingDependency {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Key => "settings.syncMissingKey",
            Self::Account => "settings.syncMissingAccount",
            Self::Otp => "settings.syncMissingOtp",
            Self::Proxy => "settings.syncMissingProxy",
            Self::Jump => "settings.syncMissingJump",
            Self::Connection => "settings.syncMissingConnection",
        }
    }
}

pub fn missing_dependency<'a>(
    mut connection: &'a SavedConnection,
    lookup: impl Fn(&str) -> Option<&'a SavedConnection>,
    proxy: impl Fn(&str) -> Option<&'a ProxyConfig>,
    exists: impl Fn(MissingDependency, &str) -> bool,
) -> Option<MissingDependency> {
    use MissingDependency::{Account, Jump, Key, Otp, Proxy};
    let mut seen = HashSet::new();
    loop {
        if let Some(auth) = &connection.auth {
            // The editor retains alternative SSH credentials when switching
            // methods. An inactive key must not block password authentication.
            if auth.mode == "key"
                && auth
                    .key_id
                    .as_deref()
                    .is_none_or(|id| id.trim().is_empty() || !exists(Key, id))
            {
                return Some(Key);
            }
            if auth
                .saved_account_id()
                .is_some_and(|id| !exists(Account, id))
            {
                return Some(Account);
            }
            if auth
                .otp_id
                .as_deref()
                .is_some_and(|id| !id.is_empty() && !exists(Otp, id))
            {
                return Some(Otp);
            }
        }
        let network = connection.network.as_ref()?;
        if let Some(id) = network.proxy_id.as_deref().filter(|id| !id.is_empty()) {
            let Some(route) = proxy(id) else {
                return Some(Proxy);
            };
            if let Some(id) = route.password_id.as_deref().filter(|id| !id.is_empty())
                && !exists(Account, id)
            {
                return Some(Account);
            }
        }
        let id = network
            .proxy_jump_id
            .as_deref()
            .filter(|id| !id.is_empty())?;
        if !seen.insert(id) {
            return Some(Jump);
        }
        let Some(next) = lookup(id) else {
            return Some(Jump);
        };
        connection = next;
    }
}
