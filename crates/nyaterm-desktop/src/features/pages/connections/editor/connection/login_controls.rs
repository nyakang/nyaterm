//! Bind each picker to a row while retaining the editor's keyboard focus registry.
use super::super::super::list::PostLoginControls;
use crate::features::{NyaTermApp, selects::SelectOptions};
use crate::models::ConnectionEditorState;
use gpui::{Context, Entity};
use nyaterm_core::{PostLoginMatchMode, PostLoginSend, models::sessions::post_login_editor::Edit};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaSelectOption, NyaSelectState};
use std::collections::HashMap;

#[derive(Clone, Copy)]
enum LoginSelect {
    Match(usize, usize),
    Kind(usize, usize),
    Credential(usize, usize),
}

fn login_select(
    app: &mut NyaTermApp,
    target: LoginSelect,
    key: String,
    options: Vec<NyaSelectOption>,
    selected: Option<String>,
    cx: &mut Context<NyaTermApp>,
) -> Entity<NyaSelectState> {
    app.selects.get_or_create(
        key.into(),
        SelectOptions::Owned(options),
        selected,
        false,
        move |app: &mut NyaTermApp, id, field, value, cx| {
            let Some(value) = value else {
                return;
            };
            if app.selects.field(&id.to_owned().into()).as_ref() != Some(field) {
                return;
            }
            match target {
                LoginSelect::Match(i, j) => {
                    let mode = match value {
                        "regex" => PostLoginMatchMode::Regex,
                        "immediate" => PostLoginMatchMode::Immediate,
                        "text" => PostLoginMatchMode::Text,
                        _ => return,
                    };
                    app.edit_post_login(Edit::Match(i, j, mode), cx);
                }
                LoginSelect::Kind(i, j) => app.change_login_send_kind(i, j, value, cx),
                LoginSelect::Credential(i, j) => {
                    let send = if let Some(password) = value.strip_prefix("password:") {
                        let Some((id, account)) = password.split_once('|') else {
                            return;
                        };
                        PostLoginSend::Password {
                            credential_id: id.to_string(),
                            account_id: (!account.is_empty()).then(|| account.to_string()),
                        }
                    } else if let Some(id) = value.strip_prefix("otp:") {
                        PostLoginSend::Otp {
                            otp_id: id.to_string(),
                        }
                    } else {
                        return;
                    };
                    app.edit_post_login(Edit::Send(i, j, send), cx);
                }
            }
        },
        cx,
    )
}

pub(super) fn login_controls(
    app: &mut NyaTermApp,
    editor: &ConnectionEditorState,
    cx: &mut Context<NyaTermApp>,
) -> PostLoginControls {
    let mut post_login_selects = HashMap::new();
    for (step_index, step) in editor.post_login_steps.iter().enumerate() {
        let multi_branch = step.candidates.len() > 1;
        for (candidate_index, candidate) in step.candidates.iter().enumerate() {
            let match_key = format!(
                "connection-editor-post-login-step-{step_index}-candidate-{candidate_index}-match"
            );
            let match_options = vec![
                NyaSelectOption::new("text", t!("dialog.postLoginMatchText")),
                NyaSelectOption::new("regex", t!("dialog.postLoginMatchRegex")),
                NyaSelectOption::new("immediate", t!("dialog.postLoginMatchImmediate"))
                    .disabled(multi_branch),
            ];
            let selected_match = match candidate.match_mode {
                nyaterm_core::PostLoginMatchMode::Text => "text",
                nyaterm_core::PostLoginMatchMode::Regex => "regex",
                nyaterm_core::PostLoginMatchMode::Immediate => "immediate",
            };
            let match_select = login_select(
                app,
                LoginSelect::Match(step_index, candidate_index),
                match_key.clone(),
                match_options,
                Some(selected_match.to_string()),
                cx,
            );
            post_login_selects.insert(match_key, match_select);

            let kind_key = format!(
                "connection-editor-post-login-step-{step_index}-candidate-{candidate_index}-kind"
            );
            let kind_options = vec![
                NyaSelectOption::new("literal", t!("dialog.postLoginSendText")),
                NyaSelectOption::new("password", t!("dialog.postLoginSendPassword")),
                NyaSelectOption::new("otp", t!("dialog.postLoginSendOtp")),
            ];
            let selected_kind = match candidate.send {
                nyaterm_core::PostLoginSend::Literal(_) => "literal",
                nyaterm_core::PostLoginSend::Password { .. } => "password",
                nyaterm_core::PostLoginSend::Otp { .. } => "otp",
            };
            let kind_select = login_select(
                app,
                LoginSelect::Kind(step_index, candidate_index),
                kind_key.clone(),
                kind_options,
                Some(selected_kind.to_string()),
                cx,
            );
            post_login_selects.insert(kind_key, kind_select);

            let credential_key = format!(
                "connection-editor-post-login-step-{step_index}-candidate-{candidate_index}-credential"
            );
            let (options, selected, placeholder) = match &candidate.send {
                nyaterm_core::PostLoginSend::Password {
                    credential_id,
                    account_id,
                } => {
                    let options = app
                        .security
                        .credentials()
                        .iter()
                        .flat_map(|entry| entry.prompt_candidates(app.security.passwords()))
                        .filter(|entry| entry.enabled && entry.has_password)
                        .map(|entry| {
                            NyaSelectOption::new(
                                format!(
                                    "password:{}|{}",
                                    entry.id,
                                    entry.account_id.clone().unwrap_or_default()
                                ),
                                if entry.username.is_empty() {
                                    entry.name.clone()
                                } else {
                                    format!("{} ({})", entry.name, entry.username)
                                },
                            )
                        })
                        .collect::<Vec<_>>();
                    let selected = (!credential_id.trim().is_empty()).then(|| {
                        format!(
                            "password:{credential_id}|{}",
                            account_id.as_deref().unwrap_or_default()
                        )
                    });
                    (options, selected, t!("dialog.selectPassword").to_string())
                }
                nyaterm_core::PostLoginSend::Otp { otp_id } => {
                    let options = app
                        .security
                        .otp_entries()
                        .iter()
                        .filter(|entry| entry.has_secret)
                        .map(|entry| {
                            let label = if entry.issuer.is_empty() {
                                entry.username.clone()
                            } else if entry.username.is_empty() {
                                entry.issuer.clone()
                            } else {
                                format!("{} ({})", entry.issuer, entry.username)
                            };
                            NyaSelectOption::new(format!("otp:{}", entry.id), label)
                        })
                        .collect::<Vec<_>>();
                    let selected = (!otp_id.trim().is_empty()).then(|| format!("otp:{otp_id}"));
                    (options, selected, t!("dialog.selectOtp").to_string())
                }
                nyaterm_core::PostLoginSend::Literal(_) => (Vec::new(), None, String::new()),
            };
            if !options.is_empty() {
                let select = login_select(
                    app,
                    LoginSelect::Credential(step_index, candidate_index),
                    credential_key.clone(),
                    options,
                    selected,
                    cx,
                );
                select.update(cx, |select, cx| {
                    select.set_placeholder(placeholder, cx);
                });
                post_login_selects.insert(credential_key, select);
            }
        }
    }

    PostLoginControls {
        fields: app.connection_state.editor_post_login_fields().clone(),
        selects: post_login_selects,
    }
}
