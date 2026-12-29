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

use nyaterm_core::truncate_preview;
use nyaterm_transport::{SshAlgorithmOption, SshAlgorithmRisk};
use nyaterm_ui::{
    NyaButton, NyaCheckbox, NyaInput, NyaScrollable, NyaSelect, NyaSwitch, NyaTabItem, NyaTabs,
    NyaTooltip,
};

use crate::features::{
    NyaTermApp, connections::ConnectionEditorToggle,
    text_inputs::ORDINARY_INPUT_SHELL_PADDING_X_PX, text_inputs::ordinary_input_focus_ring,
    text_inputs::ordinary_input_shell_border_color,
};
use crate::models::{
    ConnectionEditorCredentialOverlay, ConnectionEditorField, ConnectionEditorForwardingTab,
    ConnectionEditorSelect, ConnectionEditorSshAlgorithmTab,
};

use super::super::super::list::{
    ConnectionEditorChoice, ConnectionEditorRenderContext, EditorCalloutTone,
    connection_editor_select, editor_callout, editor_field, editor_row_list, editor_section_group,
    editor_stepper_field, editor_switch_row, editor_toggle_row, forwarding_endpoint_editor_field,
    required,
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
    let description: SharedString = description.into();
    let description = (!description.is_empty()).then_some(description);
    editor_section_group(palette, Some(title), description, None, content)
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
    const ROW_LABEL_WIDTH_PX: f32 = 52.;
    const ROW_GAP_PX: f32 = 8.;
    const CONTROL_COLUMN_OFFSET_PX: f32 = ROW_LABEL_WIDTH_PX + ROW_GAP_PX;

    let ConnectionEditorSectionContext {
        palette,
        editor,
        fields,
        narrow,
        ..
    } = section;
    let description = if editor.kind == crate::models::ConnectionKindTab::Local {
        t!("dialog.localPostLoginCommandDesc")
    } else {
        t!("dialog.postLoginCommandDesc")
    };
    let mode_tabs = NyaTabs::new("connection-post-login-mode-tabs")
        .items([
            NyaTabItem::new(t!("dialog.postLoginModeCommand")),
            NyaTabItem::new(t!("dialog.postLoginModeInteractive")),
        ])
        .selected_index(usize::from(editor.post_login_interactive_enabled))
        .on_select(cx.listener(|this, index: &usize, _, cx| {
            this.set_connection_editor_post_login_interactive(*index == 1, cx);
        }));

    let mut header_card = div()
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
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight(600.))
                                .text_color(rgb(palette.text))
                                .child(t!("dialog.postLoginCommand")),
                        )
                        .child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                .text_color(rgb(palette.text_muted))
                                .child(description),
                        ),
                )
                .child(
                    div().mt(px(2.)).flex_none().child(
                        NyaSwitch::new("connection-editor-post-login")
                            .checked(editor.post_login_enabled)
                            .tooltip(t!("dialog.enabled"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_connection_editor_flag(
                                    ConnectionEditorToggle::PostLogin,
                                    cx,
                                );
                            })),
                    ),
                ),
        );

    if editor.post_login_enabled {
        header_card = header_card.child(mode_tabs);
        if !editor.post_login_interactive_enabled {
            header_card = header_card
                .child(editor_field(
                    palette,
                    t!("dialog.postLoginCommandContent"),
                    ConnectionEditorField::PostLoginCommand,
                    fields,
                    cx,
                ))
                .child(
                    div()
                        .flex()
                        .when(narrow, |this| this.flex_col().items_stretch())
                        .when(!narrow, |this| this.items_end().justify_between())
                        .gap_3()
                        .child(
                            div()
                                .when(!narrow, |this| this.w(px(196.)).flex_none())
                                .when(narrow, |this| this.w_full())
                                .child(editor_stepper_field(
                                    palette,
                                    t!("dialog.postLoginDelay"),
                                    ConnectionEditorField::PostLoginDelay,
                                    fields,
                                    cx,
                                )),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .rounded_md()
                                .border_1()
                                .border_color(rgb(palette.border))
                                .bg(rgb(palette.surface))
                                .px_3()
                                .py_2()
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
                                        .gap_0p5()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight(500.))
                                                .text_color(rgb(palette.text))
                                                .child(t!("dialog.interpretEscapes")),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                                .text_color(rgb(palette.text_muted))
                                                .child(t!("dialog.escapeHint")),
                                        ),
                                )
                                .child(
                                    div().flex_none().child(
                                        NyaSwitch::new("connection-editor-post-login-escapes")
                                            .checked(editor.post_login_interpret_escapes)
                                            .tooltip(t!("dialog.interpretEscapes"))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.toggle_connection_editor_flag(
                                                    ConnectionEditorToggle::PostLoginInterpretEscapes,
                                                    cx,
                                                );
                                            })),
                                    ),
                                ),
                        ),
                );
        }
    }

    let mut root = div().flex().flex_col().gap_3().child(header_card);
    if !editor.post_login_enabled || !editor.post_login_interactive_enabled {
        return root;
    }

    let step_count = editor.post_login_steps.len();
    let selector_width = if narrow { 114. } else { 132. };
    let mut pipeline = div().flex().flex_col().gap_2p5();

    for (step_index, step) in editor.post_login_steps.iter().enumerate() {
        let candidate_count = step.candidates.len();
        let multi_branch = candidate_count > 1;
        let is_immediate_step = candidate_count == 1
            && step.candidates[0].match_mode == nyaterm_core::PostLoginMatchMode::Immediate;
        let timeout_key = format!("post-login-step-{step_index}-timeout");
        let timeout_entity = fields.post_login_field(&timeout_key);

        let move_step_up = cx.listener(move |this, _, _, cx| {
            this.move_connection_editor_post_login_step(step_index, -1, cx);
        });
        let move_step_down = cx.listener(move |this, _, _, cx| {
            this.move_connection_editor_post_login_step(step_index, 1, cx);
        });
        let remove_step = cx.listener(move |this, _, _, cx| {
            this.remove_connection_editor_post_login_step(step_index, cx);
        });
        let app_for_optional = cx.weak_entity();

        let mut branches = div().flex().flex_col().gap_2p5();
        for (candidate_index, candidate) in step.candidates.iter().enumerate() {
            let pattern_key =
                format!("post-login-step-{step_index}-candidate-{candidate_index}-pattern");
            let send_key = format!("post-login-step-{step_index}-candidate-{candidate_index}-send");
            let match_select_key = format!(
                "connection-editor-post-login-step-{step_index}-candidate-{candidate_index}-match"
            );
            let kind_select_key = format!(
                "connection-editor-post-login-step-{step_index}-candidate-{candidate_index}-kind"
            );
            let credential_select_key = format!(
                "connection-editor-post-login-step-{step_index}-candidate-{candidate_index}-credential"
            );
            let pattern_entity = fields.post_login_field(&pattern_key);
            let send_entity = fields.post_login_field(&send_key);
            let match_select = fields.post_login_select(&match_select_key);
            let kind_select = fields.post_login_select(&kind_select_key);
            let credential_select = fields.post_login_select(&credential_select_key);

            let send_kind = match candidate.send {
                nyaterm_core::PostLoginSend::Literal(_) => "literal",
                nyaterm_core::PostLoginSend::Password { .. } => "password",
                nyaterm_core::PostLoginSend::Otp { .. } => "otp",
            };
            let append_enter = cx.listener(move |this, _, _, cx| {
                this.toggle_connection_editor_post_login_append_enter(
                    step_index,
                    candidate_index,
                    cx,
                );
            });
            let toggle_escapes = cx.listener(move |this, _, _, cx| {
                this.toggle_connection_editor_post_login_interpret_escapes(
                    step_index,
                    candidate_index,
                    cx,
                );
            });

            let trigger_value =
                if candidate.match_mode != nyaterm_core::PostLoginMatchMode::Immediate {
                    post_login_code_input_shell(
                        palette,
                        format!("post-login-pattern-shell-{step_index}-{candidate_index}"),
                        fields.control_height,
                        pattern_entity,
                        cx,
                    )
                    .into_any_element()
                } else {
                    div()
                        .h(px(fields.control_height))
                        .min_w_0()
                        .flex_1()
                        .px_2p5()
                        .rounded_sm()
                        .border_1()
                        .border_color(rgb(palette.border))
                        .bg(rgb(palette.surface))
                        .flex()
                        .items_center()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .child(t!("dialog.postLoginImmediateHint")),
                        )
                        .into_any_element()
                };

            let action_primary = if send_kind == "literal" {
                post_login_code_input_shell(
                    palette,
                    format!("post-login-send-shell-{step_index}-{candidate_index}"),
                    fields.control_height,
                    send_entity,
                    cx,
                )
                .into_any_element()
            } else if let Some(select) = credential_select {
                div()
                    .h(px(fields.control_height))
                    .min_w_0()
                    .flex_1()
                    .child(NyaSelect::new(&select))
                    .into_any_element()
            } else {
                let empty_hint = if send_kind == "otp" {
                    t!("dialog.postLoginOtpHint")
                } else {
                    t!("dialog.postLoginCredentialHint")
                };
                div()
                    .h(px(fields.control_height))
                    .min_w_0()
                    .flex_1()
                    .px_2p5()
                    .rounded_sm()
                    .border_1()
                    .border_color(rgba((palette.warning << 8) | 0x55))
                    .bg(rgba((palette.warning << 8) | 0x14))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        svg()
                            .size(px(13.))
                            .flex_none()
                            .path("icons/warning.svg")
                            .text_color(rgb(palette.warning)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(empty_hint),
                    )
                    .into_any_element()
            };

            let mut action_controls = div()
                .min_w_0()
                .flex_1()
                .flex()
                .items_center()
                .gap_1p5()
                .child(action_primary);
            if send_kind == "literal" {
                action_controls = action_controls.child(post_login_inline_toggle(
                    palette,
                    format!("post-login-escapes-{step_index}-{candidate_index}"),
                    PostLoginToggleIcon::CodeGlyph("\\n"),
                    (!narrow).then(|| t!("dialog.postLoginEscapesShort").to_string()),
                    format!(
                        "{}: {}",
                        t!("dialog.interpretEscapes"),
                        t!("dialog.escapeHint")
                    ),
                    fields.control_height,
                    candidate.interpret_escapes,
                    toggle_escapes,
                ));
            }
            action_controls = action_controls.child(post_login_inline_toggle(
                palette,
                format!("post-login-append-enter-{step_index}-{candidate_index}"),
                PostLoginToggleIcon::Svg("icons/keyboard-return.svg"),
                (!narrow).then(|| t!("dialog.postLoginEnterShort").to_string()),
                t!("dialog.postLoginAppendEnter").to_string(),
                fields.control_height,
                candidate.append_enter,
                append_enter,
            ));

            let mut branch_block = div()
                .when(multi_branch && candidate_index > 0, |this| {
                    this.border_t_1().border_color(rgb(palette.border)).pt_2p5()
                })
                .flex()
                .flex_col()
                .gap_2();

            if multi_branch {
                let move_branch_up = cx.listener(move |this, _, _, cx| {
                    this.move_connection_editor_post_login_candidate(
                        step_index,
                        candidate_index,
                        -1,
                        cx,
                    );
                });
                let move_branch_down = cx.listener(move |this, _, _, cx| {
                    this.move_connection_editor_post_login_candidate(
                        step_index,
                        candidate_index,
                        1,
                        cx,
                    );
                });
                let remove_candidate = cx.listener(move |this, _, _, cx| {
                    this.remove_connection_editor_post_login_candidate(
                        step_index,
                        candidate_index,
                        cx,
                    );
                });
                let branch_title = if candidate_index == 0 {
                    format!("{} 1", t!("dialog.postLoginBranch"))
                } else {
                    format!("{} {}", t!("dialog.postLoginOrBranch"), candidate_index + 1)
                };
                branch_block = branch_block.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                .font_weight(FontWeight(600.))
                                .text_color(rgb(palette.text_muted))
                                .child(branch_title),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_0p5()
                                .child(ssh_algorithm_move_button(
                                    palette,
                                    format!(
                                        "post-login-candidate-up-{step_index}-{candidate_index}"
                                    ),
                                    "icons/chevron-up.svg",
                                    t!("dialog.moveUp").to_string(),
                                    candidate_index > 0,
                                    move_branch_up,
                                ))
                                .child(ssh_algorithm_move_button(
                                    palette,
                                    format!(
                                        "post-login-candidate-down-{step_index}-{candidate_index}"
                                    ),
                                    "icons/chevron-down.svg",
                                    t!("dialog.moveDown").to_string(),
                                    candidate_index + 1 < candidate_count,
                                    move_branch_down,
                                ))
                                .child(ssh_algorithm_move_button(
                                    palette,
                                    format!(
                                        "post-login-remove-candidate-{step_index}-{candidate_index}"
                                    ),
                                    "icons/close.svg",
                                    t!("dialog.postLoginRemoveCandidate").to_string(),
                                    candidate_count > 1,
                                    remove_candidate,
                                )),
                        ),
                );
            }

            branch_block = branch_block
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .w(px(ROW_LABEL_WIDTH_PX))
                                .flex_none()
                                .truncate()
                                .text_xs()
                                .text_color(rgb(palette.text_muted))
                                .child(t!("dialog.postLoginTriggerLabel")),
                        )
                        .child(
                            div()
                                .w(px(selector_width))
                                .flex_none()
                                .h(px(fields.control_height))
                                .when_some(match_select, |this, select| {
                                    this.child(NyaSelect::new(&select))
                                }),
                        )
                        .child(trigger_value),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .w(px(ROW_LABEL_WIDTH_PX))
                                .flex_none()
                                .truncate()
                                .text_xs()
                                .text_color(rgb(palette.text_muted))
                                .child(t!("dialog.postLoginActionLabel")),
                        )
                        .child(
                            div()
                                .w(px(selector_width))
                                .flex_none()
                                .h(px(fields.control_height))
                                .when_some(kind_select, |this, select| {
                                    this.child(NyaSelect::new(&select))
                                }),
                        )
                        .child(action_controls),
                );

            branches = branches.child(branch_block);
        }

        let add_candidate = cx.listener(move |this, _, _, cx| {
            this.add_connection_editor_post_login_candidate(step_index, cx);
        });
        let step_selector = format!("post-login-step-card-{step_index}");
        let add_branch_id = SharedString::from(format!("post-login-add-candidate-{step_index}"));
        let optional_checkbox = NyaCheckbox::new(format!("post-login-optional-{step_index}"))
            .label(t!("dialog.postLoginOptionalShort"))
            .checked(step.optional)
            .on_click(move |_, _, cx| {
                let _ = app_for_optional.update(cx, |app, cx| {
                    app.toggle_connection_editor_post_login_optional(step_index, cx);
                });
            });

        let step_header = div()
            .px_3()
            .py_2()
            .bg(rgb(palette.surface))
            .border_b_1()
            .border_color(rgb(palette.border))
            .flex()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .size(px(20.))
                            .flex_none()
                            .rounded_sm()
                            .bg(rgba((palette.accent << 8) | 0x20))
                            .text_color(rgb(palette.accent))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .font_weight(FontWeight(600.))
                            .child((step_index + 1).to_string()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight(600.))
                            .text_color(rgb(palette.text))
                            .child(format!("{} {}", t!("dialog.postLoginStep"), step_index + 1)),
                    )
                    .when(is_immediate_step, |this| {
                        this.child(
                            div()
                                .px_1p5()
                                .py(px(1.))
                                .rounded_sm()
                                .border_1()
                                .border_color(rgb(palette.border))
                                .bg(rgb(palette.bg))
                                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                .text_color(rgb(palette.text_muted))
                                .child(t!("dialog.postLoginMatchImmediate")),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(!is_immediate_step, |this| {
                        this.child(post_login_timeout_box(
                            palette,
                            format!("post-login-timeout-shell-{step_index}"),
                            timeout_entity,
                            cx,
                        ))
                        .child(
                            div()
                                .id(format!("post-login-optional-label-{step_index}"))
                                .flex()
                                .items_center()
                                .tooltip(|window, cx| {
                                    NyaTooltip::new(t!("dialog.postLoginOptionalHint").to_string())
                                        .build(window, cx)
                                })
                                .child(optional_checkbox),
                        )
                        .child(div().w(px(1.)).h(px(14.)).bg(rgb(palette.border)))
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_0p5()
                            .child(ssh_algorithm_move_button(
                                palette,
                                format!("post-login-step-up-{step_index}"),
                                "icons/chevron-up.svg",
                                t!("dialog.moveUp").to_string(),
                                step_index > 0,
                                move_step_up,
                            ))
                            .child(ssh_algorithm_move_button(
                                palette,
                                format!("post-login-step-down-{step_index}"),
                                "icons/chevron-down.svg",
                                t!("dialog.moveDown").to_string(),
                                step_index + 1 < step_count,
                                move_step_down,
                            ))
                            .child(ssh_algorithm_move_button(
                                palette,
                                format!("post-login-remove-step-{step_index}"),
                                "icons/trash.svg",
                                t!("dialog.postLoginRemoveStep").to_string(),
                                step_count > 1,
                                remove_step,
                            )),
                    ),
            );

        pipeline = pipeline.child(
            div()
                .debug_selector(move || step_selector.clone())
                .rounded_md()
                .border_1()
                .border_color(rgb(palette.border))
                .bg(rgb(palette.bg))
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(step_header)
                .child(
                    div()
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_2p5()
                        .child(branches)
                        .when(!is_immediate_step, |this| {
                            this.child(
                                div().pl(px(CONTROL_COLUMN_OFFSET_PX)).flex().child(
                                    div()
                                        .id(add_branch_id.clone())
                                        .group(add_branch_id.clone())
                                        .px_2()
                                        .py_1()
                                        .rounded_sm()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .cursor_pointer()
                                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                                        .text_color(rgb(palette.text_muted))
                                        .hover(move |this| {
                                            this.bg(rgb(palette.hover))
                                                .text_color(rgb(palette.text))
                                        })
                                        .tooltip(|window, cx| {
                                            NyaTooltip::new(
                                                t!("dialog.postLoginAddBranchHint").to_string(),
                                            )
                                            .build(window, cx)
                                        })
                                        .on_click(add_candidate)
                                        .child(
                                            svg()
                                                .size(px(12.))
                                                .flex_none()
                                                .path("icons/plus.svg")
                                                .text_color(rgb(palette.text_muted))
                                                .group_hover(add_branch_id, move |this| {
                                                    this.text_color(rgb(palette.text))
                                                }),
                                        )
                                        .child(t!("dialog.postLoginAddBranch")),
                                ),
                            )
                        }),
                ),
        );
    }

    let add_step = cx.listener(|this, _, _, cx| {
        this.add_connection_editor_post_login_step(cx);
    });
    root = root.child(pipeline).child(
        div().flex().items_center().child(
            NyaButton::new("post-login-add-step", t!("dialog.postLoginAddStep"))
                .icon("icons/plus.svg")
                .form_control()
                .cursor_pointer()
                .on_click(add_step),
        ),
    );
    root
}

enum PostLoginToggleIcon {
    Svg(&'static str),
    CodeGlyph(&'static str),
}

fn post_login_code_input_shell(
    palette: crate::theme::ThemePalette,
    id: String,
    height: f32,
    entity: Option<gpui::Entity<nyaterm_ui::NyaInputState>>,
    cx: &Context<NyaTermApp>,
) -> gpui::Stateful<gpui::Div> {
    let handle = entity.as_ref().map(|field| field.read(cx).focus_handle());
    let focused = entity
        .as_ref()
        .is_some_and(|field| field.read(cx).has_focus());
    div()
        .id(SharedString::from(id))
        .h(px(height))
        .min_w_0()
        .flex_1()
        .px(px(ORDINARY_INPUT_SHELL_PADDING_X_PX))
        .flex()
        .items_center()
        .rounded_sm()
        .border_1()
        .border_color(ordinary_input_shell_border_color(palette, focused))
        .when(focused, |this| {
            this.shadow(ordinary_input_focus_ring(palette))
        })
        .bg(rgb(palette.input_surface()))
        .cursor_text()
        .when_some(handle, |shell, handle| {
            shell.on_click(move |_, window, cx| {
                window.focus(&handle, cx);
            })
        })
        .when_some(entity, |shell, entity| {
            shell.child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_xs()
                    .font_family(crate::features::shell::gpui_code_font_family())
                    .text_color(rgb(palette.text))
                    .child(NyaInput::new(&entity)),
            )
        })
}

fn post_login_timeout_box(
    palette: crate::theme::ThemePalette,
    id: String,
    entity: Option<gpui::Entity<nyaterm_ui::NyaInputState>>,
    cx: &Context<NyaTermApp>,
) -> impl IntoElement {
    let handle = entity.as_ref().map(|field| field.read(cx).focus_handle());
    let focused = entity
        .as_ref()
        .is_some_and(|field| field.read(cx).has_focus());
    div()
        .flex()
        .items_center()
        .gap_1p5()
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_muted))
                .child(t!("dialog.postLoginTimeoutShort")),
        )
        .child(
            div()
                .id(SharedString::from(id))
                .h(px(26.))
                .w(px(86.))
                .px_2()
                .flex()
                .items_center()
                .gap_1()
                .rounded_sm()
                .border_1()
                .border_color(ordinary_input_shell_border_color(palette, focused))
                .when(focused, |this| {
                    this.shadow(ordinary_input_focus_ring(palette))
                })
                .bg(rgb(palette.input_surface()))
                .cursor_text()
                .when_some(handle, |shell, handle| {
                    shell.on_click(move |_, window, cx| {
                        window.focus(&handle, cx);
                    })
                })
                .when_some(entity, |shell, entity| {
                    shell.child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .font_family(crate::features::shell::gpui_code_font_family())
                            .text_color(rgb(palette.text))
                            .child(NyaInput::new(&entity)),
                    )
                })
                .child(
                    div()
                        .flex_none()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.text_muted))
                        .child("ms"),
                ),
        )
}

#[allow(clippy::too_many_arguments)]
fn post_login_inline_toggle(
    palette: crate::theme::ThemePalette,
    id: String,
    icon: PostLoginToggleIcon,
    label: Option<String>,
    tooltip: String,
    height: f32,
    active: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let id = SharedString::from(id);
    let fg = if active {
        palette.accent
    } else {
        palette.text_muted
    };
    let border = if active {
        rgba((palette.accent << 8) | 0x80)
    } else {
        rgb(palette.border)
    };
    let background = if active {
        rgba((palette.accent << 8) | 0x18)
    } else {
        rgb(palette.surface)
    };
    let hover_bg = if active {
        rgba((palette.accent << 8) | 0x26)
    } else {
        rgb(palette.hover)
    };
    let glyph = match icon {
        PostLoginToggleIcon::Svg(path) => svg()
            .size(px(13.))
            .flex_none()
            .path(path)
            .text_color(rgb(fg))
            .into_any_element(),
        PostLoginToggleIcon::CodeGlyph(text) => div()
            .flex_none()
            .font_family(crate::features::shell::gpui_code_font_family())
            .font_weight(FontWeight(600.))
            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
            .text_color(rgb(fg))
            .child(text)
            .into_any_element(),
    };

    div()
        .id(id)
        .h(px(height))
        .px_2()
        .flex_none()
        .rounded_sm()
        .border_1()
        .border_color(border)
        .bg(background)
        .flex()
        .items_center()
        .justify_center()
        .gap_1()
        .cursor_pointer()
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .text_color(rgb(fg))
        .hover(move |this| this.bg(hover_bg))
        .tooltip(move |window, cx| NyaTooltip::new(tooltip.clone()).build(window, cx))
        .on_click(on_click)
        .child(glyph)
        .when_some(label, |this, label| this.child(label))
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
    let emulation_group = editor_section_group(
        palette,
        Some(t!("dialog.encodingSettings").into()),
        None,
        None,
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
                                "connection-editor-ssh-encoding",
                                t!("connection.encoding"),
                                ConnectionEditorSelect::Encoding,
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
                                "connection-editor-backspace",
                                t!("dialog.backspaceMode"),
                                ConnectionEditorSelect::Backspace,
                            )),
                    ),
            )
            .when(
                editor.ssh_profile == nyaterm_core::SshProfile::NetworkDevice,
                |this| {
                    this.child(editor_callout(
                        palette,
                        EditorCalloutTone::Warning,
                        t!("dialog.sshNetworkDeviceLimitations"),
                    ))
                },
            ),
    );

    let behavior_rows = editor_row_list(palette)
        .child(editor_toggle_row(
            palette,
            "connection-editor-ssh-compatibility",
            t!("dialog.sshCompatibilityMode"),
            Some(t!("dialog.sshCompatibilityModeDesc").into()),
            None,
            editor.ssh_compatibility_mode,
            true,
            cx.listener(|this, _, _, cx| {
                this.toggle_connection_editor_flag(
                    ConnectionEditorToggle::SshCompatibilityMode,
                    cx,
                );
            }),
        ))
        .child(editor_toggle_row(
            palette,
            "connection-editor-dynamic-tab-title",
            t!("dialog.dynamicTabTitle"),
            Some(t!("dialog.dynamicTabTitleDesc").into()),
            None,
            editor.dynamic_tab_title,
            true,
            cx.listener(|this, _, _, cx| {
                this.toggle_connection_editor_flag(ConnectionEditorToggle::DynamicTabTitle, cx);
            }),
        ));

    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(emulation_group)
        .child(editor_section_group(
            palette,
            Some(t!("dialog.sectionBehaviorCompatibility").into()),
            None,
            None,
            behavior_rows,
        ))
        .child(connection_editor_recording_section(section, cx))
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
    let mut toggles = editor_row_list(palette);
    if terminal_linked {
        toggles = toggles.child(editor_toggle_row(
            palette,
            "connection-editor-sftp-enabled",
            t!("dialog.enabled"),
            None,
            None,
            editor.sftp_enabled,
            true,
            cx.listener(|this, _, _, cx| {
                this.toggle_connection_editor_flag(ConnectionEditorToggle::SftpEnabled, cx);
            }),
        ));
    }
    toggles = toggles.child(editor_toggle_row(
        palette,
        "connection-editor-sftp-compatibility",
        t!("dialog.sftpCompatibilityMode"),
        None,
        None,
        editor.sftp_compatibility_mode,
        true,
        cx.listener(|this, _, _, cx| {
            this.toggle_connection_editor_flag(
                ConnectionEditorToggle::SftpCompatibilityMode,
                cx,
            );
        }),
    ));
    div().flex().flex_col().gap_4().child(ssh_advanced_content(
        palette,
        t!("dialog.sftpAdvanced"),
        t!("dialog.sftpAdvancedDesc"),
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(toggles)
            .child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(rgba(palette.divider_border_rgba()))
                    .flex()
                    .flex_col()
                    .gap_3()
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
            ),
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
                    view.child(
                        div()
                            .pt_1()
                            .border_t_1()
                            .border_color(rgba(palette.divider_border_rgba()))
                            .child(editor_toggle_row(
                                palette,
                                "connection-editor-short-rsa",
                                t!("dialog.allowShortRsaHostKeys"),
                                None,
                                Some(t!("dialog.allowShortRsaHostKeysDesc").into()),
                                editor.allow_short_rsa_host_keys,
                                true,
                                cx.listener(|this, _, _, cx| {
                                    this.toggle_connection_editor_flag(
                                        ConnectionEditorToggle::AllowShortRsaHostKeys,
                                        cx,
                                    )
                                }),
                            )),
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
