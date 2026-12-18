//! Group selection and preset editing for the port scan window.
//!
//! Everything here is pure: the window renders these helpers and routes clicks
//! back into them, so the add/remove rules are testable without GPUI.

use nyaterm_core::models::port_scan::{
    PortScanGroup, PortScanGroupKind, PortScanSettings, PortSpecError, parse_port_spec,
    port_service_name,
};
use nyaterm_ui::NyaSelectOption;
use rust_i18n::t;

/// Selector label: presets are translated, user groups carry their own name.
pub fn group_label(group: &PortScanGroup) -> String {
    match group {
        PortScanGroup::Builtin(kind) => t!(kind.label_key()).to_string(),
        PortScanGroup::User(user) => user.name.clone(),
    }
}

/// Selector options: the six presets, then the user's own groups.
pub fn group_options(settings: &PortScanSettings) -> Vec<NyaSelectOption> {
    settings
        .groups()
        .iter()
        .map(|group| NyaSelectOption::new(group.id().to_string(), group_label(group)))
        .collect()
}

/// Identity of the selector's contents, so the window can rebuild the options
/// only when the groups or the locale actually changed.
///
/// Preset labels are translation lookups, so the locale stands in for them and
/// this runs on every repaint without touching the catalog; only user names are
/// data that has to be compared.
pub fn groups_fingerprint(settings: &PortScanSettings, locale: &str) -> String {
    let mut fingerprint = String::from(locale);
    for group in settings.groups() {
        fingerprint.push('\u{1f}');
        fingerprint.push_str(group.id());
        if let PortScanGroup::User(user) = &group {
            fingerprint.push('\u{1f}');
            fingerprint.push_str(&user.name);
        }
    }
    fingerprint
}

/// The group an option value stands for.
pub fn group_from_value(value: Option<&str>, settings: &PortScanSettings) -> Option<PortScanGroup> {
    value.and_then(|id| settings.group(id))
}

/// Ports to add from the editor's field. Ports the group already holds are
/// dropped instead of duplicated, so adding `80, 443` twice is harmless.
pub fn ports_to_add(text: &str, current: &[u16]) -> Result<Vec<u16>, PortSpecError> {
    let parsed = parse_port_spec(text)?;
    let added = parsed
        .into_iter()
        .filter(|port| !current.contains(port))
        .collect::<Vec<_>>();
    if added.is_empty() {
        return Err(PortSpecError::Empty);
    }
    Ok(added)
}

/// Add the typed ports, keeping the draft ascending.
pub fn add_ports(ports: &mut Vec<u16>, text: &str) -> Result<(), PortSpecError> {
    let added = ports_to_add(text, ports)?;
    ports.extend(added);
    ports.sort_unstable();
    ports.dedup();
    Ok(())
}

pub fn remove_port(ports: &mut Vec<u16>, port: u16) {
    ports.retain(|existing| *existing != port);
}

/// Restore a preset's shipped ports inside the draft. User groups have no
/// shipped defaults, so the window never offers this for them.
pub fn restore_defaults(ports: &mut Vec<u16>, kind: PortScanGroupKind) {
    *ports = kind.default_ports().to_vec();
}

/// Chip label for one port: the number plus the service it usually belongs to.
pub fn port_label(port: u16) -> String {
    match port_service_name(port) {
        Some(service) => format!("{port} ({service})"),
        None => port.to_string(),
    }
}

/// How many ports the current configuration would probe, for the status line.
/// `All` is the fixed range and `custom` is whatever parses right now, so this
/// never materialises the full-range list during a repaint.
pub fn configured_port_count(settings: &PortScanSettings) -> Result<usize, PortSpecError> {
    match settings.selected() {
        PortScanGroup::Builtin(PortScanGroupKind::All) => Ok(usize::from(u16::MAX)),
        PortScanGroup::Builtin(PortScanGroupKind::Custom) => {
            parse_port_spec(&settings.custom_input).map(|ports| ports.len())
        }
        group => {
            let count = settings.group_ports(group.id()).len();
            if count == 0 {
                Err(PortSpecError::Empty)
            } else {
                Ok(count)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        add_ports, configured_port_count, group_from_value, group_label, group_options,
        groups_fingerprint,
    };
    use nyaterm_core::models::port_scan::{PortScanGroupKind, PortScanSettings, PortSpecError};

    /// Preset labels come from the catalog, and `t!` needs it loaded before the
    /// first lookup. Same helper shape as the other translation-aware tests.
    fn catalog() {
        nyaterm_i18n::preload().expect("catalog");
    }

    #[test]
    fn adding_ports_accumulates_sorts_and_skips_duplicates() {
        let mut ports = vec![443];
        add_ports(&mut ports, "8080, 80-81").expect("valid expression");
        assert_eq!(ports, vec![80, 81, 443, 8080]);

        add_ports(&mut ports, "443, 443").expect_err("nothing new to add");
        assert_eq!(ports, vec![80, 81, 443, 8080]);
    }

    #[test]
    fn an_invalid_expression_leaves_the_draft_untouched() {
        let mut ports = vec![22];
        assert_eq!(
            add_ports(&mut ports, "http"),
            Err(PortSpecError::NotANumber("http".into()))
        );
        assert_eq!(ports, vec![22]);
    }

    #[test]
    fn configured_counts_follow_the_selected_group() {
        let mut settings = PortScanSettings::default();
        assert_eq!(
            configured_port_count(&settings),
            Ok(PortScanGroupKind::Common.default_ports().len())
        );
        settings.select(PortScanGroupKind::All.id());
        assert_eq!(configured_port_count(&settings), Ok(65_535));
        settings.select(PortScanGroupKind::Custom.id());
        assert_eq!(configured_port_count(&settings), Err(PortSpecError::Empty));
        settings.custom_input = "80, 443".into();
        assert_eq!(configured_port_count(&settings), Ok(2));
    }

    #[test]
    fn option_values_map_back_to_their_group() {
        catalog();
        let settings = PortScanSettings::default();
        for kind in PortScanGroupKind::ALL {
            let group = group_from_value(Some(kind.id()), &settings).expect("built-in group");
            assert_eq!(group.id(), kind.id());
        }
        assert_eq!(group_from_value(Some("future"), &settings), None);
        assert_eq!(group_from_value(None, &settings), None);
        assert_eq!(group_options(&settings).len(), PortScanGroupKind::ALL.len());
    }

    #[test]
    fn user_groups_appear_last_and_keep_their_name() {
        catalog();
        let mut settings = PortScanSettings::default();
        settings.add_group("Lab", vec![9000]).expect("valid group");
        assert_eq!(
            group_options(&settings).len(),
            PortScanGroupKind::ALL.len() + 1
        );
        let groups = settings.groups();
        let last = groups.last().expect("the user group is listed last");
        assert_eq!(last.id(), "user_1");
        assert_eq!(group_label(last), "Lab");
        assert_eq!(groups[0].id(), PortScanGroupKind::Common.id());
        assert!(!group_label(&groups[0]).is_empty());
    }

    #[test]
    fn the_fingerprint_changes_only_when_the_selector_should_be_rebuilt() {
        catalog();
        let settings = PortScanSettings::default();
        let baseline = groups_fingerprint(&settings, "en");
        assert_eq!(baseline, groups_fingerprint(&settings, "en"));
        assert_ne!(baseline, groups_fingerprint(&settings, "zh-CN"));

        let mut renamed = settings.clone();
        renamed.add_group("Lab", vec![9000]).expect("valid group");
        assert_ne!(baseline, groups_fingerprint(&renamed, "en"));
    }

    #[test]
    fn chip_labels_name_the_service_when_one_is_known() {
        assert_eq!(super::port_label(22), "22 (ssh)");
        assert_eq!(super::port_label(12_345), "12345");
    }
}
