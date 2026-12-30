use super::{
    ConnectionType, SessionImportNoticeKind,
    mobaxterm::parse_mobaxterm_content_with_passwords,
    nyaterm_json::parse_nyaterm_json_content,
    prepare_session_import, read_file_limited,
    windterm::{parse_windterm_content, parse_windterm_target},
    xshell::parse_xsh_content,
};
use crate::{ConnectionPasswordSource, ConnectionUsernameSource, SerialFlowControl};

const PUBLIC_SAMPLE_JSON: &str =
    include_str!("../../../../docs-site/static/examples/session-import-sample.json");

// Keep the original sample to verify compatibility independently of documentation updates.
const SAMPLE_JSON: &str = r#"
{
  "version": 1,
  "passwords": [
    { "ref": "prod-root-password", "name": "Prod root password", "password": "replace-me" }
  ],
  "ssh_keys": [
    {
      "ref": "ops-ed25519",
      "name": "Ops ED25519",
      "private_key": "-----BEGIN OPENSSH PRIVATE KEY-----\n...\n-----END OPENSSH PRIVATE KEY-----",
      "passphrase": "optional-passphrase"
    }
  ],
  "groups": [
    { "path": ["Production"] },
    { "path": ["Production", "Web"] },
    { "path": ["Lab"] }
  ],
  "sessions": [
    {
      "name": "Prod web direct password",
      "type": "ssh",
      "group_path": ["Production", "Web"],
      "host": "web-01.example.com",
      "port": 22,
      "username": "deploy",
      "auth": { "mode": "password", "password": "replace-me" }
    },
    {
      "name": "Prod db saved password",
      "type": "ssh",
      "group_path": ["Production", "Database"],
      "host": "db-01.example.com",
      "username": "root",
      "auth": { "mode": "password", "password_ref": "prod-root-password" }
    },
    {
      "name": "Bastion saved key",
      "type": "ssh",
      "group_path": ["Production"],
      "host": "bastion.example.com",
      "username": "ops",
      "auth": { "mode": "key", "key_ref": "ops-ed25519" }
    },
    {
      "name": "Lab router",
      "type": "telnet",
      "group_path": ["Lab"],
      "host": "192.168.10.1",
      "port": 23,
      "backspace_mode": "del"
    },
    {
      "name": "USB console",
      "type": "serial",
      "group_path": ["Lab"],
      "port_name": "COM3",
      "baud_rate": 115200,
      "data_bits": 8,
      "parity": "none",
      "stop_bits": "1",
      "disable_raw_colors": true,
      "backspace_mode": "ctrl_h"
    },
    {
      "name": "Local PowerShell",
      "type": "local_terminal",
      "shell_path": "pwsh.exe",
      "shell_args": "-NoLogo",
      "working_dir": "C:\\Users\\me"
    }
  ]
}
"#;

#[test]
fn xshell_session_parser_preserves_group_and_key_auth() {
    let session = parse_xsh_content(
        r#"
[CONNECTION]
Protocol=SSH
Host=web.example.com
Port=2222

[CONNECTION:AUTHENTICATION]
UserName=deploy
UserKey=C:\keys\deploy.key
"#,
        "Xshell/Sessions/Production/Web/prod.xsh",
    )
    .expect("parse Xshell session");

    assert_eq!(session.name, "prod");
    assert_eq!(session.host, "web.example.com");
    assert_eq!(session.port, 2222);
    assert_eq!(session.username, "deploy");
    assert_eq!(session.auth_type, "key");
    assert_eq!(
        session.group_path,
        Some(vec!["Production".to_string(), "Web".to_string()])
    );
}

#[test]
fn xshell_sessions_outside_any_folder_import_without_a_group() {
    let content = "[CONNECTION]\nProtocol=SSH\nHost=web.example.com\n";
    let group_path = |entry_path| {
        parse_xsh_content(content, entry_path)
            .expect("parse Xshell session")
            .group_path
    };

    assert_eq!(group_path("Xshell/Sessions/prod.xsh"), None);
    assert_eq!(group_path("Xshell/prod.xsh"), None);
    assert_eq!(group_path("prod.xsh"), None);
    // Only the exact root folder is dropped, not a folder whose name starts the same way.
    assert_eq!(
        group_path("Xshell/Sessions-old/prod.xsh"),
        Some(vec!["Sessions-old".to_string()])
    );
    assert_eq!(
        group_path("Xshell/Sessions/Sessions/prod.xsh"),
        Some(vec!["Sessions".to_string()])
    );
}

#[test]
fn mobaxterm_import_reads_every_bookmark_section_with_nested_groups() {
    let content = r#"
[Bookmarks]
SubRep=
ImgNum=1
Root web=#109#0%web.example.com%2222%deploy%

[Bookmarks_1]
SubRep=Lab
ImgNum=2
Lab desktop=#91#4%rdp.example.com%3389%[rdp-login]%

[Bookmarks_2]
SubRep=Lab\Prod
ImgNum=3
Prod console=#98#1%telnet.example.com%23%netops%

[Bookmarks_3]
SubRep=Empty
ImgNum=4
"#;

    let imported = parse_mobaxterm_content_with_passwords(content, None);

    assert_eq!(imported.connections.len(), 3);
    assert_eq!(imported.connections[0].name, "Root web");
    assert_eq!(imported.connections[0].group_path, None);
    assert_eq!(imported.connections[0].sort_order, 0);
    assert_eq!(
        imported.connections[1].group_path,
        Some(vec!["Lab".to_string()])
    );
    assert_eq!(imported.connections[1].sort_order, 1);
    assert_eq!(
        imported.connections[2].group_path,
        Some(vec!["Lab".to_string(), "Prod".to_string()])
    );
    assert_eq!(imported.connections[2].sort_order, 2);

    assert!(matches!(
        &imported.connections[0].config,
        ConnectionType::Ssh { host, port: 2222, username, .. }
            if host == "web.example.com" && username == "deploy"
    ));
    assert!(matches!(
        &imported.connections[1].config,
        ConnectionType::Rdp { host, port: 3389, username, .. }
            if host == "rdp.example.com" && username == "rdp-login"
    ));
    assert!(matches!(
        &imported.connections[2].config,
        ConnectionType::Telnet { host, port: 23, username, .. }
            if host == "telnet.example.com" && username == "netops"
    ));

    // Folders are kept even when their section holds no sessions.
    assert!(imported.groups.contains(&vec!["Lab".to_string()]));
    assert!(
        imported
            .groups
            .contains(&vec!["Lab".to_string(), "Prod".to_string()])
    );
    assert!(imported.groups.contains(&vec!["Empty".to_string()]));
}

#[test]
fn mobaxterm_import_maps_serial_and_skips_unsupported_session_types() {
    let content = r#"
[Bookmarks]
SubRep=
Serial console=#131#8%0%115200%3%0%0%1%2%COM3  (synthetic port)#SyntheticFont%12%0
Ftp site=#130#6%files.example.com%

[Bookmarks_1]
SubRep=Supported
Ssh host=#109#0%ssh.example.com%22%ops%
"#;

    let imported = parse_mobaxterm_content_with_passwords(content, None);

    assert_eq!(imported.connections.len(), 2);
    assert_eq!(imported.connections[0].name, "Serial console");
    assert!(imported.connections[0].auth.is_none());
    assert!(matches!(
        &imported.connections[0].config,
        ConnectionType::Serial { port_name, .. } if port_name == "COM3"
    ));
    assert_eq!(imported.connections[1].name, "Ssh host");
    assert_eq!(
        imported.connections[1].group_path,
        Some(vec!["Supported".to_string()])
    );
    assert!(imported.notices.iter().any(|notice| {
        notice.session_name == "Ftp site"
            && notice.kind == SessionImportNoticeKind::SkippedUnsupportedType
    }));
    assert!(imported.notices.iter().any(|notice| {
        notice.session_name == "Serial console"
            && notice.kind == SessionImportNoticeKind::SerialSettingsDefaulted
    }));
}

#[test]
fn mobaxterm_import_maps_serial_defaults_without_credentials() {
    let content = r#"
[Bookmarks]
SubRep=
Serial console=#131#8%0%115200%3%0%0%1%2%COM3  (synthetic port)#SyntheticFont%12%0
"#;
    let passwords = "Serial console(com-user) = synthetic-secret\n";

    let imported = parse_mobaxterm_content_with_passwords(content, Some(passwords));

    assert_eq!(imported.connections.len(), 1);
    assert!(imported.passwords.is_empty());
    assert!(imported.connections[0].auth.is_none());
    assert!(matches!(
        &imported.connections[0].config,
        ConnectionType::Serial {
            port_name,
            baud_rate,
            data_bits,
            parity,
            flow_control,
            stop_bits,
            backspace_mode,
            ..
        } if port_name == "COM3"
            && *baud_rate == 115_200
            && *data_bits == 8
            && parity == "none"
            && *flow_control == SerialFlowControl::None
            && stop_bits == "1"
            && backspace_mode == "ctrl_h"
    ));
    assert!(imported.notices.iter().any(|notice| {
        notice.session_name == "Serial console"
            && notice.kind == SessionImportNoticeKind::SerialSettingsDefaulted
    }));
}

#[test]
fn mobaxterm_import_maps_vnc_session_fields() {
    let content = r#"
[Bookmarks]
SubRep=
VNC desktop=#128#5%vnc.example.com%5900%-1%0%%%%%-1%0%0%%0%%1080%%%0#SyntheticFont%12%0
VNC with user=#128#5%vnc-user.example.com%5901%vnc-user%0
"#;

    let imported = parse_mobaxterm_content_with_passwords(content, None);

    assert_eq!(imported.connections.len(), 2);
    assert!(matches!(
        &imported.connections[0].config,
        ConnectionType::Vnc { username, host, port, shared, view_only, .. }
            if username.is_empty()
                && host == "vnc.example.com"
                && *port == 5900
                && *shared
                && !*view_only
    ));
    assert!(matches!(
        &imported.connections[1].config,
        ConnectionType::Vnc { username, host, port, .. }
            if username == "vnc-user" && host == "vnc-user.example.com" && *port == 5901
    ));
    assert_eq!(
        imported
            .notices
            .iter()
            .filter(|notice| notice.kind == SessionImportNoticeKind::VncSettingsDefaulted)
            .count(),
        2
    );
}

#[test]
fn mobaxterm_import_reports_skipped_entries_with_names_and_reasons() {
    let content = r#"
[Bookmarks]
SubRep=
Malformed=not-a-session
Vnc broken=#128#5%%5900%-1%0
Serial broken=#131#8%0%115200%3%0%0%1%2%#SyntheticFont
Ftp site=#130#6%files.example.com%
Valid telnet=#98#1%telnet.example.com%23%netops%
"#;

    let imported = parse_mobaxterm_content_with_passwords(content, None);

    assert_eq!(imported.connections.len(), 1);
    assert_eq!(imported.connections[0].name, "Valid telnet");

    let kinds: Vec<(&str, SessionImportNoticeKind)> = imported
        .notices
        .iter()
        .map(|notice| (notice.session_name.as_str(), notice.kind))
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("Malformed", SessionImportNoticeKind::SkippedMalformedEntry),
            (
                "Vnc broken",
                SessionImportNoticeKind::SkippedMissingEndpoint
            ),
            (
                "Serial broken",
                SessionImportNoticeKind::SkippedMissingSerialPort
            ),
            ("Ftp site", SessionImportNoticeKind::SkippedUnsupportedType),
        ]
    );
    assert_eq!(
        imported
            .notices
            .iter()
            .filter(|notice| notice.kind.is_skipped())
            .count(),
        4
    );
}

#[test]
fn mobaxterm_stored_passwords_link_accounts_by_login_and_host() {
    let content = r#"
[Bookmarks]
SubRep=
Ssh by reference=#109#0%ssh-a.example.com%22%[cred-a]%
Ssh unmatched=#109#0%ssh-c.example.com%22%other-user%

[Bookmarks_1]
SubRep=Desktops
Rdp by host=#91#4%rdp-b.example.com%3389%[rdp-b.example.com]%
"#;
    let passwords = r#"
cred-a(actual-user) = synthetic-secret-1
rdp-b.example.com(actual-rdp-user) = synthetic-secret-2
malformed line without separator
empty(ignored) =
"#;

    let imported = parse_mobaxterm_content_with_passwords(content, Some(passwords));

    assert_eq!(imported.connections.len(), 3);
    assert_eq!(imported.passwords.len(), 2);

    let linked: Vec<_> = imported
        .connections
        .iter()
        .filter_map(|connection| connection.auth.as_ref()?.account_id.clone())
        .collect();
    assert_eq!(linked.len(), 2);

    let ssh = &imported.connections[0];
    assert!(matches!(
        &ssh.config,
        ConnectionType::Ssh { username, .. } if username == "actual-user"
    ));
    let accounts = ssh.auth.as_ref().expect("ssh auth");
    assert_eq!(
        accounts.password_source,
        Some(ConnectionPasswordSource::Account)
    );
    assert_eq!(
        accounts.username_source,
        Some(ConnectionUsernameSource::Account)
    );
    assert_eq!(accounts.account_id, accounts.password_id);

    let rdp = &imported.connections[2];
    assert!(matches!(
        &rdp.config,
        ConnectionType::Rdp { username, .. } if username == "actual-rdp-user"
    ));
    assert_eq!(
        imported.connections[1]
            .auth
            .as_ref()
            .and_then(|auth| auth.account_id.clone()),
        None
    );
    assert!(matches!(
        &imported.connections[1].config,
        ConnectionType::Ssh { username, .. } if username == "other-user"
    ));
}

#[test]
fn mobaxterm_import_without_passwords_file_links_nothing() {
    let content = r#"
[Bookmarks]
SubRep=
Ssh host=#109#0%ssh.example.com%22%ops%
"#;

    let imported = parse_mobaxterm_content_with_passwords(content, None);

    assert!(imported.passwords.is_empty());
    let auth = imported.connections[0].auth.as_ref().expect("auth");
    assert_eq!(auth.account_id, None);
    assert_eq!(auth.password_id, None);
    assert_eq!(auth.mode, "password");
}

#[test]
fn mobaxterm_default_username_never_claims_stored_password() {
    let content = r#"
[Bookmarks]
SubRep=
No user=#109#0%ssh.example.com%22%
"#;
    let passwords = "root(actual-user) = synthetic-secret\n";

    let imported = parse_mobaxterm_content_with_passwords(content, Some(passwords));

    assert!(imported.passwords.is_empty());
    assert!(matches!(
        &imported.connections[0].config,
        ConnectionType::Ssh { username, .. } if username == "root"
    ));
    assert_eq!(
        imported.connections[0]
            .auth
            .as_ref()
            .and_then(|auth| auth.account_id.clone()),
        None
    );
}

#[test]
fn windterm_import_splits_user_at_host_targets() {
    let sessions = parse_windterm_content(
        r#"
[
  {
    "session.protocol": "SSH",
    "session.target": "deploy@192.168.1.10",
    "session.label": "Prod web",
    "session.port": 2222
  }
]
"#,
    )
    .expect("parse windterm sessions");

    assert_eq!(sessions.connections.len(), 1);
    assert_eq!(sessions.connections[0].name, "Prod web");
    assert!(
        matches!(&sessions.connections[0].config, ConnectionType::Ssh { host, username, port: 2222, .. } if host == "192.168.1.10" && username == "deploy")
    );
}

#[test]
fn windterm_import_defaults_username_when_target_has_no_user() {
    let sessions = parse_windterm_content(
        r#"
[
  {
    "session.protocol": "SSH",
    "session.target": "192.168.1.10"
  }
]
"#,
    )
    .expect("parse windterm sessions");

    assert_eq!(sessions.connections.len(), 1);
    assert!(
        matches!(&sessions.connections[0].config, ConnectionType::Ssh { host, username, .. } if host == "192.168.1.10" && username == "root")
    );
}

#[test]
fn windterm_target_rejects_empty_user_or_host_splits() {
    assert_eq!(
        parse_windterm_target("@192.168.1.10"),
        ("@192.168.1.10".to_string(), "root".to_string())
    );
    assert_eq!(
        parse_windterm_target("deploy@"),
        ("deploy@".to_string(), "root".to_string())
    );
}

#[test]
fn windterm_target_splits_on_last_at_symbol() {
    assert_eq!(
        parse_windterm_target("ops@team@example.com"),
        ("example.com".to_string(), "ops@team".to_string())
    );
}

#[test]
fn limited_reader_rejects_oversized_files() {
    let dir = crate::test_support::TestTempDir::new("nyaterm-session-import-limit");
    std::fs::create_dir_all(dir.path()).expect("create limit directory");
    let path = dir.join("large.json");
    std::fs::write(&path, b"12345").expect("write oversized file");

    let error = read_file_limited(path.to_str().expect("utf8 path"), "test import file", 4)
        .expect_err("oversized file should fail");

    assert!(error.to_string().contains("exceeds"));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn published_nyaterm_json_sample_imports_accounts_and_optional_settings() {
    let prepared = parse_nyaterm_json_content(PUBLIC_SAMPLE_JSON).expect("parse published sample");

    assert_eq!(prepared.connections.len(), 8);
    assert_eq!(prepared.passwords.len(), 1);
    let account = &prepared.passwords[0];
    assert_eq!(account.username, "root");

    let legacy_auth = prepared.connections[1].auth.as_ref().unwrap();
    assert_eq!(
        legacy_auth.password_id.as_deref(),
        Some(account.id.as_str())
    );

    for (index, source, password) in [
        (6, ConnectionPasswordSource::Account, None),
        (
            7,
            ConnectionPasswordSource::Connection,
            Some("replace-with-connection-password"),
        ),
    ] {
        let connection = &prepared.connections[index];
        let auth = connection.auth.as_ref().unwrap();
        assert_eq!(auth.account_id.as_deref(), Some(account.id.as_str()));
        assert_eq!(auth.password_source, Some(source));
        assert_eq!(auth.password.as_deref(), password);
        assert_eq!(connection.saved.as_ref().unwrap().auth.as_ref(), Some(auth));
    }

    let web = prepared.connections[0].saved.as_ref().unwrap();
    assert_eq!(web.tags, ["production", "web"]);
    assert_eq!(
        web.description.as_deref(),
        Some("Direct connection password without a saved account")
    );
    assert!(matches!(
        &prepared.connections[3].saved.as_ref().unwrap().config,
        ConnectionType::Telnet {
            keep_alive_interval_secs: 30,
            ..
        }
    ));
    assert!(matches!(
        &prepared.connections[4].saved.as_ref().unwrap().config,
        ConnectionType::Serial {
            flow_control: SerialFlowControl::None,
            ..
        }
    ));
    assert!(matches!(
        &prepared.connections[5].saved.as_ref().unwrap().config,
        ConnectionType::LocalTerminal { shell_args, .. } if shell_args == "-NoLogo"
    ));
}

#[test]
fn nyaterm_json_sample_import_prepares_supported_shapes() {
    let prepared = parse_nyaterm_json_content(SAMPLE_JSON).expect("parse sample");

    assert_eq!(prepared.groups.len(), 3);
    assert_eq!(prepared.passwords.len(), 1);
    assert_eq!(prepared.ssh_keys.len(), 1);
    assert_eq!(prepared.connections.len(), 6);
    assert_eq!(
        prepared.passwords[0].password.as_deref(),
        Some("replace-me")
    );
    assert_eq!(
        prepared.ssh_keys[0].key.as_deref(),
        Some("-----BEGIN OPENSSH PRIVATE KEY-----\n...\n-----END OPENSSH PRIVATE KEY-----")
    );

    let direct_auth = prepared.connections[0].auth.as_ref().expect("direct auth");
    assert_eq!(direct_auth.mode, "password");
    assert!(direct_auth.password_id.is_none());
    assert_eq!(direct_auth.password.as_deref(), Some("replace-me"));

    let saved_password_auth = prepared.connections[1]
        .auth
        .as_ref()
        .expect("saved password auth");
    assert_eq!(saved_password_auth.mode, "password");
    assert!(saved_password_auth.password_id.is_some());
    assert!(saved_password_auth.password.is_none());

    let key_auth = prepared.connections[2].auth.as_ref().expect("key auth");
    assert_eq!(key_auth.mode, "key");
    assert!(key_auth.key_id.is_some());

    assert!(matches!(
        &prepared.connections[4].config,
        ConnectionType::Serial {
            disable_raw_colors: true,
            ..
        }
    ));
    let local_config = &prepared.connections[5].config;
    assert!(matches!(
        local_config,
        ConnectionType::LocalTerminal {
            shell_path,
            shell_args,
            ..
        } if shell_path == "pwsh.exe" && shell_args == "-NoLogo"
    ));
}

#[test]
fn nyaterm_json_rejects_duplicate_password_refs() {
    let json = r#"
{
  "version": 1,
  "passwords": [
    { "ref": "dup", "name": "One", "password": "a" },
    { "ref": "dup", "name": "Two", "password": "b" }
  ],
  "sessions": []
}
"#;

    let error = parse_nyaterm_json_content(json).unwrap_err();
    assert!(error.to_string().contains("Duplicate password ref"));
}

#[test]
fn nyaterm_json_rejects_missing_password_refs() {
    let json = r#"
{
  "version": 1,
  "sessions": [
    {
      "name": "Missing password",
      "type": "ssh",
      "host": "example.com",
      "username": "root",
      "auth": { "mode": "password", "password_ref": "missing" }
    }
  ]
}
"#;

    let error = parse_nyaterm_json_content(json).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("password_ref 'missing' was not found")
    );
}

#[test]
fn nyaterm_json_rejects_invalid_ports() {
    let json = r#"
{
  "version": 1,
  "sessions": [
    {
      "name": "Bad port",
      "type": "ssh",
      "host": "example.com",
      "port": 0,
      "username": "root",
      "auth": { "mode": "none" }
    }
  ]
}
"#;

    let error = parse_nyaterm_json_content(json).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("port must be between 1 and 65535")
    );
}

#[test]
fn securecrt_import_prepares_xml_sessions_with_groups() {
    let dir = temp_import_dir("securecrt");
    let import_path = dir.join("sessions.xml");
    std::fs::write(
        &import_path,
        r#"
<?xml version="1.0" encoding="UTF-8"?>
<key name="Sessions">
  <key name="Production">
    <key name="Web">
      <key name="Prod web">
        <string name="Hostname">web.example.com</string>
        <dword name="Port">2200</dword>
        <string name="Username">deploy</string>
        <string name="Protocol Name">SSH2</string>
      </key>
    </key>
  </key>
</key>
"#,
    )
    .expect("write SecureCRT XML");
    let prepared = prepare_session_import(&import_path).expect("prepare SecureCRT");

    assert_eq!(prepared.connections.len(), 1);
    let connection = prepared
        .connections
        .iter()
        .find(|connection| connection.name == "Prod web")
        .expect("SecureCRT connection");
    assert!(matches!(
        &connection.config,
        ConnectionType::Ssh { host, port, username, .. }
            if host == "web.example.com" && *port == 2200 && username == "deploy"
    ));
    assert_eq!(
        connection.group_path.as_deref(),
        Some(["Production".to_string(), "Web".to_string()].as_slice())
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn finalshell_import_accepts_conn_directory() {
    let dir = temp_import_dir("finalshell");
    let conn_dir = dir.join("conn");
    let nested = conn_dir.join("prod");
    std::fs::create_dir_all(&nested).expect("create FinalShell conn dir");
    std::fs::write(
        nested.join("folder.json"),
        r#"{"id":"folder-prod","name":"Production","parent_id":"root","delete_time":0}"#,
    )
    .expect("write FinalShell folder");
    std::fs::write(
            nested.join("prod_connect_config.json"),
            r#"{"name":"Prod shell","host":"prod.example.com","port":2222,"user_name":"ops","parent_id":"folder-prod","conection_type":100,"description":"primary","delete_time":0}"#,
        )
        .expect("write FinalShell connection");
    let prepared = prepare_session_import(&conn_dir).expect("prepare FinalShell");

    assert_eq!(prepared.connections.len(), 1);
    let connection = prepared
        .connections
        .iter()
        .find(|connection| connection.name == "Prod shell")
        .expect("FinalShell connection");
    assert_eq!(connection.description.as_deref(), Some("primary"));
    assert_eq!(
        connection.group_path.as_deref(),
        Some(["Production".to_string()].as_slice())
    );
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn electerm_json_imports_bookmarks_with_groups() {
    let dir = temp_import_dir("electerm");
    let import_path = dir.join("bookmarks.json");
    std::fs::write(
        &import_path,
        r#"
{
  "bookmarkGroups": [
    { "id": "root", "title": "Production", "bookmarkIds": ["web"], "bookmarkGroupIds": [] }
  ],
  "bookmarks": [
    {
      "id": "web",
      "title": "Web",
      "host": "web.example.com",
      "username": "deploy",
      "authType": "password",
      "port": 2200,
      "type": "ssh"
    }
  ]
}
"#,
    )
    .expect("write Electerm bookmarks");
    let prepared = prepare_session_import(&import_path).expect("prepare Electerm");

    assert_eq!(prepared.connections.len(), 1);
    let connection = prepared
        .connections
        .iter()
        .find(|connection| connection.name == "Web")
        .expect("Electerm connection");
    assert!(matches!(
        &connection.config,
        ConnectionType::Ssh { host, port, username, .. }
            if host == "web.example.com" && *port == 2200 && username == "deploy"
    ));
    assert_eq!(
        connection.auth.as_ref().map(|auth| auth.mode.as_str()),
        Some("password")
    );
    assert_eq!(
        connection.group_path.as_deref(),
        Some(["Production".to_string()].as_slice())
    );
    std::fs::remove_dir_all(dir).ok();
}

fn temp_import_dir(label: &str) -> crate::test_support::TestTempDir {
    let dir = crate::test_support::TestTempDir::new(&format!("nyaterm-session-import-{label}"));
    std::fs::create_dir_all(dir.path()).expect("create import directory");
    dir
}

#[test]
fn nyaterm_json_retains_pipeline_shared_icons_and_future_connection_fields() {
    let prepared = parse_nyaterm_json_content(r#"{"version":1,"custom_icons":[{"id":"custom-icon-test","name":"test","data_url":"data:image/png;base64,AA==","created_at_ms":1,"updated_at_ms":1}],"sessions":[{"name":"test","type":"ssh","host":"example.com","sftp":{"pipeline_depth":16},"icon":"custom-icon-test","future":{"enabled":true}}]}"#).unwrap();
    assert_eq!(prepared.custom_icons.len(), 1);
    let saved = prepared.connections[0].saved.as_ref().unwrap();
    assert_eq!(saved.sftp.pipeline_depth, Some(16));
    assert_eq!(
        serde_json::to_value(saved).unwrap()["future"]["enabled"],
        true
    );
}

#[test]
fn nyaterm_json_import_preserves_account_and_key_sort_order() {
    let prepared = parse_nyaterm_json_content(
        r#"{
        "passwords":[{"ref":"account", "name":"Account", "password":"synthetic", "sort_order":9}],
        "ssh_keys":[{"ref":"key", "name":"Key", "private_key":"synthetic", "sort_order":4}]
    }"#,
    )
    .unwrap();
    assert_eq!(prepared.passwords[0].sort_order, 9);
    assert_eq!(prepared.ssh_keys[0].sort_order, 4);
}

#[test]
fn nyaterm_json_import_retains_telnet_keepalive_in_prepared_and_saved_configs() {
    for interval in [0, 45, 60, u32::MAX] {
        let json = serde_json::json!({
            "version":1, "sessions":[{"name":"Telnet", "type":"telnet", "host":"test.invalid",
                "keep_alive_interval_secs": interval}]
        });
        let prepared = parse_nyaterm_json_content(&json.to_string()).unwrap();
        for config in [
            &prepared.connections[0].config,
            &prepared.connections[0].saved.as_ref().unwrap().config,
        ] {
            assert!(
                matches!(config, crate::models::connection::ConnectionType::Telnet {
                keep_alive_interval_secs, ..
            } if *keep_alive_interval_secs == interval)
            );
        }
    }
}
