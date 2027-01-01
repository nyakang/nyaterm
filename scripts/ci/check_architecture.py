#!/usr/bin/env python3
"""Reject new violations of NyaTerm's crate and runtime architecture rules."""

from __future__ import annotations

import json
import re
import sys
import tomllib
from collections import Counter
from pathlib import Path


ROOT = Path(__file__).resolve().parents[2]
ALLOWLIST_PATH = ROOT / "scripts" / "ci" / "architecture_allowlist.json"
RUST_FILES = tuple((ROOT / "crates").glob("*/src/**/*.rs"))


def relative(path: Path) -> str:
    return path.relative_to(ROOT).as_posix()


def matching_counts(pattern: re.Pattern[str], files: tuple[Path, ...]) -> Counter[str]:
    counts: Counter[str] = Counter()
    for path in files:
        text = path.read_text(encoding="utf-8")
        count = len(pattern.findall(text))
        if count:
            counts[relative(path)] = count
    return counts


def load_allowlist() -> dict[str, list[dict[str, object]]]:
    document = json.loads(ALLOWLIST_PATH.read_text(encoding="utf-8"))
    if not isinstance(document, dict):
        raise ValueError("architecture allowlist root must be an object")
    for category, entries in document.items():
        if not isinstance(entries, list):
            raise ValueError(f"allowlist category {category!r} must be a list")
        seen: set[str] = set()
        for entry in entries:
            path = entry.get("path")
            reason = entry.get("reason")
            maximum = entry.get("max_count")
            if not isinstance(path, str) or not path or path in seen:
                raise ValueError(f"{category}: every path must be unique and non-empty")
            if not isinstance(reason, str) or not reason.strip():
                raise ValueError(f"{category}: {path} must explain why it is allowed")
            if not isinstance(maximum, int) or maximum < 1:
                raise ValueError(f"{category}: {path} max_count must be a positive integer")
            seen.add(path)
    return document


def check_budget(
    category: str,
    actual: Counter[str],
    allowlist: dict[str, list[dict[str, object]]],
) -> list[str]:
    errors: list[str] = []
    entries = {entry["path"]: entry for entry in allowlist.get(category, [])}
    for path, count in actual.items():
        entry = entries.get(path)
        if entry is None:
            errors.append(f"{category}: unapproved occurrence in {path} ({count})")
        elif count > entry["max_count"]:
            errors.append(
                f"{category}: {path} has {count}, exceeding baseline {entry['max_count']}"
            )
    for path in entries.keys() - actual.keys():
        errors.append(f"{category}: stale allowlist entry for {path}")
    return errors


PRESENTATION_DEPENDENCIES = {
    "nyaterm-remote-monitor-gpui": {"nyaterm-remote-ops"},
    "nyaterm-file-browser-gpui": {"nyaterm-files", "nyaterm-preview"},
    "nyaterm-ai-gpui": {"nyaterm-mcp-protocol"},
    "nyaterm-notes-gpui": set(),
    "nyaterm-connections-gpui": set(),
    "nyaterm-settings-gpui": set(),
    "nyaterm-networktools-gpui": set(),
    "nyaterm-commands-gpui": set(),
    "nyaterm-tunnels-gpui": set(),
    "nyaterm-workspace-gpui": set(),
    "nyaterm-remote-desktop-gpui": {"nyaterm-remote-desktop"},
}
PRESENTATION_BASE = {"nyaterm-core", "nyaterm-ui", "nyaterm-i18n"}


# Release archive readers are also exercised by cross-platform tests.
PLATFORM_DEPENDENCIES = {
    "nyaterm-updater": {"tar", "flate2", "zip"},
    "nyaterm-windows-rdp": {"nyaterm-remote-desktop", "zeroize"},
}


def dependency_errors() -> list[str]:
    errors: list[str] = []
    dependency = re.compile(r"(?m)^\s*(gpui|gpui_platform|gpui-kit)\s*=")
    low_level = (
        "nyaterm-ai-client",
        "nyaterm-agent-client",
        "nyaterm-mcp-host",
        "nyaterm-cloud-storage",
        "nyaterm-updater",
        "nyaterm-preview",
        "nyaterm-translation-client",
        "nyaterm-core",
        "nyaterm-i18n",
        "nyaterm-completion-runtime",
        "nyaterm-automation-runtime",
        "nyaterm-android",
        "nyaterm-x11",
        "nyaterm-mosh", "nyaterm-et",
        "nyaterm-transport",
        "nyaterm-files",
        "nyaterm-recording",
        "nyaterm-remote-ops",
        "nyaterm-terminal",
        "nyaterm-terminal-runtime",
        "nyaterm-store",
        "nyaterm-sync",
        "nyaterm-remote-desktop",
        "nyaterm-plugin-api",
        "nyaterm-plugin-host",
    )
    for crate in low_level:
        manifest = ROOT / "crates" / crate / "Cargo.toml"
        if dependency.search(manifest.read_text(encoding="utf-8")):
            errors.append(f"crate_boundary: {crate} must remain independent of GPUI")
    desktop_manifest = (ROOT / "crates" / "nyaterm-desktop" / "Cargo.toml").read_text(
        encoding="utf-8"
    )
    workspace = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
    workspace_dependencies = workspace["workspace"]["dependencies"]
    desktop_packages = set(dependency_packages(tomllib.loads(desktop_manifest), workspace_dependencies))
    if "semver" in desktop_packages:
        errors.append("crate_boundary: keep plugin version selection outside nyaterm-desktop")
    if {"gpui-kit", "gpui-component"}.intersection(desktop_packages):
        errors.append("crate_boundary: nyaterm-desktop must use nyaterm-ui wrappers")
    for crate, forbidden in (
        ("nyaterm-mosh", set()),
        ("nyaterm-et", set()),
        ("nyaterm-executor", set()),
        ("nyaterm-i18n", set()),
        ("nyaterm-completion-runtime", set()),
        ("nyaterm-automation-runtime", set()),
        ("nyaterm-android", set()),
        ("nyaterm-x11", set()),
        ("nyaterm-browser", set()),
        ("nyaterm-ai-client", set()),
        ("nyaterm-agent-client", set()),
        ("nyaterm-mcp-host", set()),
        ("nyaterm-cloud-storage", set()),
        ("nyaterm-updater", set()),
        ("nyaterm-preview", set()),
        ("nyaterm-translation-client", set()),
        ("nyaterm-terminal-runtime", set()),
        ("nyaterm-terminal", {"nyaterm-terminal-runtime"}),
        ("nyaterm-core", {"nyaterm-completion-runtime", "nyaterm-automation-runtime", "nyaterm-terminal-runtime", "nyaterm-sync", "nyaterm-store", "nyaterm-desktop", "nyaterm-files", "nyaterm-recording", "nyaterm-remote-ops", "nyaterm-transport"}),
        ("nyaterm-transport", {"nyaterm-terminal-runtime", "nyaterm-files", "nyaterm-recording", "nyaterm-remote-ops", "nyaterm-desktop", "nyaterm-store", "nyaterm-ui"}),
        ("nyaterm-files", {"nyaterm-terminal-runtime", "nyaterm-recording", "nyaterm-remote-ops", "nyaterm-desktop", "nyaterm-store", "nyaterm-ui"}),
        ("nyaterm-remote-ops", {"nyaterm-terminal-runtime", "nyaterm-files", "nyaterm-recording", "nyaterm-desktop", "nyaterm-store", "nyaterm-ui"}),
        ("nyaterm-recording", {"nyaterm-terminal-runtime", "nyaterm-files", "nyaterm-remote-ops", "nyaterm-transport", "nyaterm-desktop", "nyaterm-store", "nyaterm-ui"}),
        ("nyaterm-sync", {
            "nyaterm-store", "nyaterm-desktop", "nyaterm-transport", "nyaterm-ui",
            "reqwest", "zed-reqwest", "hyper", "ureq", "isahc", "surf",
            "redb", "rusqlite", "sqlx", "tokio",
        }),
        ("nyaterm-plugin-api", {
            "nyaterm-core", "nyaterm-desktop", "nyaterm-store", "nyaterm-transport",
            "nyaterm-plugin-host", "nyaterm-ui", "nyaterm-terminal-gpui",
            "nyaterm-files", "nyaterm-recording", "nyaterm-remote-ops",
        }),
        ("nyaterm-plugin-host", {"nyaterm-desktop", "nyaterm-transport", "nyaterm-ui", "nyaterm-terminal-gpui", "nyaterm-files", "nyaterm-recording", "nyaterm-remote-ops"}),
    ):
        document = tomllib.loads((ROOT / "crates" / crate / "Cargo.toml").read_text(encoding="utf-8"))
        for package in dependency_packages(document, workspace_dependencies):
            wrong_sync_direction = (
                crate == "nyaterm-sync"
                and package.startswith("nyaterm-")
                and package != "nyaterm-core"
            )
            wrong_adapter_direction = (
                crate in {"nyaterm-completion-runtime", "nyaterm-automation-runtime", "nyaterm-android", "nyaterm-x11", "nyaterm-browser", "nyaterm-agent-client", "nyaterm-ai-client", "nyaterm-cloud-storage", "nyaterm-updater", "nyaterm-preview", "nyaterm-translation-client"}
                and package.startswith("nyaterm-")
                and package != "nyaterm-core"
                # Shared Android/X11/Browser wire contracts live in the independent
                # helper repository, not in this application's workspace.
                and not (crate in {"nyaterm-android", "nyaterm-x11", "nyaterm-browser"} and package == "nyaterm-native-protocol")
            )
            wrong_mcp_direction = (
                crate == "nyaterm-mcp-host"
                and package.startswith("nyaterm-")
                and package not in {"nyaterm-core", "nyaterm-mcp-protocol"}
            )
            wrong_terminal_runtime_direction = (
                crate == "nyaterm-terminal-runtime"
                and package.startswith("nyaterm-")
                and package not in {"nyaterm-core", "nyaterm-terminal", "nyaterm-transport", "nyaterm-recording"}
            )
            wrong_leaf_direction = crate in {"nyaterm-i18n", "nyaterm-executor", "nyaterm-mosh", "nyaterm-et"} and package.startswith("nyaterm-")
            transport_presentation = (
                crate == "nyaterm-transport" and package.startswith("nyaterm-")
                and package.endswith("-gpui")
            )
            if transport_presentation or wrong_leaf_direction or wrong_terminal_runtime_direction or wrong_mcp_direction or wrong_sync_direction or wrong_adapter_direction or package in forbidden or package == "gpui" or package.startswith("gpui-"):
                errors.append(f"crate_boundary: {crate} must not depend on {package}")
    host_tools = tomllib.loads(
        (ROOT / "crates/nyaterm-host-tools-gpui/Cargo.toml").read_text(encoding="utf-8")
    )
    for package in dependency_packages(host_tools, workspace_dependencies):
        if (package.startswith("nyaterm-") and package not in {
            "nyaterm-core", "nyaterm-executor", "nyaterm-i18n", "nyaterm-remote-ops", "nyaterm-ui"
        }) or (package.startswith("gpui-") and package != "gpui-platform"):
            errors.append(f"crate_boundary: nyaterm-host-tools-gpui must not depend on {package}")
    terminal_presentation = tomllib.loads(
        (ROOT / "crates/nyaterm-terminal-gpui/Cargo.toml").read_text(encoding="utf-8")
    )
    for package in dependency_packages(terminal_presentation, workspace_dependencies):
        if package.startswith("nyaterm-") and package not in {
            "nyaterm-core", "nyaterm-terminal", "nyaterm-ui"
        }:
            errors.append(f"crate_boundary: nyaterm-terminal-gpui must not depend on {package}")
    for crate, extra in PRESENTATION_DEPENDENCIES.items():
        manifest = ROOT / "crates" / crate / "Cargo.toml"
        if not manifest.exists():
            continue
        document = tomllib.loads(manifest.read_text(encoding="utf-8"))
        for package in dependency_packages(document, workspace_dependencies):
            if (package.startswith("nyaterm-") and package not in PRESENTATION_BASE | extra) or (
                package.startswith("gpui-") and package != "gpui-platform"
            ):
                errors.append(f"crate_boundary: {crate} must not depend on {package}")
    for manifest in (ROOT / "crates").glob("*/Cargo.toml"):
        crate = manifest.parent.name
        if crate.endswith("-helper"):
            continue
        document = tomllib.loads(manifest.read_text(encoding="utf-8"))
        if crate in PLATFORM_DEPENDENCIES:
            common = {key: document.get(key, {}) for key in ("dependencies", "build-dependencies")}
            for package in dependency_packages(common, workspace_dependencies):
                if package in PLATFORM_DEPENDENCIES[crate]:
                    errors.append(f"platform_dependency: {crate} must scope {package} to its target")
        for package in dependency_packages(document, workspace_dependencies):
            if package == "rust-i18n" and (crate == "nyaterm-desktop" or crate.endswith("-gpui")):
                errors.append(f"crate_boundary: {crate} must use nyaterm-i18n for locale access")
            if package in {"ffmpeg-next", "ffmpeg-sys-next", "openh264", "openh264-sys2"}:
                errors.append(f"decoder_isolation: {crate} must not link {package}")
    return errors


def dependency_packages(document: dict, workspace_dependencies: dict):
    """Resolve aliases in ordinary, build, dev and target-specific dependencies."""
    for name, value in document.items():
        if name in ("dependencies", "dev-dependencies", "build-dependencies"):
            for alias, specification in value.items():
                if isinstance(specification, dict) and specification.get("workspace"):
                    specification = workspace_dependencies.get(alias, specification)
                package = specification.get("package", alias) if isinstance(specification, dict) else alias
                yield package.replace("_", "-")
        elif isinstance(value, dict):
            yield from dependency_packages(value, workspace_dependencies)


def sync_classification_errors() -> list[str]:
    """Require a deliberate sync policy when a persisted model gains a field."""
    core = ROOT / "crates" / "nyaterm-core" / "src"
    catalog = json.loads((core / "sync_schema" / "fields.json").read_text(encoding="utf-8"))
    errors: list[str] = []
    for model, entry in catalog.items():
        source = (core / entry["source"]).read_text(encoding="utf-8")
        declaration = re.search(r"(?:pub(?:\([^)]*\))? )?(?:struct|enum) " + re.escape(model) + r"\s*\{", source)
        if declaration is None:
            errors.append(f"sync_schema: classification refers to missing model {model}")
            continue
        start = end = declaration.end()
        depth = 1
        while depth and end < len(source):
            depth += (source[end] == "{") - (source[end] == "}")
            end += 1
        fields = set(re.findall(r"^\s+(?:pub )?(\w+)\s*:", source[start:end - 1], re.MULTILINE))
        policies = entry["fields"]
        for field in fields - policies.keys():
            errors.append(f"sync_schema: {model}.{field} needs explicit field classification")
        for field in policies.keys() - fields:
            errors.append(f"sync_schema: stale classification for {model}.{field}")
        for field, policy in policies.items():
            if policy not in {"identity", "local", "secret", "split", "unsupported"} and not re.fullmatch(r"(?:portable|conditional):[a-z_]+", policy):
                errors.append(f"sync_schema: invalid policy for {model}.{field}")
    return errors


# Match the dispatch operations themselves. Translation keys and local control
# IDs can legitimately share these prefixes.
LOCAL_CONTROL = (
    r'(?:networktools\.|network\.(?:group|tunnel|proxy)-editor\.|network-(?:tunnel|proxy)-editor-|asset-batch\.|import-wizard\.|quick-command\.(?:(?:editor|variable)\.|category-(?:create|rename))|'
    r'recording\.(?:search|rename)|'
    r'transfer\.(?:new-(?:file|folder|symlink)|move|properties)\.|'
    r'macro\.variable\.|trigger\.|script\.|serial-prompt\.|temporary-ssh\.|temporary-link-|connection-editor-(?:post-login-step|ssh-agent-forwarding-endpoint)-|quick-command-editor-|quick-command\.search|command-history\.search|sync\.groups\.search|sync\.group-name\.)'
)
GLOBAL_ROUTE = re.compile(
    r'(?:\.\s*(?:strip_prefix|starts_with)\s*\(\s*|==\s*|!=\s*)"'
    + LOCAL_CONTROL + r'[^"]*"|"'
    + LOCAL_CONTROL + r'[^"]*"\s*(?:=>|\||if\b)'
)
APP_OBSERVER = re.compile(
    r'\.\s*observe(?:_in)?\s*\(\s*&?\s*(?:self\s*\.\s*)?(?:app|owner|workspace|nya_term_app)'
    r'(?:\s*\.\s*clone\(\))?\s*,'
)
PANEL_FILES = (
    "tunnels/group_panel.rs", "tunnels/profile_panel.rs", "local_form.rs", "local_form/", "networktools/common/form.rs",
    "networktools/config.rs", "networktools/window.rs",
    "networktools/ping/view.rs", "networktools/host_scan/view.rs", "networktools/port_scan/view.rs",
    "assets/batch_edit/", "panels/import_wizard/",
    "panels/quick_command_editor_overlay.rs", "panels/quick_command_editor_overlay/",
    "commands/terminal_macros/variables.rs", "commands/terminal_macros/view/editor.rs", "commands/terminal_triggers/panel.rs", "commands/terminal_scripts/editor/panel.rs", "commands/terminal_scripts/bindings/panel.rs",
    "panels/about_dialog.rs", "panels/recording_panel.rs", "pages/transfers/forms/move_prompt.rs", "pages/transfers/forms/create.rs", "pages/transfers/preview/window.rs", "transfers/external_sync_window.rs", "transfers/workspace_editor.rs", "transfers/editor_window.rs", "terminal/keyword_highlight_popup.rs", "session/serial_connect_prompt/panel.rs", "session/temporary_ssh_link/panel.rs",
    "commands/quick_command_runtime/window.rs", "commands/variable_panel.rs", "commands/category_panel.rs", "commands/history_panel.rs",
    "sync_input/panel.rs", "sync_input/view.rs", "sync_input/window.rs",
)
GLOBAL_REGISTRIES = ("text_inputs.rs", "selects.rs")


def local_panel_errors(feature_path: str, source: str) -> list[str]:
    """Guard panel wiring while allowing application adapters and release hooks."""
    if feature_path == "session/startup_restore_runtime.rs" and re.search(
        r"\bself\s*\.\s*session\s*\.\s*ordered_sessions\s*\(", source
    ):
        return ["session restore: use ordered IDs and query individual leaves directly"]
    if feature_path == "android/runtime.rs" and re.search(
        r"\.\s*(?:active_editor_draft\s*\(|editor_draft_ref\s*\(\s*\)\s*\.\s*cloned\s*\()", source
    ):
        return ["android: discovery should borrow the connection draft"]
    if feature_path not in GLOBAL_REGISTRIES and not feature_path.startswith(PANEL_FILES):
        return []
    if "tests" in Path(feature_path).parts or feature_path.endswith(("tests.rs", "_test.rs")):
        return []
    # Inline test modules observe the workspace to assert that it stays idle.
    source = re.sub(r"(?ms)^#\[cfg\(test\)\]\s*mod \w+\s*\{.*?^\}", "", source)
    source = re.sub(r"(?s)/\*.*?\*/|//[^\n]*", "", source)
    errors = []
    if feature_path in GLOBAL_REGISTRIES:
        if GLOBAL_ROUTE.search(source) or re.search(
            r"\bASSET_BATCH_(?:SELECT|TEXT)_PREFIX\b", source
        ):
            errors.append(f"local_form: panel control routed globally in {feature_path}")
    if feature_path.startswith(PANEL_FILES) and APP_OBSERVER.search(source):
        errors.append(f"local_form: panel observes workspace updates in {feature_path}")
    return errors


def transfer_state_errors(path: str, source: str) -> list[str]:
    if path == "transfers/state/editor.rs" and re.search(
        r"\.editor\s*\.\s*workspace\s*\.\s*clone\s*\(|\bfn\s+editor_tab\w*\s*\([^)]*\)\s*->\s*Option\s*<\s*TransferEditorState\b", source
    ):
        return ["file editor: borrow tabs and filter the window without cloning the workspace"]
    if path == "pages/transfers/editor/lifecycle.rs" and re.search(
        r"\.\s*content\s*\.\s*(?:to_string|as_str)\s*\(", source
    ):
        return ["file editor: pass immutable content to the writer before materializing text"]
    if path in {"pages/transfers/properties_dialog.rs", "pages/transfers/properties.rs", "file_manager/properties.rs"} and re.search(
        r"\.\s*properties_dialog\s*\(\s*\)\s*\.\s*cloned\s*\(", source
    ):
        return ["transfer properties: borrow the dialog and its identity catalogs"]
    if path == "transfers/transfer_events/documents.rs" and re.search(
        r"\.\s*complete_properties_(?:load|update)\s*\(\s*job_session_id\b", source
    ):
        return ["transfer properties: match the submitting job before applying sidebar results"]
    if path == "transfers/state/admission.rs" and re.search(
        r"\bjobs\s*\.\s*iter(?:_mut)?\s*\(\s*\)\s*\.\s*enumerate\s*\(\s*\)"
        r"\s*\.\s*map\s*\([^;]*?\.\s*id\s*\.\s*clone\s*\(", source,
    ):
        return ["transfer admission: avoid copying the full job history to index active transfers"]
    return []


def sync_preview_errors(source: str) -> list[str]:
    if re.search(r"groups\.iter_mut\(\)\.find\(|conflicts\.push\(conflict\.clone\(", source):
        return ["sync preview: index candidate sets and borrow conflict rows"]
    return []


def remote_status_errors(path: str, source: str) -> list[str]:
    if path == "remote_desktop/view.rs" and re.search(
        r'"(?:vnc-key-|rdp-cert-)|(?:certificate_request|vnc_key_request)\.clone\(', source
    ):
        return ["remote desktop: keep trust controls in remote desktop presentation"]
    return []


def remote_policy_errors(path: str, source: str) -> list[str]:
    if path == "remote_desktop/runtime/lifecycle.rs" and re.search(
        r"fn (?:rdp_error_is_retryable|rdp_reconnect_delay|vnc_retry_requires_password|vnc_auth_failure_accepts_password_prompt)",
        source,
    ):
        return ["remote desktop: keep recovery policy in nyaterm-remote-desktop"]
    return []


def note_editor_errors(path: str, source: str) -> list[str]:
    if path == "notes/editor.rs":
        constructor = source.partition("fn new(")[2].partition("fn sync_target_observation(")[0]
        if APP_OBSERVER.search(constructor) or re.search(r"\b_observation:\s*Subscription", source):
            return ["notes: scope terminal observation to notes with runbook context"]
    return []


def cloud_form_errors(path: str, source: str) -> list[str]:
    if path == "selects.rs" and '"cloud-provider-select"' in source:
        return ["cloud settings: bind provider selection in the settings panel"]
    if path == "pages/settings/sync_backup/cloud_sync/mod.rs" and re.search(
        r"fn cloud_sync_provider_label\(|\(\"webdav\", \"WebDAV\"\)", source
    ):
        return ["cloud settings: keep provider catalog and labels in settings presentation"]
    if path == "layout/sync_history_panel.rs" and re.search(
        r"\bhistory\(\)\.to_vec\(|history_expanded\(\)\.clone\(|history\.sort|to_string_pretty\(&entry\)",
        source.split("#[cfg(test)]")[0],
    ):
        return ["cloud sync: borrow ordered history and serialize only on copy"]
    if path == "view_widgets/rows.rs" and "fn cloud_sync_history_row(" in source:
        return ["cloud sync: keep history rows in settings presentation"]
    if path in {"pages/settings/sync_backup/cloud_sync/mod.rs", "layout/sync_history_panel.rs"} and re.search(
        r"\b(?:CloudConflictKind::RemoteInconsistent|cloud_sync_conflict_stat|branch_details)\b", source.split("#[cfg(test)]")[0]
    ):
        return ["cloud sync: share branch details and conflict actions across settings and history"]
    if path in {"sync/state.rs", "pages/settings/panel/snapshot.rs"} and "conflict: Option<CloudSyncConflictState>" in source:
        return ["cloud sync: share immutable conflict data with both surfaces"]
    if path in {"pages/settings/panel/mod.rs", "pages/settings/sync_backup/cloud_sync/preview.rs"} and re.search(
        r"\b(?:cloud_sync_conflict_(?:selection|choices|signature|rows_visible)|CloudSyncPreviewAction|StagedChoices)\b", source
    ):
        return ["cloud settings: keep staged decisions in the preview entity"]
    if path == "pages/settings/panel/snapshot.rs" and re.search(
        r"\b(?:CloudSyncSettings|CloudSyncState|CloudSyncSecretDraft)\b", source
    ):
        return ["cloud settings: project only fields needed by the active section"]
    if path == "pages/settings/flush.rs" and re.search(
        r"\bcloud_sync\.(?:pending_settings|secret_draft)\(", source
    ):
        return ["cloud settings: keep credential drafts out of snapshots"]
    if path == "pages/settings/sync_backup/cloud_sync/preview.rs" and re.search(
        r"\b(?:summary\.conflicts|conflicts_for_actions)\.clone\(", source
    ):
        return ["cloud settings: share conflicts with preview actions"]
    if path == "settings/settings_runtime/draft/validation.rs" and re.search(
        r"cloud_sync\.pending_settings\(|settings\.(?:s3CredentialsIncomplete|driveRefreshTokenRequired)", source
    ):
        return ["cloud settings: reuse provider checks from the sync state"]
    if path == "sync/state.rs" and "fn cloud_sync_drive_validation_key(" in source:
        return ["cloud settings: keep provider requirements in core"]
    return []


def settings_choice_errors(path: str, source: str) -> list[str]:
    if path == "selects.rs" and '"settings.startup.target.' in source:
        return ["startup: bind target indexes at the settings panel"]
    if path == "pages/settings/workspace/startup.rs" and re.search(
        r"\bstartup_options\.to_vec\(|\bbuild_group_path\(|\bNyaRadioGroup::new\(", source
    ):
        return ["startup: share catalog options and render the list in settings presentation"]

    if path == "pages/settings/inputs.rs" and re.search(
        r"\bself\.ai\.pending_settings\s*\(|\bself\.ai\.settings_config\(\)\.clone\("
        r"|\b(?:terminal|file)_ai_actions\.clone\(|\bself\.settings\.summary\(\)\.clone\(",
        source.partition("#[cfg(test)]")[0],
    ):
        return ["settings forms: borrow the draft while registering fields"]

    if path == "pages/settings/flush.rs" and re.search(
        r"\b(?:text|number)_input_fields_snapshot\s*\(", source
    ):
        return ["settings snapshot: publish only settings input handles"]
    if path == "pages/settings/panel/mod.rs" and re.search(
        r"snapshot\.(?:text|number)_inputs\.clone\(", source
    ):
        return ["settings snapshot: look up input handles on the retained snapshot"]

    if path == "selects.rs" and re.search(
        r'"settings\.(?:recording\.|transfer\.|terminal\.(?:wrap-mode|keep-alive-mode|x11-mode)|'
        r'interaction\.default-encoding|security\.host-key-policy)', source
    ):
        return ["settings sections: bind SettingsSelect in the panel"]

    if path == "selects.rs" and re.search(
        r'KEYWORD_REGEX_ENGINE_SELECT_ID|"settings-keyword-regex-engine"|"appearance-(?:theme-mode|cursor-style)"'
        r'|"settings\.interaction\.terminal-right-click-action"', source
    ):
        return ["settings choices: bind both tabs and fallback to the same panel callback"]
    if path == "pages/settings/panel/mod.rs" and "select_subscriptions:" in source:
        return ["settings choices: keep subscriptions in the select registry"]
    return []


def keyword_editor_errors(path: str, source: str) -> list[str]:
    if path == "pages/settings/terminal/keywords.rs" and re.search(
        r"\b(?:builtin_keyword_rule_ids|keyword_highlight_preview_panel|terminal_background)\s*\(", source
    ):
        return ["keyword settings: use the settings presentation and snapshot terminal colors"]
    if path == "text_inputs.rs" and '"keyword.highlight.' in source:
        return ["keyword settings: keep row subscriptions in the local form"]
    if path.startswith("pages/settings/") and re.search(
        r"\.keyword_config\(\)\s*\.(?:rules\s*\.)?clone\(", source
    ) and path in {"pages/settings/panel/mod.rs", "pages/settings/terminal/keywords.rs", "pages/settings/flush.rs"}:
        return ["keyword settings: borrow or share rules when building controls and snapshots"]
    if path.startswith("terminal/keyword_highlight_popup") and re.search(
        r"\bstruct\s+(?:SessionValidation|MatchInput)\b|\bvalidate_keyword_highlight_patterns\s*\(", source
    ):
        return ["keyword editor: use the terminal presentation draft and validation policy"]
    if path == "terminal/keyword_highlight_popup.rs":
        sync = source.partition("fn sync_list(")[2].partition("\n    }")[0]
        if "fn flattened_rules(" in source or re.search(r"self\.(?:session|global)\.clone\(", sync):
            return ["keyword editor: reuse list rules during selection and appearance changes"]
    if path == "terminal/keyword_highlight_popup/list.rs" and re.search(
        r"\.rule_at\([^)]*\)\s*\.cloned\(", source
    ):
        return ["keyword editor: render borrowed rules"]
    return []


def docker_details_errors(path: str, source: str) -> list[str]:
    if path == "pages/remote/docker/details.rs" and re.search(
        r"\bimpl\s+Render\s+for\s+DockerDetails|\bfn\s+docker_detail_line\b|\.docker_presentation\s*\(", source
    ):
        return ["Docker details: deliver the dedicated snapshot to nyaterm-remote-monitor-gpui"]
    return []


def quick_switch_errors(path: str, source: str) -> list[str]:
    if path == "panels/quick_switch_overlay.rs" and re.search(
        r"\bsession_key\s*:\s*Vec\s*<\s*String\s*>|\.extend\(self\.connections\.iter\(\)\.cloned\(", source
    ):
        return ["quick switch: compare indexed sessions and reuse the saved index"]
    if path == "shell/quick_switch_runtime.rs" and re.search(
        r"QuickSwitchItem::Connection\s*\{[^}]*\bconnection\s*:", source
    ):
        return ["quick switch: keep only search fields and resolve the saved record on selection"]
    return []


def plugin_catalog_errors(path: str, source: str) -> list[str]:
    if path in {"plugins/process.rs", "plugins/view.rs", "panels/quick_switch_overlay.rs"} and re.search(
        r"\bsnapshot\s*:\s*(?:[\w:]+::)?CatalogSnapshot\s*,|\bfn\s+catalog\s*\([^)]*\)\s*->\s*(?:[\w:]+::)?CatalogSnapshot\b", source
    ):
        return ["plugin catalog: share the host publication across windows"]
    return []


def recording_index_errors(path: str, source: str) -> list[str]:
    if path in {"panels/recording_panel.rs", "panels/recording_panel/row.rs"} and re.search(
        r"\b(?:recording_file_session_info|RowRenderer)\b|rows\[index\]\.clone\(", source
    ):
        return ["recording: borrow session rows and render history from indexed files"]
    if path == "panels/recording_panel/row.rs" and re.search(r"\bNyaTermApp\b", source):
        return ["recording: row rendering may only consume panel snapshots and actions"]
    if path == "panels/recording_panel.rs" and re.search(
        r"\b(?:safe_recording_name|text_input_box|forget_text_inputs|open_form_dialog)\s*\(", source
    ):
        return ["recording: keep rename inputs local and normalize names in nyaterm-recording"]
    if path.startswith("recording/") and re.search(r"\b(?:PlaybackTextFilter|next_playback_event)\b", source):
        return ["recording playback: keep the reader and output filter in nyaterm-recording"]
    if path == "recording/playback.rs" and re.search(
        r"for\s+path\s+in\s+paths[^{}]*\{[^{}]*files\s*\.\s*iter\(\)\s*\.\s*find\(", source
    ):
        return ["recording playback: use RecordingIndex for multi-part metadata"]
    return []


def scans_saved_connections_by_id(source: str) -> bool:
    return bool(re.search(
        r"\bconnection_state\s*\.\s*connections\s*\(\s*\)\s*\.\s*iter\s*\(\s*\)"
        r"\s*\.\s*(?:find|any)\s*\(\s*\|(\w+)\|\s*&?\1\s*\.\s*id\s*=="
        r"\s*[&\w.]+\s*\)", source,
    ))


def projects_sessions_for_count(source: str) -> bool:
    return bool(re.search(
        r"\bself\s*\.\s*session\s*\.\s*ordered_sessions\s*\(\s*\)\s*\.\s*(?:len|is_empty)\s*\(",
        source,
    ))


def check_desktop_panels(desktop_files: tuple[Path, ...]) -> list[str]:
    errors = []
    impl_files = impl_blocks = observer_files = 0
    for path in desktop_files:
        source = path.read_text(encoding="utf-8")
        count = len(re.findall(r"^impl NyaTermApp\b", source, re.MULTILINE))
        impl_files += int(count > 0)
        impl_blocks += count
        observer_files += int(bool(APP_OBSERVER.search(source)))
        feature_path = relative(path).removeprefix("crates/nyaterm-desktop/src/features/")
        errors.extend(local_panel_errors(feature_path, source))
        errors.extend(transfer_state_errors(feature_path, source))
        errors.extend(keyword_editor_errors(feature_path, source))
        errors.extend(settings_choice_errors(feature_path, source))
        errors.extend(remote_status_errors(feature_path, source))
        errors.extend(remote_policy_errors(feature_path, source))
        errors.extend(note_editor_errors(feature_path, source))
        errors.extend(cloud_form_errors(feature_path, source))
        errors.extend(docker_details_errors(feature_path, source))
        errors.extend(quick_switch_errors(feature_path, source))
        errors.extend(plugin_catalog_errors(feature_path, source))
        errors.extend(recording_index_errors(feature_path, source))
        if scans_saved_connections_by_id(source):
            errors.append(f"connection catalog: use connection_by_id in {feature_path}")
        if projects_sessions_for_count(source):
            errors.append(f"session catalog: use catalog_len for counts in {feature_path}")
    print(f"Desktop trend (including tests): {impl_files} files with impl NyaTermApp, "
          f"{impl_blocks} impl blocks, {observer_files} files with possible workspace observers")
    return errors


def main() -> int:
    try:
        allowlist = load_allowlist()
    except (OSError, ValueError, json.JSONDecodeError) as error:
        print(f"architecture check configuration error: {error}", file=sys.stderr)
        return 2

    errors: list[str] = []
    path_declarations = matching_counts(re.compile(r"#\s*\[\s*path\s*="), RUST_FILES)
    for path, count in path_declarations.items():
        errors.append(f"module_tree: #[path] is forbidden in {path} ({count})")

    wildcard_imports = matching_counts(re.compile(r"\buse\s+super::\*\s*;"), RUST_FILES)
    errors.extend(check_budget("wildcard_super_import", wildcard_imports, allowlist))

    feature_files = tuple(
        path
        for path in RUST_FILES
        if relative(path).startswith("crates/nyaterm-desktop/src/features/")
    )
    thread_spawns = matching_counts(
        re.compile(r"\b(?:std::thread|thread)::spawn\s*\("), feature_files
    )
    errors.extend(check_budget("desktop_feature_thread_spawn", thread_spawns, allowlist))

    desktop_files = tuple(
        path
        for path in RUST_FILES
        if relative(path).startswith("crates/nyaterm-desktop/src/")
    )
    errors.extend(check_desktop_panels(desktop_files))
    thread_builders = matching_counts(
        re.compile(r"\b(?:std::)?thread::Builder::new\s*\(\s*\)"), desktop_files
    )
    errors.extend(check_budget("desktop_thread_builder", thread_builders, allowlist))

    runtime_files = tuple(
        path for path in RUST_FILES
        if relative(path).startswith("crates/nyaterm-terminal-runtime/src/")
    )
    runtime_thread_builders = matching_counts(
        re.compile(r"\b(?:std::)?thread::Builder::new\s*\(\s*\)"), runtime_files
    )
    errors.extend(check_budget("terminal_runtime_thread_builder", runtime_thread_builders, allowlist))

    # The hex byte grid owns its cell geometry. Ordinary UI follows the window rem.
    ui_crates = {"nyaterm-ui", "nyaterm-desktop", "nyaterm-host-tools-gpui", *PRESENTATION_DEPENDENCIES}
    ui_files = tuple(
        path for path in RUST_FILES
        if path.relative_to(ROOT / "crates").parts[0] in ui_crates
        and "tests" not in path.parts
        and path.stem != "tests" and not path.stem.endswith("_tests")
        and relative(path) != "crates/nyaterm-ui/src/hex_editor/view.rs"
    )
    fixed_sizes = matching_counts(
        re.compile(r"\.text_size\s*\(\s*(?:gpui::)?px\s*\(\s*\d"), ui_files
    )
    for path, count in fixed_sizes.items():
        errors.append(f"typography: use nyaterm_ui::typography instead of fixed pixels in {path} ({count})")

    raw_scrolls = matching_counts(
        re.compile(r"\.overflow_(?:x_|y_)?scroll\s*\(\s*\)"), RUST_FILES
    )
    errors.extend(check_budget("raw_scroll_container", raw_scrolls, allowlist))
    errors.extend(dependency_errors())
    errors.extend(sync_classification_errors())
    preview = ROOT / "crates/nyaterm-settings-gpui/src/sections/cloud_sync_preview.rs"
    errors.extend(sync_preview_errors(preview.read_text(encoding="utf-8")))

    if errors:
        print("Architecture check failed:", file=sys.stderr)
        for error in sorted(errors):
            print(f"- {error}", file=sys.stderr)
        return 1
    print("Architecture check passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
