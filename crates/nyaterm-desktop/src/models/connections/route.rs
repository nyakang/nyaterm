use super::{ConnectionEditorState, ConnectionKindTab};
use nyaterm_connections_gpui::network::RouteMode;

/// Only inactive choices live here. The two ID fields remain the exact payload
/// for testing and saving, including legacy pairs until the route is edited.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RouteDraft {
    inactive_proxy: Option<String>,
    inactive_jump: Option<String>,
    pending: Option<RouteMode>,
}

impl RouteDraft {
    pub(super) fn forget_inactive(&mut self) {
        self.inactive_proxy = None;
        self.inactive_jump = None;
    }

    pub(crate) fn incomplete(&self) -> bool {
        self.pending.is_some()
    }
}

impl ConnectionEditorState {
    pub(crate) fn route_mode(&self) -> RouteMode {
        self.route.pending.unwrap_or_else(|| {
            if self
                .proxy_jump_id
                .as_deref()
                .is_some_and(|id| !id.trim().is_empty())
            {
                RouteMode::Jump
            } else if self
                .proxy_id
                .as_deref()
                .is_some_and(|id| !id.trim().is_empty())
            {
                RouteMode::Proxy
            } else {
                RouteMode::Direct
            }
        })
    }

    pub(crate) fn switch_route(&mut self, mode: RouteMode) {
        if self.route_mode() == mode {
            return;
        }
        // ET uses this proxy for its separate data connection even with an SSH jump.
        if mode == RouteMode::Proxy
            || (mode == RouteMode::Jump && self.kind == ConnectionKindTab::Et)
        {
            if self.proxy_id.is_none() {
                self.proxy_id = self.route.inactive_proxy.take();
            }
        } else if self.proxy_id.is_some() {
            self.route.inactive_proxy = self.proxy_id.take();
        }
        if mode == RouteMode::Jump {
            if self.proxy_jump_id.is_none() {
                self.proxy_jump_id = self.route.inactive_jump.take();
            }
        } else if self.proxy_jump_id.is_some() {
            self.route.inactive_jump = self.proxy_jump_id.take();
        }
        self.route.pending = match mode {
            RouteMode::Proxy if self.proxy_id.is_none() => Some(mode),
            RouteMode::Jump if self.proxy_jump_id.is_none() => Some(mode),
            _ => None,
        };
        self.error = None;
    }

    pub(crate) fn choose_proxy(&mut self, value: Option<String>) {
        if self.kind != ConnectionKindTab::Et || self.route_mode() != RouteMode::Jump {
            self.switch_route(RouteMode::Proxy);
            self.route.pending = None;
        }
        self.proxy_id = value;
    }

    pub(crate) fn choose_jump(&mut self, value: Option<String>) {
        self.switch_route(RouteMode::Jump);
        if self.kind != ConnectionKindTab::Et
            && self.proxy_id.is_some()
            && self.proxy_jump_id != value
        {
            self.route.inactive_proxy = self.proxy_id.take();
        }
        self.proxy_jump_id = value;
        self.route.pending = None;
    }
}
