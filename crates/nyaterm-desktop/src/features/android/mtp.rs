use crate::features::NyaTermApp;
use crate::features::runtime_jobs::await_blocking_job;
use crate::features::session::SavedConnectionStartOptions;
use crate::models::SessionLaunchConfig;
use crate::models::session::{AndroidSessionAccess, AndroidSessionConfig};
use gpui::Context;
use nyaterm_android::mtp::{Client, Device};
use nyaterm_core::models::android::AndroidViewKind;
use nyaterm_core::plugins::native::NativeComponentId;
use nyaterm_core::{ConnectionType, SavedConnection};
use nyaterm_files::mtp::MtpFileService;
use std::sync::Arc;

#[derive(Default)]
pub(in crate::features) struct MtpFeatureState {
    pub devices: Vec<Device>,
    pub loading: bool,
    pub error: Option<String>,
    generation: u64,
    clock: Option<gpui::Task<()>>,
}
impl NyaTermApp {
    pub(in crate::features) fn discover_mtp_devices(&mut self, cx: &mut Context<Self>) {
        if self.android.mtp.loading {
            return;
        }
        let generation = super::next_generation();
        self.android.mtp.generation = generation;
        self.android.mtp.loading = true;
        self.android.mtp.error = None;
        self.ensure_native_component(
            NativeComponentId::Mtp,
            move |app| app.android.mtp.generation == generation,
            move |app, result, cx| {
                let component = match result {
                    Ok(component) => component,
                    Err(error) => {
                        app.android.mtp.loading = false;
                        app.android.mtp.error = Some(error.message);
                        cx.notify();
                        return;
                    }
                };
                let job = app
                    .blocking_jobs
                    .submit_task("mtp-discovery", move |_| Client::discover(component));
                cx.spawn(async move |this, cx| {
                    let result = await_blocking_job(job).await;
                    let _ = this.update(cx, |app, cx| {
                        if app.android.mtp.generation != generation {
                            return;
                        }
                        app.android.mtp.loading = false;
                        match result {
                            Ok(Ok(devices)) => app.android.mtp.devices = devices,
                            _ => {
                                app.android.mtp.devices.clear();
                                app.android.mtp.error =
                                    Some(nyaterm_i18n::t!("android.mtpUnavailable").into_owned());
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            },
            cx,
        );
        cx.notify();
    }
    pub(super) fn start_mtp_connection(
        &mut self,
        connection: SavedConnection,
        options: SavedConnectionStartOptions,
        cx: &mut Context<Self>,
    ) {
        if !self.session.start_request_can_start(&options) {
            return;
        }
        let ConnectionType::Adb {
            device,
            directory,
            screen,
        } = connection.config.clone()
        else {
            return;
        };
        let nyaterm_core::models::android::AndroidDeviceSelector::Mtp { ref id } = device else {
            return;
        };
        let device_id = id.clone();
        let mut options = self.prepare_session_start_options(options);
        options.android_view = Some(AndroidViewKind::Files);
        let saved = SavedConnection {
            config: ConnectionType::Adb {
                device: device.clone(),
                directory: directory.clone(),
                screen,
            },
            ..connection.clone()
        };
        options.request_id = Some(self.session.begin_saved_start_preparation(&saved, &options));
        let request = options.clone();
        self.shell.show_workspace();
        self.ensure_pending_session_status_clock(cx);
        self.ensure_native_component(
            NativeComponentId::Mtp,
            move |app| app.session.start_request_can_start(&request),
            move |app, result, cx| {
                let component = match result {
                    Ok(component) => component,
                    Err(error) => {
                        app.fail_start_preparation(&options, error.message, cx);
                        return;
                    }
                };
                let job = app.blocking_jobs.submit_task("mtp-connect", move |_| {
                    let client = Client::open(component, &device_id)?;
                    client.list(None)?;
                    Ok::<_, nyaterm_android::mtp::Error>(Arc::new(MtpFileService::new(client)))
                });
                cx.spawn(async move |this, cx| {
                    let result = await_blocking_job(job).await;
                    let _ = this.update(cx, |app, cx| {
                        if !app.session.start_request_can_start(&options) {
                            return;
                        }
                        match result {
                            Ok(Ok(service)) => {
                                let config = AndroidSessionConfig {
                                    temporary: false,
                                    name: connection.name,
                                    device_key: connection.id,
                                    device,
                                    directory: if directory.is_empty() {
                                        "/".into()
                                    } else {
                                        directory
                                    },
                                    screen,
                                    access: AndroidSessionAccess::Mtp(service),
                                    cols: 80,
                                    rows: 24,
                                };
                                app.open_android_view(config, AndroidViewKind::Files, options, cx);
                                app.ensure_mtp_clock(cx);
                            }
                            _ => app.fail_start_preparation(
                                &options,
                                nyaterm_i18n::t!("android.mtpUnavailable").into_owned(),
                                cx,
                            ),
                        }
                        cx.notify();
                    });
                })
                .detach();
            },
            cx,
        );
    }
    pub(in crate::features) fn mtp_file_service(
        &self,
        key: &str,
    ) -> anyhow::Result<Arc<MtpFileService>> {
        for session in self.session.ordered_sessions() {
            if let Some(metadata) = self.session.metadata(&session.id)
                && !metadata.disconnected
                && let SessionLaunchConfig::AdbFiles(config) = &metadata.launch_config
                && config.device_key == key
                && let AndroidSessionAccess::Mtp(service) = &config.access
                && service.is_valid()
            {
                return Ok(service.clone());
            }
        }
        anyhow::bail!(nyaterm_android::mtp::Error::Disconnected)
    }
    pub(in crate::features) fn ensure_mtp_clock(&mut self, cx: &mut Context<Self>) {
        if self.android.mtp.clock.is_some() {
            return;
        }
        self.android.mtp.clock = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(2))
                    .await;
                let job = this.update(cx, |app, _| {
                    let services: Vec<_> = app
                        .session
                        .ordered_sessions()
                        .iter()
                        .filter_map(|session| {
                            let metadata = app.session.metadata(&session.id)?;
                            if metadata.disconnected {
                                return None;
                            }
                            let SessionLaunchConfig::AdbFiles(config) = &metadata.launch_config
                            else {
                                return None;
                            };
                            let AndroidSessionAccess::Mtp(service) = &config.access else {
                                return None;
                            };
                            Some((session.id.clone(), config.generation(), service.clone()))
                        })
                        .collect();
                    if services.is_empty() {
                        app.android.mtp.clock = None;
                        return None;
                    }
                    Some(app.blocking_jobs.submit_task("mtp-health", move |_| {
                        services
                            .into_iter()
                            .map(|(id, generation, service)| {
                                let valid = service.client.probe();
                                (id, generation, valid)
                            })
                            .collect::<Vec<_>>()
                    }))
                });
                let Ok(Some(job)) = job else {
                    break;
                };
                if let Ok(results) = await_blocking_job(job).await
                    && this
                        .update(cx, |app, cx| {
                            for (id, generation, valid) in results {
                                if !valid
                                    && app
                                        .android_config_for_session(&id)
                                        .is_some_and(|config| config.generation() == generation)
                                {
                                    app.mark_session_disconnected(&id, cx);
                                }
                            }
                        })
                        .is_err()
                {
                    break;
                }
            }
        }));
    }
}
