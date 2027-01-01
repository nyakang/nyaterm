use crate::features::NyaTermApp;
use crate::features::runtime_jobs::await_blocking_job;
use gpui::Context;
use nyaterm_store::StoreDomain;
use nyaterm_store::store_request;

impl NyaTermApp {
    pub(in crate::features) fn set_connection_editor_error(
        &mut self,
        error: String,
        cx: &mut Context<Self>,
    ) {
        self.connection_state.set_editor_error(error.clone());
        self.shell.set_status(error);
        cx.notify();
    }

    pub(in crate::features) fn refresh_connection_auth_catalog(&mut self, cx: &mut Context<Self>) {
        self.submit_store_request(
            0,
            store_request(StoreDomain::Security, |store| {
                Ok((
                    store.list_ssh_keys()?,
                    store.list_otp_entries()?,
                    store.list_passwords()?,
                    store.list_credentials()?,
                ))
            }),
            |this, event, cx| match event.outcome {
                Ok(catalog) => {
                    this.security
                        .replace_catalog(catalog.0, catalog.1, catalog.2, catalog.3);
                    cx.notify();
                }
                Err(error) => {
                    let message = format!("failed to refresh authentication catalog: {error}");
                    this.shell.set_status(message.clone());
                    this.settings.update_store_status(message, false);
                    cx.notify();
                }
            },
            cx,
        );
    }

    pub(in crate::features) fn serial_ports_in_use(&self) -> std::collections::HashSet<String> {
        self.session.serial_ports_in_use(None, None)
    }

    pub(in crate::features::connections::connection_runtime) fn first_available_serial_port(
        &self,
    ) -> String {
        let ports = self.connection_state.serial_ports();
        if ports.is_empty() {
            return String::new();
        }
        let busy = self.serial_ports_in_use();
        ports
            .iter()
            .find(|port| !busy.contains(port.port_name.trim()))
            .map(|port| port.port_name.clone())
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(in crate::features) fn serial_port_in_use(&self, port_name: &str) -> bool {
        self.serial_ports_in_use().contains(port_name.trim())
    }

    pub(in crate::features) fn request_connection_serial_ports_refresh(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let manager = self.session.manager_handle();
        self.request_connection_serial_ports_refresh_with_loader(
            move || {
                manager
                    .list_serial_ports()
                    .map_err(|error| error.to_string())
            },
            cx,
        );
    }

    pub(in crate::features) fn request_connection_serial_ports_refresh_with_loader(
        &mut self,
        loader: impl FnOnce() -> Result<Vec<nyaterm_transport::SerialPortInfo>, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if !self.connection_state.begin_serial_ports_refresh() {
            return;
        }
        let scheduler = self.blocking_jobs.clone();
        cx.spawn(async move |this, cx| {
            let task = scheduler.submit_task("connection-serial-ports", move |_| loader());
            let result = await_blocking_job(task).await.and_then(|result| result);
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(ports) => this.connection_state.replace_serial_ports(ports),
                    Err(error) => this.connection_state.fail_serial_ports_refresh(error),
                }
                this.sync_serial_dialogs(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
