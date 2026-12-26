use crate::models::ConnectionEditorSection;
use rust_i18n::t;

use std::collections::HashSet;

use gpui::{
    Context, FontWeight, IntoElement, SharedString, div,
    prelude::{
        FluentBuilder, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled,
    },
    px, rgb, rgba, svg,
};

use nyaterm_connections_gpui::forms::icon_action_button;
use nyaterm_core::truncate_preview;
use nyaterm_transport::{SshAlgorithmOption, SshAlgorithmRisk};
use nyaterm_ui::{
    NyaCheckbox, NyaInput, NyaScrollable, NyaSelect, NyaTabItem, NyaTabs, NyaTooltip,
};

use crate::features::{NyaTermApp, connections::ConnectionEditorToggle};
use crate::models::{
    ConnectionEditorCredentialOverlay, ConnectionEditorField, ConnectionEditorForwardingTab,
    ConnectionEditorSelect, ConnectionEditorSshAlgorithmTab,
};

use super::super::super::list::{
    ConnectionEditorChoice, ConnectionEditorRenderContext, connection_editor_select, editor_field,
    editor_stepper_field, editor_switch_row, forwarding_endpoint_editor_field, required,
};

use super::{ConnectionEditorSectionContext, recording::connection_editor_recording_section};

pub(super) struct SshConnectionSectionLabels {
    pub(super) otp: String,
    pub(super) proxy: String,
    pub(super) jump: String,
}

pub(super) struct SshConnectionSectionOptions {
    pub(super) auth: Vec<ConnectionEditorChoice>,
}

fn ssh_advanced_content(
    palette: crate::theme::ThemePalette,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    content: impl IntoElement,
) -> impl IntoElement {
    let title: SharedString = title.into();
    let description = description.into();
    div()
        .rounded_md()
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.bg))
        .p_3()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight(600.))
                        .text_color(rgb(palette.text))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(description),
                ),
        )
        .child(content)
}

fn ssh_algorithm_move_button(
    palette: crate::theme::ThemePalette,
    id: String,
    icon: &'static str,
    tooltip: String,
    enabled: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let mut button = div()
        .id(SharedString::from(id))
        .size(px(24.))
        .flex_none()
        .rounded_sm()
        .flex()
        .items_center()
        .justify_center()
        .child(
            svg()
                .size(px(13.))
                .path(icon)
                .text_color(rgb(palette.text_muted)),
        )
        .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx));
    if enabled {
        button = button
            .cursor_pointer()
            .hover(move |this| this.bg(rgb(palette.hover)))
            .on_click(on_click);
    } else {
        button = button.opacity(0.35);
    }
    button
}

pub(super) fn ssh_algorithm_list(
    palette: crate::theme::ThemePalette,
    tab: ConnectionEditorSshAlgorithmTab,
    options: &[SshAlgorithmOption],
    selected_values: &[String],
    cx: &mut Context<NyaTermApp>,
) -> impl IntoElement {
    let selected = selected_values.iter().cloned().collect::<HashSet<_>>();
    let option_by_id = options
        .iter()
        .map(|option| (option.id.as_str(), option.risk))
        .collect::<std::collections::HashMap<_, _>>();
    let mut rows = selected_values
        .iter()
        .map(|id| (id.clone(), option_by_id.get(id.as_str()).copied(), true))
        .collect::<Vec<_>>();
    rows.extend(
        options
            .iter()
            .filter(|option| !selected.contains(&option.id))
            .map(|option| (option.id.clone(), Some(option.risk), false)),
    );

    let list_id = format!("connection-ssh-algorithm-list-{tab:?}");
    let row_count = rows.len();
    // A max-height on the scroll wrapper also constrains its content. Give the
    // viewport a definite height and keep rows from shrinking so it can scroll.
    let mut list = div()
        .w_full()
        .h(px((row_count as f32 * 36.).min(224.)))
        .flex_none()
        .flex()
        .flex_col()
        .pr(px(10.))
        .overflow_y_scrollbar()
        .id(SharedString::from(list_id.clone()));
    for (row_index, (id, risk, enabled)) in rows.into_iter().enumerate() {
        let risk_label = match risk {
            Some(SshAlgorithmRisk::Modern) => t!("dialog.algorithmRiskModern"),
            Some(SshAlgorithmRisk::Legacy) => t!("dialog.algorithmRiskLegacy"),
            Some(SshAlgorithmRisk::Insecure) => t!("dialog.algorithmRiskInsecure"),
            None => t!("dialog.algorithmUnsupported"),
        };
        let risk_color = match risk {
            Some(SshAlgorithmRisk::Modern) => palette.text_muted,
            Some(SshAlgorithmRisk::Legacy) => palette.warning,
            Some(SshAlgorithmRisk::Insecure) | None => palette.danger,
        };
        let selected_index = selected_values.iter().position(|value| value == &id);
        let move_up_enabled = selected_index.is_some_and(|index| index > 0);
        let move_down_enabled =
            selected_index.is_some_and(|index| index + 1 < selected_values.len());
        let checkbox_id = format!("connection-ssh-algorithm-checkbox-{tab:?}-{row_index}");
        let app = cx.weak_entity();
        let checkbox_algorithm = id.clone();
        let checkbox = NyaCheckbox::new(checkbox_id)
            .checked(enabled)
            .disabled(enabled && selected_values.len() <= 1)
            .on_click(move |_, _, cx| {
                let _ = app.update(cx, |app, cx| {
                    app.set_connection_editor_ssh_algorithm_enabled(
                        tab,
                        &checkbox_algorithm,
                        !enabled,
                        cx,
                    );
                });
            });
        let move_up_id = id.clone();
        let move_down_id = id.clone();
        let algorithm_tooltip = id.clone();
        let row_selector = format!("connection-ssh-algorithm-row-{row_index}");
        list = list.child(
            div()
                .id(SharedString::from(format!("{list_id}/item-{id}")))
                .debug_selector(move || row_selector.clone())
                .h(px(36.))
                .flex_none()
                .when(row_index + 1 < row_count, |this| this.border_b_1())
                .border_color(rgb(palette.border))
                .px_2()
                .flex()
                .items_center()
                .gap_2()
                .hover(move |this| this.bg(rgb(palette.hover)))
                .child(div().flex_none().child(checkbox))
                .child(
                    div()
                        .id(SharedString::from(format!("{list_id}/label-{id}")))
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .font_family(crate::features::shell::gpui_code_font_family())
                        .text_color(rgb(if enabled {
                            palette.text
                        } else {
                            palette.text_muted
                        }))
                        .tooltip(move |window, cx| {
                            NyaTooltip::new(algorithm_tooltip.clone()).build(window, cx)
                        })
                        .child(id),
                )
                .child(
                    div()
                        .flex_none()
                        .whitespace_nowrap()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(risk_color))
                        .child(risk_label),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(ssh_algorithm_move_button(
                            palette,
                            format!("connection-ssh-algorithm-up-{tab:?}-{row_index}"),
                            "icons/chevron-up.svg",
                            t!("dialog.moveUp").to_string(),
                            move_up_enabled,
                            cx.listener(move |this, _, _, cx| {
                                this.move_connection_editor_ssh_algorithm(tab, &move_up_id, -1, cx);
                            }),
                        ))
                        .child(ssh_algorithm_move_button(
                            palette,
                            format!("connection-ssh-algorithm-down-{tab:?}-{row_index}"),
                            "icons/chevron-down.svg",
                            t!("dialog.moveDown").to_string(),
                            move_down_enabled,
                            cx.listener(move |this, _, _, cx| {
                                this.move_connection_editor_ssh_algorithm(
                                    tab,
                                    &move_down_id,
                                    1,
                                    cx,
                                );
                            }),
                        )),
                ),
        );
    }
    div()
        .w_full()
        .flex_none()
        .rounded_md()
        .border_1()
        .border_color(rgb(palette.border))
        .bg(rgb(palette.bg))
        .overflow_hidden()
        .debug_selector(|| "connection-ssh-algorithm-viewport".to_string())
        .child(list)
}

pub(super) fn connection_editor_ssh_section(
    section: ConnectionEditorSectionContext<'_>,
    labels: SshConnectionSectionLabels,
    options: SshConnectionSectionOptions,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let content = match section.editor.section {
        ConnectionEditorSection::Basic => div()
            .flex()
            .flex_col()
            .gap_3()
            .child(ssh_basic(section, cx))
            .child(ssh_authentication(section, labels.otp, options.auth, cx))
            .when(
                section.editor.kind == crate::models::ConnectionKindTab::Et,
                |panel| panel.child(super::et::settings(section, cx)),
            )
            .when(
                section.editor.kind == crate::models::ConnectionKindTab::Mosh,
                |panel| panel.child(super::mosh::settings(section, cx)),
            ),
        ConnectionEditorSection::Network => ssh_network(section, labels.proxy, labels.jump, cx),
        ConnectionEditorSection::Forwarding => ssh_forwarding(section, cx),
        ConnectionEditorSection::PostLogin => post_login_section(section, cx),
        ConnectionEditorSection::Terminal
            if section.editor.kind == crate::models::ConnectionKindTab::Et =>
        {
            super::et::terminal(section, cx)
        }
        ConnectionEditorSection::Terminal
            if section.editor.kind == crate::models::ConnectionKindTab::Mosh =>
        {
            super::mosh::terminal(section, cx)
        }
        ConnectionEditorSection::Terminal => ssh_terminal(section, cx),
        ConnectionEditorSection::Sftp => ssh_sftp(
            section,
            section.editor.kind != crate::models::ConnectionKindTab::Sftp,
            cx,
        ),
        ConnectionEditorSection::Algorithms => ssh_algorithms(section, cx),
        _ => div(),
    };
    div()
        .debug_selector(|| "connection-editor-ssh-section".to_string())
        .flex()
        .flex_col()
        .gap_3()
        .child(content)
}

fn ssh_basic(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette,
        fields,
        narrow,
        ..
    } = section;
    div().flex().flex_col().gap_3().child(
        div()
            .flex()
            .when(!narrow, |this| this.flex_wrap())
            .when(narrow, |this| this.flex_col())
            .items_end()
            .when(narrow, |this| this.items_stretch())
            .gap_3()
            .child(div().min_w(px(180.)).flex_1().child(editor_field(
                palette,
                required(t!("dialog.host")),
                ConnectionEditorField::Host,
                fields,
                cx,
            )))
            .child(
                div()
                    .when(!narrow, |this| this.w(px(132.)).flex_none())
                    .when(narrow, |this| this.w_full())
                    .child(editor_stepper_field(
                        palette,
                        required(t!("dialog.port")),
                        ConnectionEditorField::Port,
                        fields,
                        cx,
                    )),
            ),
    )
}

fn ssh_authentication(
    section: ConnectionEditorSectionContext<'_>,
    otp_label: String,
    auth_options: Vec<ConnectionEditorChoice>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette,
        editor,
        fields,
        narrow,
        ..
    } = section;
    let auth_tab_options = auth_options
        .iter()
        .filter_map(|option| option.value.as_ref().map(|value| (value, option)))
        .collect::<Vec<_>>();
    let auth_tab_values: Vec<String> = auth_tab_options
        .iter()
        .map(|(value, _)| (*value).clone())
        .collect::<Vec<_>>();
    let auth_tabs = NyaTabs::new("connection-authentication-tabs")
        .items(
            auth_tab_options
                .iter()
                .map(|(_, option)| NyaTabItem::new(option.label.clone())),
        )
        .selected_index_if_visible(
            auth_tab_options
                .iter()
                .position(|(_, option)| option.selected),
        )
        .on_select(cx.listener(move |this, index: &usize, _, cx| {
            let Some(value) = auth_tab_values.get(*index) else {
                return;
            };
            this.set_connection_editor_select_value(
                ConnectionEditorSelect::Authentication,
                Some(value.as_str()),
                cx,
            );
        }));

    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(super::authentication::login_identity(section, cx))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("dialog.authentication")),
                )
                .child(auth_tabs),
        )
        .when(editor.auth_mode == "none", |this| {
            this.child(
                div()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .bg(rgba((palette.accent << 8) | 0x18))
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(t!("dialog.noAuthenticationDescription")),
            )
        })
        .when(editor.auth_mode == "password", |this| {
            this.child(super::authentication::password_source(section, cx))
        })
        .when(editor.auth_mode == "agent", |this| {
            this.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .px_3()
                    .py_3()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(palette.border))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight(600.))
                                            .text_color(rgb(palette.text))
                                            .child(t!("dialog.sshAgentEndpoint")),
                                    )
                                    .child(
                                        div()
                                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                            .text_color(rgb(palette.text_muted))
                                            .child(t!("dialog.sshAgentAuthDesc")),
                                    ),
                            )
                            .child(
                                div()
                                    .w(px(176.))
                                    .flex_none()
                                    .h(px(fields.control_height))
                                    .child(NyaSelect::new(
                                        &fields.select(ConnectionEditorSelect::SshAgentEndpoint),
                                    )),
                            ),
                    )
                    .child(
                        NyaCheckbox::new("connection-agent-auth-restricted")
                            .label(t!("dialog.sshAgentAuthRestricted"))
                            .checked(!editor.agent_auth_policy.is_all())
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                this.set_connection_editor_agent_auth_restricted(*checked, cx);
                            })),
                    )
                    .child(div().text_xs().text_color(rgb(palette.text_muted))
                        .child(t!("dialog.sshAgentAuthPolicyDescription")))
                    .when(!editor.agent_auth_policy.is_all(), |this| {
                        let count = match &editor.agent_auth_policy {
                            nyaterm_core::models::connection::agent_auth::SshAgentAuthPolicy::Allowlist { fingerprints } => fingerprints.len(),
                            _ => 0,
                        };
                        this.child(nyaterm_ui::NyaButton::new(
                            "connection-agent-auth-identities",
                            t!("dialog.sshAgentAuthChoose", count = count.to_string()),
                        ).on_click(cx.listener(|this, _, _, cx| {
                            this.open_connection_editor_auth_identity_picker(cx);
                        })))
                    })
                    .when(
                        matches!(
                            editor.agent_endpoint,
                            nyaterm_core::SshAgentEndpoint::Environment { .. }
                        ),
                        |this| {
                            this.child(editor_field(
                                palette,
                                t!("dialog.sshAgentEnvironmentVariable"),
                                ConnectionEditorField::AgentEnvironmentVariable,
                                fields,
                                cx,
                            ))
                        },
                    )
                    .when(
                        matches!(
                            editor.agent_endpoint,
                            nyaterm_core::SshAgentEndpoint::UnixSocket { .. }
                        ),
                        |this| {
                            this.child(editor_field(
                                palette,
                                t!("dialog.sshAgentSocketPath"),
                                ConnectionEditorField::AgentUnixSocket,
                                fields,
                                cx,
                            ))
                        },
                    ),
            )
        })
        .when(
            editor.auth_mode == "key" || editor.auth_mode == "certificate",
            |this| {
                this.child(
                    div()
                        .flex()
                        .when(!narrow, |this| this.flex_wrap())
                        .when(narrow, |this| this.flex_col())
                        .items_end()
                        .when(narrow, |this| this.items_stretch())
                        .gap_2()
                        .child(
                            div()
                                .min_w(px(180.))
                                .flex_1()
                                .child(connection_editor_select(
                                    ConnectionEditorRenderContext {
                                        palette,
                                        fields,
                                        cx,
                                    },
                                    "connection-editor-key",
                                    t!("dialog.privateKey"),
                                    ConnectionEditorSelect::SshKey,
                                )),
                        )
                        .child(
                            nyaterm_ui::NyaButton::new(
                                "connection-editor-manage-keys",
                                t!("dialog.manageKeys"),
                            )
                            .form_control()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_connection_editor_credential_overlay(
                                    Some(ConnectionEditorCredentialOverlay::Keys),
                                    cx,
                                );
                            })),
                        ),
                )
            },
        )
        .child(ssh_advanced_content(
            palette,
            t!("dialog.twoFactorAuth"),
            truncate_preview(&otp_label, 36),
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(connection_editor_select(
                    ConnectionEditorRenderContext {
                        palette,
                        fields,
                        cx,
                    },
                    "connection-editor-otp",
                    t!("dialog.selectOtp"),
                    ConnectionEditorSelect::Otp,
                ))
                .child(editor_switch_row(
                    palette,
                    "connection-editor-otp-auto-fill",
                    t!("dialog.autoFillOtp"),
                    editor.auto_fill_otp,
                    cx.listener(|this, _, _, cx| {
                        this.toggle_connection_editor_flag(ConnectionEditorToggle::AutoFillOtp, cx);
                    }),
                )),
        ))
}

fn ssh_network(
    section: ConnectionEditorSectionContext<'_>,
    proxy_label: String,
    jump_label: String,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette,
        fields,
        narrow,
        ..
    } = section;
    div().flex().flex_col().gap_3().child(ssh_advanced_content(
        palette,
        t!("panel.network"),
        format!(
            "{} · {}",
            truncate_preview(&proxy_label, 28),
            truncate_preview(&jump_label, 28)
        ),
        div()
            .flex()
            .when(!narrow, |this| this.flex_wrap())
            .when(narrow, |this| this.flex_col())
            .gap_3()
            .child(
                div()
                    .min_w(px(180.))
                    .flex_1()
                    .child(connection_editor_select(
                        ConnectionEditorRenderContext {
                            palette,
                            fields,
                            cx,
                        },
                        "connection-editor-proxy",
                        t!("dialog.proxySelect"),
                        ConnectionEditorSelect::Proxy,
                    )),
            )
            .child(
                div()
                    .min_w(px(180.))
                    .flex_1()
                    .child(connection_editor_select(
                        ConnectionEditorRenderContext {
                            palette,
                            fields,
                            cx,
                        },
                        "connection-editor-jump",
                        t!("dialog.selectProxyJump"),
                        ConnectionEditorSelect::ProxyJump,
                    )),
            ),
    ))
}

fn ssh_forwarding(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette,
        editor,
        fields,
        ..
    } = section;
    div().flex().flex_col().gap_3()
.child(NyaTabs::new("connection-forwarding-tabs")
        .items([NyaTabItem::new(t!("dialog.sshAgentForwardingTab")), NyaTabItem::new(t!("dialog.x11Forwarding"))])
        .selected_index(usize::from(editor.forwarding_tab == ConnectionEditorForwardingTab::X11))
        .on_select(cx.listener(|this, index, _, cx| {
           this.set_connection_editor_forwarding_tab(*index == 1, cx);
        })))
.when(
                        editor.forwarding_tab != ConnectionEditorForwardingTab::X11,
                        |this| {
                            let endpoints = &editor
                                .agent_forwarding_config
                                .sources
                                .external_agent_endpoints;
                            let endpoint_rows = div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .children(endpoints.iter().enumerate().map(|(index, endpoint)| {
                                    let remove = cx.listener(move |this, _, _, cx| {
                                        this.remove_connection_editor_agent_endpoint(index, cx);
                                    });
                                    let move_up = cx.listener(move |this, _, _, cx| {
                                        this.move_connection_editor_agent_endpoint(index, -1, cx);
                                    });
                                    let move_down = cx.listener(move |this, _, _, cx| {
                                        this.move_connection_editor_agent_endpoint(index, 1, cx);
                                    });
                                    let select_endpoint = cx.listener(move |this, _, _, cx| {
                                        this.select_connection_editor_agent_endpoint(index, cx);
                                    });
                                    div()
                                        .id(SharedString::from(format!(
                                            "connection-agent-endpoint-{index}"
                                        )))
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .border_1()
                                        .border_color(rgb(palette.border))
                                        .rounded_md()
                                        .p_2()
                                        .on_click(select_endpoint)
                                        .child(
                                            div()
                                                .items_center()
                                                .flex()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .flex_1()
                                                        .h(px(fields.control_height))
                                                        .child(NyaSelect::new(
                                                            &fields.forwarding_endpoint_select(index),
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .flex_none()
                                                        .flex()
                                                        .items_center()
                                                        .gap_1()
                                                        .child(
                                                            div()
                                                                .id(format!(
                                                                    "connection-agent-up-{index}"
                                                                ))
                                                                .px_2()
                                                                .py_1()
                                                                .text_xs()
                                                                .cursor_pointer()
                                                                .child("↑")
                                                                .on_click(move_up),
                                                        )
                                                        .child(
                                                            div()
                                                                .id(format!(
                                                                    "connection-agent-down-{index}"
                                                                ))
                                                                .px_2()
                                                                .py_1()
                                                                .text_xs()
                                                                .cursor_pointer()
                                                                .child("↓")
                                                                .on_click(move_down),
                                                        )
                                                        .child(
                                                            div()
                                                                .id(format!(
                                                                    "connection-agent-remove-{index}"
                                                                ))
                                                                .px_2()
                                                                .py_1()
                                                                .text_xs()
                                                                .cursor_pointer()
                                                                .child("×")
                                                                .on_click(remove),
                                                        ),
                                                ),
                                        )
                                        .when(
                                            matches!(
                                                endpoint,
                                                nyaterm_core::SshAgentEndpoint::Environment { .. }
                                            ),
                                            |this| {
                                                this.child(forwarding_endpoint_editor_field(
                                                    palette,
                                                    t!("dialog.sshAgentEnvironmentVariable"),
                                                    index,
                                                    ConnectionEditorField::AgentForwardingEnvironmentVariable,
                                                    fields,
                                                    cx,
                                                ))
                                            },
                                        )
                                        .when(
                                            matches!(
                                                endpoint,
                                                nyaterm_core::SshAgentEndpoint::UnixSocket { .. }
                                            ),
                                            |this| {
                                                this.child(forwarding_endpoint_editor_field(
                                                    palette,
                                                    t!("dialog.sshAgentSocketPath"),
                                                    index,
                                                    ConnectionEditorField::AgentForwardingSocketPath,
                                                    fields,
                                                    cx,
                                                ))
                                            },
                                        )
                                }));
                            let add_endpoint = cx.listener(|this, _, _, cx| {
                                this.add_connection_editor_agent_endpoint(cx);
                            });
                            let allowlist_fingerprints = match &editor.agent_forwarding_config.policy {
                                nyaterm_core::SshAgentForwardingPolicy::Allowlist { fingerprints } => {
                                    fingerprints.clone()
                                }
                                nyaterm_core::SshAgentForwardingPolicy::All => Vec::new(),
                            };
                            let allowlist_mode = matches!(
                                editor.agent_forwarding_config.policy,
                                nyaterm_core::SshAgentForwardingPolicy::Allowlist { .. }
                            );
                            let external_agent = editor.agent_forwarding_config.sources.external_agent;
                            let stored_keys = editor.agent_forwarding_config.sources.stored_keys;
                            let allowlist_count = allowlist_fingerprints.len();
                            let can_choose_identity = external_agent || stored_keys;
                            let mut choose_identity = div()
                                .id("connection-agent-choose-identity")
                                .h(px(32.))
                                .px_3()
                                .rounded_sm()
                                .border_1()
                                .border_color(rgb(palette.border))
                                .bg(rgb(palette.input))
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_xs()
                                .font_weight(FontWeight(600.))
                                .text_color(rgb(palette.text))
                                .child(
                                    svg()
                                        .size(px(14.))
                                        .path("icons/settings.svg")
                                        .text_color(rgb(palette.text_muted)),
                                )
                                .child(t!("dialog.sshAgentManageAllowlist"));
                            if can_choose_identity {
                                choose_identity = choose_identity
                                    .cursor_pointer()
                                    .hover(|this| this.bg(rgb(palette.hover)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_connection_editor_agent_identity_picker_open(true, cx);
                                        this.refresh_connection_editor_agent_preview(cx);
                                    }));
                            } else {
                                choose_identity = choose_identity.opacity(0.5);
                            }
                            this.child(
                                div()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(palette.border))
                                    .bg(rgb(palette.bg))
                                    .p_3()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex()
                                            .items_start()
                                            .justify_between()
                                            .gap_3()
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_1()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .font_weight(FontWeight(600.))
                                                            .text_color(rgb(palette.text))
                                                            .child(t!("dialog.sshAgentForwarding")),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(rgb(palette.text_muted))
                                                            .child(t!("dialog.sshAgentForwardingDescription")),
                                                    ),
                                            )
                                            .child(crate::features::pages::settings::settings_switch(
                                                palette,
                                                "connection-agent-forwarding-switch",
                                                editor.agent_forwarding_config.enabled,
                                                cx.listener(|this, _, _, cx| {
                                                    this.toggle_connection_editor_flag(
                                                        ConnectionEditorToggle::AgentForwarding,
                                                        cx,
                                                    );
                                                }),
                                            )),
                                    )
                                    .when(editor.agent_forwarding_config.enabled, |this| {
                                        this.child(
                                            div()
                                                .border_t_1()
                                            .border_color(rgb(palette.border))
                                            .pt_3()
                                            .flex()
                                            .flex_col()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight(600.))
                                                    .text_color(rgb(palette.text))
                                                    .child(t!("dialog.sshAgentForwardingSources")),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap_3()
                                                    .child(
                                                        div()
                                                            .min_w_0()
                                                            .text_xs()
                                                            .text_color(rgb(palette.text))
                                                            .child(format!(
                                                                "{} ({})",
                                                                t!("dialog.sshAgentExternalSource"),
                                                                t!("dialog.sshAgentEndpointList"),
                                                            )),
                                                    )
                                                    .child(crate::features::pages::settings::settings_switch(
                                                        palette,
                                                        "connection-agent-external-switch",
                                                        external_agent,
                                                        cx.listener(|this, _, _, cx| {
                                                            this.toggle_connection_editor_flag(
                                                                ConnectionEditorToggle::AgentExternal,
                                                                cx,
                                                            );
                                                        }),
                                                    )),
                                            )
                                            .when(external_agent, |this| {
                                                this.child(
                                                    div()
                                                        .rounded_sm()
                                                        .border_1()
                                                        .border_color(rgb(palette.border))
                                                        .bg(rgb(palette.surface))
                                                        .p_2()
                                                        .flex()
                                                        .flex_col()
                                                        .gap_2()
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .items_start()
                                                                .justify_between()
                                                                .gap_2()
                                                                .child(
                                                                    div()
                                                                        .min_w_0()
                                                                        .flex_1()
                                                                        .text_xs()
                                                                        .text_color(rgb(palette.text_muted))
                                                                        .child(t!("dialog.sshAgentEndpointListDescription")),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .id("connection-agent-add-endpoint")
                                                                        .px_2()
                                                                        .py_1()
                                                                        .rounded_sm()
                                                                        .border_1()
                                                                        .border_color(rgb(palette.border))
                                                                        .text_xs()
                                                                        .text_color(rgb(palette.text))
                                                                        .cursor_pointer()
                                                                        .hover(|this| this.bg(rgb(palette.hover)))
                                                                        .child(t!("dialog.sshAgentAddEndpoint"))
                                                                        .on_click(add_endpoint),
                                                                ),
                                                        )
                                                        .when(endpoints.is_empty(), |this| {
                                                            this.child(
                                                                div()
                                                                    .rounded_sm()
                                                                    .border_1()
                                                                    .border_color(rgb(palette.border))
                                                                    .px_2()
                                                                    .py_2()
                                                                    .text_xs()
                                                                    .text_color(rgb(palette.text_muted))
                                                                    .child(t!("dialog.sshAgentEndpointListEmpty")),
                                                            )
                                                        })
                                                        .child(endpoint_rows),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap_3()
                                                    .child(
                                                        div()
                                                            .min_w_0()
                                                            .text_xs()
                                                            .text_color(rgb(palette.text))
                                                            .child(t!("dialog.sshAgentStoredKeysSource"))
                                                            .child(div().text_xs().text_color(rgb(palette.text_muted)).child(t!("sshAuth.securityKeyForwardingHelp"))),
                                                    )
                                                    .child(crate::features::pages::settings::settings_switch(
                                                        palette,
                                                        "connection-agent-stored-keys-switch",
                                                        stored_keys,
                                                        cx.listener(|this, _, _, cx| {
                                                            this.toggle_connection_editor_flag(
                                                                ConnectionEditorToggle::AgentStoredKeys,
                                                                cx,
                                                            );
                                                        }),
                                                    )),
                                            ),
                                        )
                                    .child(
                                        div()
                                            .border_t_1()
                                            .border_color(rgb(palette.border))
                                            .pt_3()
                                            .flex()
                                            .flex_col()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight(600.))
                                                    .text_color(rgb(palette.text))
                                                    .child(t!("dialog.sshAgentForwardingPolicy")),
                                            )
                                            .child(
                                                div()
                                                    .w(px(190.))
                                                    .child(connection_editor_select(
                                                        ConnectionEditorRenderContext { palette, fields, cx },
                                                        "connection-editor-ssh-agent-policy",
                                                        "",
                                                        ConnectionEditorSelect::SshAgentForwardingPolicy,
                                                    )),
                                            )
                                            .when(allowlist_mode, |this| {
                                                this.child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap_2()
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(if allowlist_count == 0 {
                                                                    rgb(palette.warning)
                                                                } else {
                                                                    rgb(palette.text_muted)
                                                                })
                                                                .child(if allowlist_count == 0 {
                                                                    t!("dialog.sshAgentAllowlistEmpty")
                                                                        .to_string()
                                                                } else {
                                                                    format!(
                                                                        "{} {}",
                                                                        allowlist_count,
                                                                        t!("dialog.sshAgentAllowlistCount"),
                                                                    )
                                                                }),
                                                        )
                                                        .child(choose_identity),
                                                )
                                            })
                                    )
                                })
                                    .child(
                                        div()
                                            .border_t_1()
                                            .border_color(rgb(palette.border))
                                            .pt_3()
                                            .text_xs()
                                            .text_color(rgb(palette.warning))
                                            .child(t!("dialog.sshAgentForwardingWarning")),
                                    ),
                            )
                        },
                    )
.when(
                        editor.forwarding_tab == ConnectionEditorForwardingTab::X11,
                        |this| {
                            this.child(ssh_advanced_content(
                                palette,
                                t!("dialog.x11Forwarding"),
                                t!("dialog.x11ForwardingDesc"),
                                editor_switch_row(
                                    palette,
                                    "connection-editor-x11-forwarding",
                                    t!("dialog.enabled"),
                                    editor.x11_forwarding,
                                    cx.listener(|this, _, _, cx| {
                                        this.toggle_connection_editor_flag(
                                            ConnectionEditorToggle::X11,
                                            cx,
                                        );
                                    }),
                                ),
                            ))
                        },
                    )
}

pub(super) fn post_login_section(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette,
        editor,
        fields,
        ..
    } = section;
    let mut content = div().flex().flex_col().gap_2().child(editor_switch_row(
        palette,
        "connection-editor-post-login",
        t!("dialog.enabled"),
        editor.post_login_enabled,
        cx.listener(|this, _, _, cx| {
            this.toggle_connection_editor_flag(ConnectionEditorToggle::PostLogin, cx);
        }),
    ));
    if editor.post_login_enabled {
        content = content
            .child(
                div()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(palette.border))
                    .bg(rgb(palette.surface))
                    .px_3()
                    .py_2()
                    .child(editor_switch_row(
                        palette,
                        "connection-editor-post-login-interactive",
                        t!("dialog.postLoginInteractive"),
                        editor.post_login_interactive_enabled,
                        cx.listener(|this, _, _, cx| {
                            this.toggle_connection_editor_flag(
                                ConnectionEditorToggle::PostLoginInteractive,
                                cx,
                            );
                        }),
                    )),
            )
            .when(!editor.post_login_interactive_enabled, |this| {
                this.child(editor_field(
                    palette,
                    t!("dialog.postLoginCommandContent"),
                    ConnectionEditorField::PostLoginCommand,
                    fields,
                    cx,
                ))
                .child(editor_switch_row(
                    palette,
                    "connection-editor-post-login-escapes",
                    t!("dialog.interpretEscapes"),
                    editor.post_login_interpret_escapes,
                    cx.listener(|this, _, _, cx| {
                        this.toggle_connection_editor_flag(
                            ConnectionEditorToggle::PostLoginInterpretEscapes,
                            cx,
                        );
                    }),
                ))
                .child(editor_stepper_field(
                    palette,
                    t!("dialog.postLoginDelay"),
                    ConnectionEditorField::PostLoginDelay,
                    fields,
                    cx,
                ))
            })
            .when(editor.post_login_interactive_enabled, |this| {
                let mut rules = div().flex().flex_col().gap_3();
                for (step_index, step) in editor.post_login_steps.iter().enumerate() {
                    let remove_step = cx.listener(move |this, _, _, cx| {
                        this.remove_connection_editor_post_login_step(step_index, cx);
                    });
                    let optional = cx.listener(move |this, _, _, cx| {
                        this.toggle_connection_editor_post_login_optional(step_index, cx);
                    });
                    let mut candidates = div().flex().flex_col().gap_2();
                    for (candidate_index, candidate) in step.candidates.iter().enumerate() {
                        let pattern_key = format!(
                            "post-login-step-{step_index}-candidate-{candidate_index}-pattern"
                        );
                        let send_key = format!(
                            "post-login-step-{step_index}-candidate-{candidate_index}-send"
                        );
                        let credential_key = format!(
                            "post-login-step-{step_index}-candidate-{candidate_index}-credential"
                        );
                        let pattern = fields.post_login_field(&pattern_key);
                        let send = fields.post_login_field(&send_key);
                        let remove_candidate = cx.listener(move |this, _, _, cx| {
                            this.remove_connection_editor_post_login_candidate(
                                step_index,
                                candidate_index,
                                cx,
                            );
                        });
                        let mode = candidate.match_mode;
                        let set_mode = |mode| {
                            cx.listener(move |this, _, _, cx| {
                                this.set_connection_editor_post_login_candidate_mode(
                                    step_index,
                                    candidate_index,
                                    mode,
                                    cx,
                                );
                            })
                        };
                        let send_kind = match candidate.send {
                            nyaterm_core::PostLoginSend::Literal(_) => "literal",
                            nyaterm_core::PostLoginSend::Password { .. } => "password",
                            nyaterm_core::PostLoginSend::Otp { .. } => "otp",
                        };
                        let set_send_kind = |kind: &'static str| {
                            cx.listener(move |this, _, _, cx| {
                                this.set_connection_editor_post_login_send_kind(
                                    step_index,
                                    candidate_index,
                                    kind,
                                    cx,
                                );
                            })
                        };
                        let append_enter = cx.listener(move |this, _, _, cx| {
                            this.toggle_connection_editor_post_login_append_enter(
                                step_index,
                                candidate_index,
                                cx,
                            );
                        });
                        let mut row = div()
                            .rounded_sm()
                            .border_1()
                            .border_color(rgb(palette.border))
                            .bg(rgb(palette.bg))
                            .p_3()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().text_xs().text_color(rgb(palette.text_muted)).child(format!(
                                        "{} {}",
                                        t!("dialog.postLoginCandidate"),
                                        candidate_index + 1
                                    )))
                                    .child(div().flex_1())
                                    .child(icon_action_button(
                                        palette,
                                        format!("post-login-remove-candidate-{step_index}-{candidate_index}"),
                                        "×",
                                        t!("dialog.postLoginRemoveCandidate").to_string(),
                                        remove_candidate,
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().w(px(72.)).text_xs().text_color(rgb(palette.text_muted)).child(t!("dialog.postLoginMatch")))
                                    .child(mode_button(
                                        palette,
                                        format!("post-login-mode-{step_index}-{candidate_index}-text"),
                                        t!("dialog.postLoginText").to_string(),
                                        mode == nyaterm_core::PostLoginMatchMode::Text,
                                        set_mode(nyaterm_core::PostLoginMatchMode::Text),
                                    ))
                                    .child(mode_button(
                                        palette,
                                        format!("post-login-mode-{step_index}-{candidate_index}-regex"),
                                        t!("dialog.postLoginRegex").to_string(),
                                        mode == nyaterm_core::PostLoginMatchMode::Regex,
                                        set_mode(nyaterm_core::PostLoginMatchMode::Regex),
                                    ))
                                    .child(mode_button(
                                        palette,
                                        format!("post-login-mode-{step_index}-{candidate_index}-immediate"),
                                        t!("dialog.postLoginImmediate").to_string(),
                                        mode == nyaterm_core::PostLoginMatchMode::Immediate,
                                        set_mode(nyaterm_core::PostLoginMatchMode::Immediate),
                                    )),
                            );
                        if mode != nyaterm_core::PostLoginMatchMode::Immediate {
                            row = row.child(dynamic_post_login_input(
                                palette,
                                t!("dialog.postLoginPattern").to_string(),
                                pattern,
                            ));
                        }
                        row = row.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().w(px(72.)).text_xs().text_color(rgb(palette.text_muted)).child(t!("dialog.postLoginSend")))
                                .child(mode_button(
                                    palette,
                                    format!("post-login-send-{step_index}-{candidate_index}-text"),
                                    t!("dialog.postLoginText").to_string(),
                                    send_kind == "literal",
                                    set_send_kind("literal"),
                                ))
                                .child(mode_button(
                                    palette,
                                    format!("post-login-send-{step_index}-{candidate_index}-password"),
                                    t!("dialog.postLoginPassword").to_string(),
                                    send_kind == "password",
                                    set_send_kind("password"),
                                ))
                                .child(mode_button(
                                    palette,
                                    format!("post-login-send-{step_index}-{candidate_index}-otp"),
                                    t!("dialog.postLoginOtp").to_string(),
                                    send_kind == "otp",
                                    set_send_kind("otp"),
                                )),
                        );
                        if send_kind == "literal" {
                            row = row.child(dynamic_post_login_input(
                                palette,
                                t!("dialog.postLoginValue").to_string(),
                                send,
                            ));
                        } else if let Some(select) = fields.post_login_select(&credential_key) {
                            row = row.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().w(px(72.)).text_xs().text_color(rgb(palette.text_muted)).child(t!("dialog.postLoginValue")))
                                    .child(div().h(px(fields.control_height)).min_w_0().flex_1().child(NyaSelect::new(&select))),
                            );
                        } else {
                            row = row.child(
                                div()
                                    .pl(px(74.))
                                    .text_xs()
                                    .text_color(rgb(palette.text_muted))
                                    .child(t!("dialog.postLoginCredentialHint")),
                            );
                        }
                        row = row.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(div().pl(px(74.)).text_xs().text_color(rgb(palette.text_muted)).child(t!("dialog.postLoginAppendEnter")))
                                .child(crate::features::pages::settings::settings_switch(
                                    palette,
                                    format!("post-login-append-enter-{step_index}-{candidate_index}"),
                                    candidate.append_enter,
                                    append_enter,
                                )),
                        );
                        candidates = candidates.child(row);
                    }
                    let add_candidate = cx.listener(move |this, _, _, cx| {
                        this.add_connection_editor_post_login_candidate(step_index, cx);
                    });
                    let timeout_key = format!("post-login-step-{step_index}-timeout");
                    rules = rules.child(
                        div()
                            .rounded_lg()
                            .border_1()
                            .border_color(rgb(palette.border))
                            .bg(rgb(palette.surface))
                            .p_3()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .size(px(26.))
                                            .rounded_md()
                                            .bg(rgb(palette.accent))
                                            .text_color(rgb(palette.bg))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_xs()
                                            .font_weight(FontWeight(600.))
                                            .child((step_index + 1).to_string()),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(div().font_weight(FontWeight(600.)).text_color(rgb(palette.text)).child(format!(
                                                "{} {}",
                                                t!("dialog.postLoginStep"),
                                                step_index + 1
                                            )))
                                            .child(div().text_size(nyaterm_ui::typography::UI_MICRO_REMS).text_color(rgb(palette.text_muted)).child(t!("dialog.postLoginStepHint"))),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .id(format!("post-login-optional-label-{step_index}"))
                                                    .text_xs()
                                                    .text_color(rgb(palette.text_muted))
                                                    .child(t!("dialog.postLoginOptional"))
                                                    .tooltip(|window, cx| {
                                                        NyaTooltip::new(
                                                            t!("dialog.postLoginOptionalHint").to_string(),
                                                        )
                                                        .build(window, cx)
                                                    }),
                                            )
                                            .child(crate::features::pages::settings::settings_switch(
                                                palette,
                                                format!("post-login-optional-{step_index}"),
                                                step.optional,
                                                optional,
                                            )),
                                    )
                                    .child(icon_action_button(
                                        palette,
                                        format!("post-login-remove-step-{step_index}"),
                                        "×",
                                        t!("dialog.postLoginRemoveStep").to_string(),
                                        remove_step,
                                    )),
                            )
                            .child(dynamic_post_login_input(
                                palette,
                                t!("dialog.postLoginTimeout").to_string(),
                                fields.post_login_field(&timeout_key),
                            ))
                            .child(candidates)
                            .child(
                                div()
                                    .id(format!("post-login-add-candidate-{step_index}"))
                                    .w_full()
                                    .h(px(30.))
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(palette.border))
                                    .bg(rgb(palette.bg))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap_1()
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(rgb(palette.accent))
                                    .hover(|this| this.bg(rgb(palette.surface_elevated)))
                                    .child("+")
                                    .child(t!("dialog.postLoginAddCandidate"))
                                    .on_click(add_candidate),
                            ),
                    );
                }
                let add_step = cx.listener(|this, _, _, cx| {
                    this.add_connection_editor_post_login_step(cx);
                });
                this.child(rules.child(
                    div()
                        .id("post-login-add-step")
                        .w_full()
                        .h(px(34.))
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(palette.accent))
                        .bg(rgb(palette.surface))
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap_1()
                        .cursor_pointer()
                        .text_sm()
                        .text_color(rgb(palette.accent))
                        .hover(|this| this.bg(rgb(palette.surface_elevated)))
                        .child("+")
                        .child(t!("dialog.postLoginAddStep"))
                        .on_click(add_step),
                ))
            });
    }
    div().flex().flex_col().gap_3().child(ssh_advanced_content(
        palette,
        t!("dialog.postLoginCommand"),
        if editor.kind == crate::models::ConnectionKindTab::Local {
            t!("dialog.localPostLoginCommandDesc")
        } else {
            t!("dialog.postLoginCommandDesc")
        },
        content,
    ))
}

fn dynamic_post_login_input(
    palette: crate::theme::ThemePalette,
    label: impl Into<SharedString>,
    entity: Option<gpui::Entity<nyaterm_ui::NyaInputState>>,
) -> impl IntoElement {
    let label: SharedString = label.into();
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .w(px(90.))
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child(label),
        )
        .child(
            div()
                .h(px(32.))
                .min_w_0()
                .flex_1()
                .px_2()
                .rounded_sm()
                .border_1()
                .border_color(rgb(palette.border))
                .bg(rgb(palette.input_surface()))
                .when_some(entity, |this, entity| this.child(NyaInput::new(&entity))),
        )
}

fn mode_button(
    palette: crate::theme::ThemePalette,
    id: String,
    label: String,
    selected: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(SharedString::from(id))
        .px_2()
        .py(px(5.))
        .rounded_sm()
        .border_1()
        .border_color(rgb(if selected {
            palette.accent
        } else {
            palette.border
        }))
        .bg(rgb(if selected {
            palette.accent
        } else {
            palette.surface
        }))
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(if selected {
            palette.bg
        } else {
            palette.text_muted
        }))
        .cursor_pointer()
        .child(label)
        .hover(|this| this.opacity(0.85))
        .on_click(on_click)
}

fn ssh_terminal(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette,
        editor,
        fields,
        narrow,
        ..
    } = section;
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(ssh_advanced_content(
            palette,
            t!("dialog.encodingSettings"),
            t!("connection.encodingFollowGlobal"),
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .when(!narrow, |this| this.flex_wrap())
                        .when(narrow, |this| this.flex_col())
                        .gap_3()
                        .child(
                            div()
                                .min_w(px(180.))
                                .flex_1()
                                .child(connection_editor_select(
                                    ConnectionEditorRenderContext {
                                        palette,
                                        fields,
                                        cx,
                                    },
                                    "connection-editor-ssh-profile",
                                    t!("dialog.sshProfile"),
                                    ConnectionEditorSelect::SshProfile,
                                )),
                        )
                        .child(
                            div()
                                .min_w(px(180.))
                                .flex_1()
                                .child(connection_editor_select(
                                    ConnectionEditorRenderContext {
                                        palette,
                                        fields,
                                        cx,
                                    },
                                    "connection-editor-ssh-terminal-type",
                                    t!("dialog.sshTerminalType"),
                                    ConnectionEditorSelect::SshTerminalType,
                                )),
                        ),
                )
                .child(connection_editor_select(
                    ConnectionEditorRenderContext {
                        palette,
                        fields,
                        cx,
                    },
                    "connection-editor-ssh-encoding",
                    t!("connection.encoding"),
                    ConnectionEditorSelect::Encoding,
                ))
                .when(
                    editor.ssh_profile == nyaterm_core::SshProfile::NetworkDevice,
                    |this| {
                        this.child(
                            div()
                                .rounded_md()
                                .border_1()
                                .border_color(rgb(palette.warning))
                                .bg(rgba((palette.warning << 8) | 0x18))
                                .p_2()
                                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                .text_color(rgb(palette.text_muted))
                                .child(t!("dialog.sshNetworkDeviceLimitations",)),
                        )
                    },
                )
                .child(editor_switch_row(
                    palette,
                    "connection-editor-ssh-compatibility",
                    t!("dialog.sshCompatibilityMode"),
                    editor.ssh_compatibility_mode,
                    cx.listener(|this, _, _, cx| {
                        this.toggle_connection_editor_flag(
                            ConnectionEditorToggle::SshCompatibilityMode,
                            cx,
                        );
                    }),
                ))
                .child(
                    nyaterm_ui::presentation::forms::caption_with_help(
                        palette,
                        "connection-ssh-compatibility-help",
                        t!("dialog.sshCompatibilityModeHint"),
                        t!("dialog.sshCompatibilityModeDesc"),
                    )
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(palette.text_muted)),
                )
                .child(editor_switch_row(
                    palette,
                    "connection-editor-dynamic-tab-title",
                    t!("dialog.dynamicTabTitle"),
                    editor.dynamic_tab_title,
                    cx.listener(|this, _, _, cx| {
                        this.toggle_connection_editor_flag(
                            ConnectionEditorToggle::DynamicTabTitle,
                            cx,
                        );
                    }),
                ))
                .child(connection_editor_recording_section(section, cx)),
        ))
        .child(ssh_advanced_content(
            palette,
            t!("dialog.backspaceMode"),
            t!("dialog.sshBackspaceModeDesc"),
            connection_editor_select(
                ConnectionEditorRenderContext {
                    palette,
                    fields,
                    cx,
                },
                "connection-editor-backspace",
                t!("dialog.backspaceMode"),
                ConnectionEditorSelect::Backspace,
            ),
        ))
}

/// SFTP transfer settings.
///
/// `terminal_linked` is false for the SFTP connection type: that protocol has no
/// shell, so the enable switch, working-directory following and shell detection
/// do not apply, and the two initial directories the file session opens in take
/// their place.
fn ssh_sftp(
    section: ConnectionEditorSectionContext<'_>,
    terminal_linked: bool,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette,
        editor,
        fields,
        ..
    } = section;
    div().flex().flex_col().gap_3().child(ssh_advanced_content(
        palette,
        t!("dialog.sftpAdvanced"),
        t!("dialog.sftpAdvancedDesc"),
        div()
            .flex()
            .flex_col()
            .gap_2()
            .when(terminal_linked, |panel| {
                panel.child(editor_switch_row(
                    palette,
                    "connection-editor-sftp-enabled",
                    t!("dialog.enabled"),
                    editor.sftp_enabled,
                    cx.listener(|this, _, _, cx| {
                        this.toggle_connection_editor_flag(ConnectionEditorToggle::SftpEnabled, cx);
                    }),
                ))
            })
            .child(editor_switch_row(
                palette,
                "connection-editor-sftp-compatibility",
                t!("dialog.sftpCompatibilityMode"),
                editor.sftp_compatibility_mode,
                cx.listener(|this, _, _, cx| {
                    this.toggle_connection_editor_flag(
                        ConnectionEditorToggle::SftpCompatibilityMode,
                        cx,
                    );
                }),
            ))
            .when(
                terminal_linked
                    && !matches!(
                        editor.kind,
                        crate::models::ConnectionKindTab::Mosh
                            | crate::models::ConnectionKindTab::Et
                    ),
                |panel| {
                    panel.child(connection_editor_select(
                        ConnectionEditorRenderContext {
                            palette,
                            fields,
                            cx,
                        },
                        "connection-editor-sftp-cwd",
                        t!("dialog.sftpCwdFollowMode"),
                        ConnectionEditorSelect::SftpCwdFollowMode,
                    ))
                },
            )
            .when(terminal_linked, |panel| {
                panel.child(editor_stepper_field(
                    palette,
                    t!("dialog.sftpShellDetectionTimeout"),
                    ConnectionEditorField::SftpShellDetectionTimeout,
                    fields,
                    cx,
                ))
            })
            .when(!terminal_linked, |panel| {
                panel
                    .child(editor_field(
                        palette,
                        t!("dialog.sftpInitialDirectory"),
                        ConnectionEditorField::SftpInitialDirectory,
                        fields,
                        cx,
                    ))
                    .child(editor_field(
                        palette,
                        t!("dialog.sftpLocalInitialDirectory"),
                        ConnectionEditorField::SftpLocalInitialDirectory,
                        fields,
                        cx,
                    ))
            })
            .child(connection_editor_select(
                ConnectionEditorRenderContext {
                    palette,
                    fields,
                    cx,
                },
                "connection-editor-sftp-filename-encoding",
                t!("dialog.sftpFilenameEncoding"),
                ConnectionEditorSelect::SftpFilenameEncoding,
            ))
            .child(connection_editor_select(
                ConnectionEditorRenderContext {
                    palette,
                    fields,
                    cx,
                },
                "connection-editor-sftp-pipeline-depth",
                t!("dialog.sftpPipelineDepth"),
                ConnectionEditorSelect::SftpPipelineDepth,
            )),
    ))
}

fn ssh_algorithms(
    section: ConnectionEditorSectionContext<'_>,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette,
        editor,
        fields,
        ..
    } = section;
    div().flex().flex_col().gap_3().child({
        let supported = nyaterm_transport::supported_ssh_algorithms();
        let algorithm_tabs = NyaTabs::new("connection-ssh-algorithm-tabs")
            .items([
                NyaTabItem::new(t!("dialog.algorithmKexTab")),
                NyaTabItem::new(t!("dialog.algorithmCiphersTab")),
                NyaTabItem::new(t!("dialog.algorithmMacsTab")),
                NyaTabItem::new(t!("dialog.algorithmHostKeysTab")),
            ])
            .selected_index(match editor.ssh_algorithm_tab {
                ConnectionEditorSshAlgorithmTab::KeyExchange => 0,
                ConnectionEditorSshAlgorithmTab::Ciphers => 1,
                ConnectionEditorSshAlgorithmTab::Macs => 2,
                ConnectionEditorSshAlgorithmTab::HostKeys => 3,
            })
            .on_select(cx.listener(|this, index, _, cx| {
                let tab = match *index {
                    0 => ConnectionEditorSshAlgorithmTab::KeyExchange,
                    1 => ConnectionEditorSshAlgorithmTab::Ciphers,
                    2 => ConnectionEditorSshAlgorithmTab::Macs,
                    _ => ConnectionEditorSshAlgorithmTab::HostKeys,
                };
                this.set_connection_editor_ssh_algorithm_tab(tab, cx);
            }));
        let (options, selected_values) = match editor.ssh_algorithm_tab {
            ConnectionEditorSshAlgorithmTab::KeyExchange => (
                supported.kex.as_slice(),
                editor.ssh_algorithm_kex.as_slice(),
            ),
            ConnectionEditorSshAlgorithmTab::Ciphers => (
                supported.ciphers.as_slice(),
                editor.ssh_algorithm_ciphers.as_slice(),
            ),
            ConnectionEditorSshAlgorithmTab::Macs => (
                supported.macs.as_slice(),
                editor.ssh_algorithm_macs.as_slice(),
            ),
            ConnectionEditorSshAlgorithmTab::HostKeys => (
                supported.host_keys.as_slice(),
                editor.ssh_algorithm_host_keys.as_slice(),
            ),
        };
        let mode_description = match editor.ssh_algorithm_mode.as_str() {
            "secure" => t!("dialog.algorithmModeSecureDesc"),
            "custom" => t!("dialog.algorithmModeCustomDesc"),
            _ => t!("dialog.algorithmModeCompatibleDesc"),
        };
        ssh_advanced_content(
            palette,
            t!("dialog.sshAlgorithms"),
            t!("dialog.sshAlgorithmsDesc"),
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(connection_editor_select(
                    ConnectionEditorRenderContext {
                        palette,
                        fields,
                        cx,
                    },
                    "connection-editor-ssh-algorithm-mode",
                    t!("dialog.algorithmMode"),
                    ConnectionEditorSelect::SshAlgorithmMode,
                ))
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child(mode_description),
                )
                .child(
                    nyaterm_ui::NyaButton::new(
                        "connection-editor-ssh-gm-preset",
                        t!("dialog.algorithmPresetGm"),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.set_connection_editor_select_value(
                            ConnectionEditorSelect::SshAlgorithmMode,
                            Some("gm"),
                            cx,
                        );
                    })),
                )
                .when(!editor.defaults_mode, |view| {
                    view.child(editor_switch_row(
                        palette,
                        "connection-editor-short-rsa",
                        t!("dialog.allowShortRsaHostKeys"),
                        editor.allow_short_rsa_host_keys,
                        cx.listener(|this, _, _, cx| {
                            this.toggle_connection_editor_flag(
                                ConnectionEditorToggle::AllowShortRsaHostKeys,
                                cx,
                            )
                        }),
                    ))
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.warning))
                            .child(t!("dialog.allowShortRsaHostKeysDesc")),
                    )
                })
                .when(editor.ssh_algorithm_mode == "custom", |this| {
                    this.child(algorithm_tabs).child(ssh_algorithm_list(
                        palette,
                        editor.ssh_algorithm_tab,
                        options,
                        selected_values,
                        cx,
                    ))
                }),
        )
    })
}
