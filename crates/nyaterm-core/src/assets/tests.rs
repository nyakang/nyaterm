use crate::{
    AiExecutionProfile, AssetAccelerator, AssetAcceleratorSnapshot, AssetAcceleratorType,
    AssetDisk, AssetDiskSnapshot, AssetDisplayLabels, AssetFilterKey, AssetMetadata,
    AssetMonitoringCache, AssetSortDirection, AssetSortKey, AssetSortState, AssetStatsSnapshot,
    ConnectionType, Group, RecordAssetMonitoringPatch, SavedConnection,
    build_asset_patch_from_accelerator_snapshot, build_asset_patch_from_stats_snapshot,
    build_asset_records, build_asset_search_text, build_group_path, collect_descendant_group_ids,
    connection_matches_filters, connections_for_asset_group, format_asset_address,
    format_asset_card_address, format_asset_port, get_asset_port, normalize_asset_sort_state,
    sort_asset_records,
};

fn group(id: &str, name: &str, parent: Option<&str>, sort_order: i32) -> Group {
    Group {
        id: id.to_string(),
        name: name.to_string(),
        parent_id: parent.map(ToOwned::to_owned),
        tree_order: None,
        sort_order,
        created_at_ms: None,
        updated_at_ms: None,
    }
}

fn connection(id: &str, name: &str, host: &str, group_id: Option<&str>) -> SavedConnection {
    SavedConnection {
        extensions: Default::default(),
        tags: Vec::new(),
        id: id.to_string(),
        name: name.to_string(),
        config: ConnectionType::Ssh {
            host: host.to_string(),
            port: 22,
            username: "root".to_string(),
            backspace_mode: "del".to_string(),
            ai_execution_profile: AiExecutionProfile::Auto,
            x11_forwarding: false,
            auth_agent_endpoint: None,
            auth_agent_policy: Default::default(),
            agent_forwarding_config: None,
            legacy_agent_forwarding: None,
            encoding: String::new(),
            dynamic_tab_title: false,
        },
        group_id: group_id.map(ToOwned::to_owned),
        description: None,
        tree_order: None,
        sort_order: 0,
        icon: None,
        icon_auto_detect: None,
        auth: None,
        network: None,
        post_login: None,
        recording: None,
        ssh_algorithms: None,
        allow_short_rsa_host_keys: false,
        ssh_compatibility_mode: false,
        ssh_profile: Default::default(),
        terminal_type: None,
        sftp: Default::default(),
        asset: None,
        created_at_ms: None,
        updated_at_ms: None,
        last_used_at_ms: None,
    }
}

#[test]
fn group_paths_and_descendants_tolerate_cycles_and_missing_parents() {
    let groups = vec![
        group("root", "Region", None, 0),
        group("lab", "AI Lab", Some("root"), 0),
        group("a", "A", Some("b"), 1),
        group("b", "B", Some("a"), 2),
        group("orphan", "Orphan", Some("missing"), 3),
    ];
    assert_eq!(
        build_group_path(&groups, Some("lab"))
            .into_iter()
            .map(|item| item.name)
            .collect::<Vec<_>>(),
        ["assets.root", "Region", "AI Lab"]
    );
    assert_eq!(
        build_group_path(&groups, Some("orphan"))
            .into_iter()
            .map(|item| item.name)
            .collect::<Vec<_>>(),
        ["assets.root", "Orphan"]
    );
    assert_eq!(build_group_path(&groups, Some("a")).len(), 3);
    let index = crate::assets::build_group_index(&groups);
    for parent in [
        None,
        Some("lab"),
        Some("orphan"),
        Some("a"),
        Some("missing"),
    ] {
        assert_eq!(
            crate::assets::build_group_path_with_index(&index, parent),
            build_group_path(&groups, parent)
        );
    }
    let descendants = collect_descendant_group_ids(&groups, Some("root"));
    assert_eq!(descendants, ["root".to_string(), "lab".to_string()].into());
}

#[test]
fn selected_group_includes_descendants_and_root_keeps_ungrouped() {
    let groups = vec![
        group("root", "Root", None, 0),
        group("child", "Child", Some("root"), 0),
    ];
    let connections = vec![
        connection("root-host", "Root", "10.0.0.1", Some("root")),
        connection("child-host", "Child", "10.0.0.2", Some("child")),
        connection("loose", "Loose", "10.0.0.3", None),
    ];
    assert_eq!(
        connections_for_asset_group(&connections, &groups, None).len(),
        3
    );
    assert_eq!(
        connections_for_asset_group(&connections, &groups, Some("root"))
            .into_iter()
            .map(|item| item.id.as_str())
            .collect::<Vec<_>>(),
        ["root-host", "child-host"]
    );
}

#[test]
fn filters_combine_with_and_semantics_and_sort_matches_tauri() {
    let groups = vec![];
    let mut gpu = connection("gpu", "node-10", "10.0.0.10", None);
    gpu.asset = Some(AssetMetadata {
        os_name: Some("Ubuntu Linux".to_string()),
        cpu_cores: Some(32),
        memory_bytes: Some(64 * 1024_u64.pow(3)),
        accelerators: Some(vec![AssetAccelerator {
            r#type: AssetAcceleratorType::Gpu,
            vendor: Some("NVIDIA".to_string()),
            model: Some("H100".to_string()),
            count: Some(2),
            memory_bytes: None,
        }]),
        ..AssetMetadata::default()
    });
    gpu.last_used_at_ms = Some(20);
    let mut win = connection("win", "node-2", "10.0.0.2", None);
    win.asset = Some(AssetMetadata {
        os_name: Some("Windows Server".to_string()),
        ..AssetMetadata::default()
    });
    win.last_used_at_ms = Some(10);
    let missing = connection("missing", "node-1", "host", None);

    assert!(connection_matches_filters(
        &gpu,
        &[AssetFilterKey::Linux, AssetFilterKey::Gpu]
    ));
    assert!(!connection_matches_filters(
        &gpu,
        &[AssetFilterKey::Linux, AssetFilterKey::Npu]
    ));

    let labels = AssetDisplayLabels::default();
    let mut records = build_asset_records(&[gpu, win, missing], &groups, "Assets");
    sort_asset_records(
        &mut records,
        Some(AssetSortState {
            key: AssetSortKey::Name,
            direction: AssetSortDirection::Asc,
        }),
        &labels,
    );
    assert_eq!(
        records
            .iter()
            .map(|item| item.connection.name.as_str())
            .collect::<Vec<_>>(),
        ["node-1", "node-2", "node-10"]
    );
    sort_asset_records(
        &mut records,
        Some(AssetSortState {
            key: AssetSortKey::Address,
            direction: AssetSortDirection::Asc,
        }),
        &labels,
    );
    assert_eq!(records[0].connection.id, "win");
    sort_asset_records(
        &mut records,
        Some(AssetSortState {
            key: AssetSortKey::ConnectionTime,
            direction: AssetSortDirection::Desc,
        }),
        &labels,
    );
    assert_eq!(
        records
            .iter()
            .map(|item| item.connection.id.as_str())
            .collect::<Vec<_>>(),
        ["gpu", "win", "missing"]
    );
}

#[test]
fn monitoring_snapshots_merge_per_session_and_accelerator_type() {
    let stats = build_asset_patch_from_stats_snapshot(&AssetStatsSnapshot {
        hostname: "node-01".to_string(),
        os: "Ubuntu Linux".to_string(),
        arch: "x86_64".to_string(),
        cpu_model: "EPYC".to_string(),
        cpu_cores: 32,
        memory_total_bytes: 64 * 1024_u64.pow(3),
        disks: vec![AssetDiskSnapshot {
            device: "/dev/nvme0n1".to_string(),
            mount: "/".to_string(),
            total_bytes: 2 * 1024_u64.pow(4),
        }],
    })
    .expect("stats patch");
    assert_eq!(stats.hostname.as_deref(), Some("node-01"));
    assert_eq!(
        stats
            .disks
            .as_ref()
            .and_then(|items| items.first())
            .and_then(|disk: &AssetDisk| disk.count),
        Some(1)
    );

    let gpu = build_asset_patch_from_accelerator_snapshot(
        AssetAcceleratorType::Gpu,
        "NVIDIA",
        true,
        &[
            AssetAcceleratorSnapshot {
                vendor: String::new(),
                model: "H100".to_string(),
                memory_total_mb: 80 * 1024,
            },
            AssetAcceleratorSnapshot {
                vendor: String::new(),
                model: "H100".to_string(),
                memory_total_mb: 80 * 1024,
            },
        ],
    )
    .expect("gpu patch");
    assert_eq!(
        gpu.accelerators
            .as_ref()
            .and_then(|items| items.first())
            .and_then(|item| item.count),
        Some(2)
    );

    let mut cache = AssetMonitoringCache::new();
    assert!(cache.record(RecordAssetMonitoringPatch {
        source_session_id: "s1",
        target_session_id: "s1",
        connection_id: "c1",
        patch: Some(stats)
    }));
    assert!(cache.record(RecordAssetMonitoringPatch {
        source_session_id: "s1",
        target_session_id: "s1",
        connection_id: "c1",
        patch: Some(gpu)
    }));
    let entry = cache.take("s1").expect("cached patch");
    assert_eq!(entry.connection_id, "c1");
    assert_eq!(entry.last_asset_patch.hostname.as_deref(), Some("node-01"));
    assert_eq!(
        entry.last_asset_patch.accelerators.as_ref().map(Vec::len),
        Some(1)
    );

    assert!(!cache.record(RecordAssetMonitoringPatch {
        source_session_id: "old",
        target_session_id: "new",
        connection_id: "c2",
        patch: Some(AssetMetadata::default())
    }));
}

#[test]
fn port_formatting_search_and_sorting_cover_all_protocol_families() {
    let labels = AssetDisplayLabels::default();

    let mut ssh_custom = connection("ssh-custom", "SSH Custom", "10.0.0.10", None);
    if let ConnectionType::Ssh { port, .. } = &mut ssh_custom.config {
        *port = 2222;
    }
    let ipv6_ssh = connection("ssh-v6", "SSH IPv6", "2001:db8::1", None);

    let rdp: SavedConnection = serde_json::from_value(serde_json::json!({
        "id": "rdp", "name": "Windows Host", "type": "rdp", "host": "10.0.0.20", "port": 3389,
    }))
    .unwrap();
    let spice_dual: SavedConnection = serde_json::from_value(serde_json::json!({
        "id": "spice-dual", "name": "PVE VM", "type": "spice",
        "endpoint": { "host": "10.0.0.30", "port": 5900, "tls_port": 5901 },
    }))
    .unwrap();
    let spice_none: SavedConnection = serde_json::from_value(serde_json::json!({
        "id": "spice-none", "name": "SPICE Empty", "type": "spice",
        "endpoint": { "host": "10.0.0.31", "port": null, "tls_port": null },
    }))
    .unwrap();
    let browser_https: SavedConnection = serde_json::from_value(serde_json::json!({
        "id": "web-default", "name": "BMC", "type": "browser", "url": "https://bmc.example.test/ui",
    }))
    .unwrap();
    let browser_custom: SavedConnection = serde_json::from_value(serde_json::json!({
        "id": "web-custom", "name": "Proxmox", "type": "browser", "url": "https://10.0.0.40:8006/",
    }))
    .unwrap();
    let adb_tcp: SavedConnection = serde_json::from_value(serde_json::json!({
        "id": "adb-tcp", "name": "Android TV", "type": "adb",
        "device": { "kind": "tcp", "host": "192.168.1.50", "port": 5555 },
    }))
    .unwrap();
    let adb_usb: SavedConnection = serde_json::from_value(serde_json::json!({
        "id": "adb-usb", "name": "Pixel", "type": "adb",
        "device": { "kind": "usb", "serial": "emulator-5554" },
    }))
    .unwrap();
    let serial: SavedConnection = serde_json::from_value(serde_json::json!({
        "id": "serial", "name": "Switch Console", "type": "serial", "port_name": "COM3",
    }))
    .unwrap();
    let local: SavedConnection = serde_json::from_value(serde_json::json!({
        "id": "local", "name": "Local Shell", "type": "local_terminal",
    }))
    .unwrap();

    assert_eq!(format_asset_port(&ssh_custom, &labels), "2222");
    assert_eq!(
        format_asset_card_address(&ssh_custom, &labels),
        "10.0.0.10:2222"
    );
    assert_eq!(
        format_asset_card_address(&ipv6_ssh, &labels),
        "[2001:db8::1]:22"
    );
    assert_eq!(format_asset_port(&rdp, &labels), "3389");
    assert_eq!(format_asset_port(&spice_dual, &labels), "5900 / 5901");
    assert_eq!(get_asset_port(&spice_dual), Some(5901));
    assert_eq!(format_asset_port(&spice_none, &labels), "-");
    assert_eq!(format_asset_port(&browser_https, &labels), "443");
    assert_eq!(format_asset_port(&browser_custom, &labels), "8006");
    assert_eq!(format_asset_address(&adb_tcp, &labels), "192.168.1.50");
    assert_eq!(format_asset_port(&adb_tcp, &labels), "5555");
    assert_eq!(
        format_asset_card_address(&adb_tcp, &labels),
        "192.168.1.50:5555"
    );
    assert_eq!(format_asset_address(&adb_usb, &labels), "emulator-5554");
    assert_eq!(format_asset_port(&adb_usb, &labels), "-");
    assert_eq!(format_asset_address(&serial, &labels), "COM3");
    assert_eq!(format_asset_port(&serial, &labels), "-");
    assert_eq!(format_asset_card_address(&serial, &labels), "COM3");
    assert_eq!(format_asset_port(&local, &labels), "-");
    assert_eq!(format_asset_card_address(&local, &labels), "Local");

    let ssh_search = build_asset_search_text(&ssh_custom, "Assets");
    assert!(ssh_search.contains("2222"));
    assert!(ssh_search.contains("10.0.0.10:2222"));
    let web_search = build_asset_search_text(&browser_custom, "Assets");
    assert!(web_search.contains("8006"));
    assert!(web_search.contains("10.0.0.40:8006"));

    assert_eq!(
        normalize_asset_sort_state(Some("port"), Some("desc")),
        Some(AssetSortState {
            key: AssetSortKey::Port,
            direction: AssetSortDirection::Desc,
        })
    );

    let mut records = build_asset_records(
        &[local, rdp, ssh_custom, browser_https, serial, adb_tcp],
        &[],
        "Assets",
    );
    sort_asset_records(
        &mut records,
        Some(AssetSortState {
            key: AssetSortKey::Port,
            direction: AssetSortDirection::Asc,
        }),
        &labels,
    );
    assert_eq!(
        records
            .iter()
            .map(|item| item.connection.id.as_str())
            .collect::<Vec<_>>(),
        [
            "web-default",
            "ssh-custom",
            "rdp",
            "adb-tcp",
            "local",
            "serial"
        ]
    );

    sort_asset_records(
        &mut records,
        Some(AssetSortState {
            key: AssetSortKey::Port,
            direction: AssetSortDirection::Desc,
        }),
        &labels,
    );
    assert_eq!(
        records
            .iter()
            .map(|item| item.connection.id.as_str())
            .collect::<Vec<_>>(),
        [
            "adb-tcp",
            "rdp",
            "ssh-custom",
            "web-default",
            "local",
            "serial"
        ]
    );
}

#[test]
fn accelerator_formatting_deduplicates_repeated_vendor_prefix() {
    let labels = AssetDisplayLabels::default();
    let devices = vec![
        AssetAccelerator {
            r#type: AssetAcceleratorType::Gpu,
            vendor: Some("NVIDIA".to_string()),
            model: Some("NVIDIA GeForce RTX 3060".to_string()),
            count: Some(4),
            memory_bytes: Some(12 * 1024_u64.pow(3)),
        },
        AssetAccelerator {
            r#type: AssetAcceleratorType::Npu,
            vendor: Some("Huawei".to_string()),
            model: Some("310P3".to_string()),
            count: Some(2),
            memory_bytes: Some(21 * 1024_u64.pow(3)),
        },
        AssetAccelerator {
            r#type: AssetAcceleratorType::Npu,
            vendor: Some("Huawei".to_string()),
            model: Some("huawei Ascend 910B".to_string()),
            count: Some(1),
            memory_bytes: None,
        },
    ];
    assert_eq!(
        crate::format_accelerators(Some(&devices), &labels, None),
        "NVIDIA GeForce RTX 3060 12 GiB × 4, Huawei 310P3 21 GiB × 2, huawei Ascend 910B"
    );
}

#[test]
fn relative_group_path_strips_root_or_selected_prefix() {
    assert_eq!(crate::relative_group_path_label("资产", "资产"), "");
    assert_eq!(
        crate::relative_group_path_label("资产 / 南京讯思雅", "资产"),
        "南京讯思雅"
    );
    assert_eq!(
        crate::relative_group_path_label("资产 / 南京讯思雅 / 算法", "资产 / 南京讯思雅"),
        "算法"
    );
    assert_eq!(
        crate::relative_group_path_label("资产 / 南京讯思雅", "资产 / 南京讯思雅"),
        ""
    );
}
