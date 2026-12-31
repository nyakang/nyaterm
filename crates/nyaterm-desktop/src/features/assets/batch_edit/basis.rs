use super::draft::{AssetBatchEditDraft, BatchEditMode};
use super::fields::{BatchFieldKey, DISPLAY_FIELDS, EDITABLE_FIELDS, FieldBasis};
pub(in crate::features) use nyaterm_core::models::connection_batch::basis::BatchFieldApplicability;
pub(super) use nyaterm_core::models::connection_batch::basis::connection_kind_counts as asset_batch_kind_counts;
use nyaterm_core::models::connection_batch::basis::{self as domain_basis, BatchValueBasis};
use nyaterm_core::models::connection_batch::{ConnectionBatchEdit, ConnectionBatchKind};
use nyaterm_core::models::{ConnectionType, SavedConnection};
use nyaterm_i18n::t;
use std::collections::HashMap;

pub(in crate::features) use nyaterm_connections_gpui::batch_editor::projection::{
    asset_batch_kind_counts_label, batch_field_in_kind, batch_skip_reasons_label,
};
pub(in crate::features) use nyaterm_core::models::connection_batch::fields::{
    batch_kind_value, is_kind_independent, parse_batch_kind,
};
/// Map the draft's uniform value onto the widget's option key. Mixed and
/// inapplicable fields have no selection at all.
pub(super) fn select_initial_value(
    draft: &AssetBatchEditDraft,
    field: BatchFieldKey,
) -> Option<String> {
    if draft.mode(field) == BatchEditMode::Keep && draft.basis(field) != FieldBasis::Uniform {
        return None;
    }
    let value = draft.value(field);
    match field {
        BatchFieldKey::Group => Some(value.to_string()),
        BatchFieldKey::Encoding => Some(if value.is_empty() {
            "global".to_string()
        } else {
            value.to_string()
        }),
        BatchFieldKey::SftpFilenameEncoding => Some(if value.is_empty() {
            "terminal".to_string()
        } else {
            value.to_string()
        }),
        BatchFieldKey::RdpBackend => Some(
            match value {
                "internal" | "auto" => "builtin",
                "active-x" => "windows",
                other => other,
            }
            .to_string(),
        ),
        BatchFieldKey::RdpDisplayMode => Some(
            match value {
                "fixed" | "native" => "fixed",
                _ => "fit-window",
            }
            .to_string(),
        ),
        BatchFieldKey::RdpAudio => Some(
            match value {
                "play_on_local" | "redirect" => "local",
                "play_on_remote" | "resource_only" => "remote",
                other => other,
            }
            .to_string(),
        ),
        // Keep the original reference/default sentinel for display lookup. Empty
        // options are filtered from Set mode; removing a value requires Clear.
        BatchFieldKey::Account
        | BatchFieldKey::Key
        | BatchFieldKey::Otp
        | BatchFieldKey::Proxy
        | BatchFieldKey::ProxyJump
        | BatchFieldKey::TerminalType
        | BatchFieldKey::SftpPipelineDepth => Some(value.to_string()),
        _ if value.is_empty() => None,
        _ => Some(value.to_string()),
    }
}

pub(in crate::features) fn field_display_value(
    connection: &SavedConnection,
    field: BatchFieldKey,
) -> Option<String> {
    match field {
        BatchFieldKey::Host if matches!(connection.config, ConnectionType::Spice { .. }) => {
            match &connection.config {
                ConnectionType::Spice { endpoint, .. } => {
                    Some(endpoint.host.expose_secret().to_owned())
                }
                _ => None,
            }
        }
        BatchFieldKey::SpiceHttpProxy => match &connection.config {
            ConnectionType::Spice { endpoint, .. } => Some(
                endpoint
                    .proxy
                    .as_ref()
                    .map(|p| p.expose_secret().to_owned())
                    .unwrap_or_default(),
            ),
            _ => None,
        },
        BatchFieldKey::Password => Some(match connection.auth.as_ref() {
            Some(auth)
                if auth
                    .password_id
                    .as_deref()
                    .is_some_and(|id| !id.trim().is_empty())
                    || auth.has_password
                    || auth.password.is_some() =>
            {
                t!("assets.batch.passwordSet").to_string()
            }
            _ => t!("assets.batch.passwordUnset").to_string(),
        }),

        _ => nyaterm_core::models::connection_batch::fields::field_display_value(
            nyaterm_ui::icons::DEFAULT_CONNECTION_ICON,
            connection,
            field,
        ),
    }
}
type BatchBasis = (
    HashMap<BatchFieldKey, FieldBasis>,
    HashMap<BatchFieldKey, String>,
    HashMap<BatchFieldKey, bool>,
);

pub(super) fn compute_rdp_field_basis(
    by_id: &HashMap<&str, &SavedConnection>,
    targets: &[(String, ConnectionBatchKind)],
    field: BatchFieldKey,
    edit: &ConnectionBatchEdit,
) -> (FieldBasis, Option<String>, BatchFieldApplicability) {
    let (basis, applicability) = domain_basis::rdp_field_basis_indexed(
        by_id,
        targets,
        crate::features::assets::batch_edit::field_policy::batch_field_rdp_group(field)
            .expect("RDP field"),
        edit,
        |connection| field_display_value(connection, field).expect("RDP field value"),
    );
    let (basis, value) = match basis {
        BatchValueBasis::Inapplicable => (FieldBasis::Inapplicable, None),
        BatchValueBasis::Mixed => (FieldBasis::Mixed, None),
        BatchValueBasis::Uniform(value) => (FieldBasis::Uniform, Some(value)),
    };
    (basis, value, applicability)
}

/// Common fields compare all targets; a protocol scope compares only its original members.
pub(super) fn compute_batch_basis(
    connections: &[SavedConnection],
    ids: &[String],
    target: Option<ConnectionBatchKind>,
) -> BatchBasis {
    let by_id: HashMap<&str, &SavedConnection> = connections
        .iter()
        .map(|connection| (connection.id.as_str(), connection))
        .collect();

    compute_batch_basis_indexed(&by_id, ids, target)
}

pub(super) fn compute_batch_basis_indexed(
    by_id: &HashMap<&str, &SavedConnection>,
    ids: &[String],
    target: Option<ConnectionBatchKind>,
) -> BatchBasis {
    let mut basis = HashMap::new();
    let mut values = HashMap::new();
    let mut bool_values = HashMap::new();

    for field in EDITABLE_FIELDS.into_iter().chain(DISPLAY_FIELDS) {
        if target.map_or(!is_kind_independent(field), |kind| {
            is_kind_independent(field) || !batch_field_in_kind(kind, field)
        }) {
            basis.insert(field, FieldBasis::Inapplicable);
            continue;
        }
        let summary = domain_basis::common_value(ids.iter().filter_map(|id| {
            let connection = by_id.get(id.as_str())?;
            if target
                .is_some_and(|kind| ConnectionBatchKind::from_config(&connection.config) != kind)
            {
                return None;
            }
            Some(field_display_value(connection, field))
        }));

        match summary {
            BatchValueBasis::Inapplicable => {
                basis.insert(field, FieldBasis::Inapplicable);
            }
            BatchValueBasis::Mixed => {
                basis.insert(field, FieldBasis::Mixed);
            }
            BatchValueBasis::Uniform(value) => {
                basis.insert(field, FieldBasis::Uniform);
                if field.is_bool() {
                    bool_values.insert(field, value == "true");
                } else {
                    values.insert(field, value);
                }
            }
        }
    }

    (basis, values, bool_values)
}
