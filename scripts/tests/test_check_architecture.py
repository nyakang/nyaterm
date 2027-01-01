"""Keep crate boundaries effective for aliases and platform dependencies."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from scripts.ci import check_architecture


class LocalPanelTests(unittest.TestCase):
    def test_global_dispatch_rejects_migrated_control_ids(self):
        for route in (
            'id.strip_prefix("networktools.")',
            'id.as_ref() == "network.group-editor.name"',
            'id.strip_prefix("network.tunnel-editor.")',
            'id.strip_prefix("network.proxy-editor.")',
            '"network-tunnel-editor-connection" => {}',
            '"network-proxy-editor-group" => {}',
            'id.starts_with("asset-batch.select.")',
            'id.starts_with(ASSET_BATCH_TEXT_PREFIX)',
            'id.as_ref() == "import-wizard.search"',
            'id.strip_prefix("quick-command.editor.")',
            'id.strip_prefix("quick-command.variable.")',
            'id.as_ref() == "quick-command.category-rename"',
            'id.as_ref() == "quick-command.category-create"',
            'id if id.starts_with("quick-command.variable.") => {}',
            '"quick-command-editor-text-mode" => {}',
            '"quick-command-editor-execution-mode" => {}',
            '"quick-command-editor-segmented-mode" => {}',
            'id.strip_prefix("macro.variable.")',
            'id.strip_prefix("trigger.")',
            'id == "script.name"',
            '"script.description" => {}',
            'id == "script.category"',
            'id.strip_prefix("script.")',
            'id.as_ref() == "serial-prompt.port-path"',
            '"serial-prompt.port" => {}',
            'id.as_ref() == "temporary-ssh.link"',
            'id.strip_prefix("temporary-ssh.")',
            '"temporary-link-protocol" => {}',
            '"temporary-link-adb-device" => {}',
            'id.strip_prefix("connection-editor-post-login-step-")',
            'id.strip_prefix("connection-editor-ssh-agent-forwarding-endpoint-")',
            '"script.concurrency" => {}',
            'id.strip_prefix("script.binding.")',
            'id.as_ref() == "quick-command.search"',
            'id.as_ref() == "command-history.search"',
            'id == "sync.groups.search"',
            'id.strip_prefix("sync.group-name.")',
        ):
            for registry in ("text_inputs.rs", "selects.rs"):
                with self.subTest(route=route, registry=registry):
                    self.assertTrue(check_architecture.local_panel_errors(registry, route))

    def test_panel_observation_is_scoped_to_migrated_surfaces(self):
        for path in (
            "tunnels/group_panel.rs", "tunnels/profile_panel.rs", "networktools/config.rs", "panels/import_wizard/window.rs",
            "networktools/ping/view.rs", "networktools/host_scan/view.rs", "networktools/port_scan/view.rs",
            "assets/batch_edit/panel.rs", "panels/quick_command_editor_overlay.rs",
            "commands/terminal_macros/variables.rs", "commands/terminal_macros/view/editor.rs", "commands/terminal_triggers/panel.rs", "commands/terminal_scripts/editor/panel.rs", "commands/terminal_scripts/bindings/panel.rs",
            "session/serial_connect_prompt/panel.rs", "session/temporary_ssh_link/panel.rs",
            "commands/quick_command_runtime/window.rs", "commands/variable_panel.rs", "commands/category_panel.rs",
            "panels/about_dialog.rs", "panels/recording_panel.rs", "pages/transfers/forms/move_prompt.rs", "pages/transfers/forms/create.rs", "pages/transfers/preview/window.rs", "transfers/external_sync_window.rs", "transfers/workspace_editor.rs", "transfers/editor_window.rs", "terminal/keyword_highlight_popup.rs", "commands/history_panel.rs", "sync_input/window.rs",
            "sync_input/view.rs", "local_form/window.rs",
        ):
            with self.subTest(path=path):
                self.assertTrue(check_architecture.local_panel_errors(
                    path, "cx.observe_in(\n &self.app, window, |_, _, _, cx| cx.notify())"))
                self.assertEqual(check_architecture.local_panel_errors(
                    path, "cx.observe_release_in(owner, window, handler); cx.observe(&input, f);"), [])

    def test_transfer_creation_controls_are_local(self):
        self.assertTrue(check_architecture.local_panel_errors(
            "text_inputs.rs", 'id.as_ref() == "transfer.move.path"'))
        for kind in ("folder", "file", "symlink"):
            self.assertTrue(check_architecture.local_panel_errors(
                "text_inputs.rs", f'id.as_ref() == "transfer.new-{kind}.name"'))

    def test_restore_uses_ids_and_direct_leaf_lookups(self):
        check = check_architecture.local_panel_errors
        path = "session/startup_restore_runtime.rs"
        self.assertTrue(check(path, "self.session\n.ordered_sessions().into_iter().find(f)"))
        self.assertFalse(check(path, "self.session.session_info(id)"))
        self.assertFalse(check(path, "self.session.ordered_session_ids()"))

    def test_property_replies_cannot_match_by_session_and_path_alone(self):
        check = check_architecture.transfer_state_errors
        path = "transfers/transfer_events/documents.rs"
        for operation in ("load", "update"):
            call = f"transfer.complete_properties_{operation}(\n"
            self.assertTrue(check(path, call + "job_session_id.as_deref(), path)"))
            self.assertFalse(check(path, call + "context.event_id, job_session_id.as_deref(), path)"))

    def test_editor_tab_reads_and_writes_share_content(self):
        check = check_architecture.transfer_state_errors
        state = "transfers/state/editor.rs"
        self.assertTrue(check(state, "self.editor.workspace.clone()?"))
        self.assertTrue(check(state, "fn editor_tab_snapshot(id: &str) -> Option<TransferEditorState>"))
        self.assertFalse(check(state, "fn editor_tab(id: &str) -> Option<&TransferEditorState>"))
        lifecycle = "pages/transfers/editor/lifecycle.rs"
        self.assertTrue(check(lifecycle, "snapshot.content.to_string()"))
        self.assertFalse(check(lifecycle, "let content = tab.content.clone(); move || content.as_str().len()"))

    def test_transfer_admission_does_not_clone_historical_job_ids(self):
        check = check_architecture.transfer_state_errors
        path = "transfers/state/admission.rs"
        copy = "jobs.iter()\n.enumerate().map(|(i, job)| (job.id.clone(), i)).collect()"
        self.assertTrue(check(path, copy))
        self.assertFalse(check(path, "self.tasks.enqueue(job.id.clone(), direction, task)"))
        self.assertFalse(check("transfers/state/tests.rs", copy))

    def test_property_catalogs_are_borrowed_and_fields_are_local(self):
        self.assertTrue(check_architecture.local_panel_errors(
            "text_inputs.rs", 'id.strip_prefix("transfer.properties.")'))
        for path in ("pages/transfers/properties_dialog.rs", "pages/transfers/properties.rs", "file_manager/properties.rs"):
            self.assertTrue(check_architecture.transfer_state_errors(path, "t.properties_dialog()\n.cloned()"))
            self.assertFalse(check_architecture.transfer_state_errors(path, "t.properties_dialog()"))

    def test_saved_connection_id_lookups_use_the_catalog(self):
        scan = check_architecture.scans_saved_connections_by_id
        records = "self.connection_state\n   .connections().iter()"
        self.assertTrue(scan(records + ".find(|row| &row.id == id)"))
        self.assertTrue(scan(records + ".any(|c| c.id == config.key)"))
        self.assertFalse(scan(records + ".find(|row| row.name == name)"))
        self.assertFalse(scan(records + ".any(|c| c.id == id && c.recording.is_some())"))
        self.assertFalse(scan("state.connection_by_id(id)"))

    def test_keyword_validation_is_shared_with_the_terminal(self):
        check = check_architecture.keyword_editor_errors
        self.assertTrue(check("terminal/keyword_highlight_popup/session_draft.rs", "struct SessionValidation {}"))
        path = "terminal/keyword_highlight_popup.rs"
        self.assertTrue(check(path, "validation::validate_keyword_highlight_patterns(&patterns)"))
        self.assertFalse(check(path, "input.validate(policy)"))

    def test_sync_preview_groups_borrow_members(self):
        check = check_architecture.sync_preview_errors
        self.assertTrue(check("groups.iter_mut().find(|group| matches(group))"))
        self.assertTrue(check("group.conflicts.push(conflict.clone());"))
        self.assertFalse(check("groups[*position].conflicts.push(conflict);"))

    def test_remote_status_cards_stay_in_presentation(self):
        check = check_architecture.remote_status_errors
        for control in ["vnc-key-once", "rdp-cert-reject"]:
            self.assertTrue(check("remote_desktop/view.rs", f'format!("{control}-{{session_id}}")'))
        self.assertTrue(check("remote_desktop/view.rs", "session.vnc_key_request.clone()"))
        self.assertFalse(check("remote_desktop/view.rs", "status::server_key(palette, request)"))

    def test_remote_recovery_policy_stays_ui_independent(self):
        check = check_architecture.remote_policy_errors
        path = "remote_desktop/runtime/lifecycle.rs"
        self.assertTrue(check(path, "fn rdp_reconnect_delay(attempt: u32, jitter_ms: u64)"))
        self.assertFalse(check(path, "nyaterm_remote_desktop::rdp_reconnect_delay(attempt, jitter_ms)"))

    def test_notes_observe_terminal_context_only_for_runbooks(self):
        check = check_architecture.note_editor_errors
        self.assertTrue(check("notes/editor.rs", "fn new() { cx.observe(&app, |_, _, cx| cx.notify()) }"))
        self.assertFalse(check("notes/editor.rs", "target_observation: Option<Subscription>"))

    def test_sync_history_render_borrows_sorted_entries(self):
        check = check_architecture.cloud_form_errors
        path = "layout/sync_history_panel.rs"
        for expr in ["history().to_vec()", "history_expanded().clone()", "history.sort_by_key(key)",
                     "serde_json::to_string_pretty(&entry)"]:
            self.assertTrue(check(path, expr))
        self.assertFalse(check(path, "let displayed = history.clone();"))
        self.assertTrue(check("view_widgets/rows.rs", "fn cloud_sync_history_row("))

    def test_sync_cards_share_conflict_presentation(self):
        check = check_architecture.cloud_form_errors
        for path in ["layout/sync_history_panel.rs", "pages/settings/sync_backup/cloud_sync/mod.rs"]:
            self.assertTrue(check(path, "CloudConflictKind::RemoteInconsistent"))
            self.assertFalse(check(path, "ConflictCard { layout, preview }"))
        self.assertTrue(check("sync/state.rs", "conflict: Option<CloudSyncConflictState>"))
        self.assertFalse(check("sync/state.rs", "conflict: Option<Arc<CloudSyncConflictState>>"))

    def test_cloud_provider_catalog_stays_in_settings_presentation(self):
        check = check_architecture.cloud_form_errors
        path = "pages/settings/sync_backup/cloud_sync/mod.rs"
        self.assertTrue(check(path, 'fn cloud_sync_provider_label(provider: &str)'))
        self.assertTrue(check(path, '("webdav", "WebDAV")'))
        self.assertFalse(check(path, "provider_options()"))
        self.assertTrue(check("selects.rs", '"cloud-provider-select" => {}'))

    def test_sync_preview_edits_stay_in_the_preview_panel(self):
        check = check_architecture.cloud_form_errors
        self.assertTrue(check("pages/settings/panel/mod.rs", "cloud_sync_conflict_choices: BTreeMap"))
        path = "pages/settings/sync_backup/cloud_sync/preview.rs"
        self.assertTrue(check(path, "CloudSyncPreviewAction::ToggleRow(i, checked)"))
        self.assertFalse(check(path, "PreviewCommand::Resolve(decisions)"))

    def test_cloud_panel_receives_display_fields_only(self):
        check = check_architecture.cloud_form_errors
        path = "pages/settings/panel/snapshot.rs"
        for field in ["CloudSyncSettings", "CloudSyncSecretDraft", "CloudSyncState"]:
            self.assertTrue(check(path, f"state: Arc<{field}>"))
        self.assertTrue(check("pages/settings/flush.rs", "self.cloud_sync.pending_settings()"))
        self.assertFalse(check(path, "sync.pending_validation_key()"))
        preview = "pages/settings/sync_backup/cloud_sync/preview.rs"
        self.assertTrue(check(preview, "summary.conflicts.clone()"))
        self.assertFalse(check(preview, "let conflicts = &summary.conflicts"))

    def test_cloud_forms_use_one_provider_validation_policy(self):
        check = check_architecture.cloud_form_errors
        path = "settings/settings_runtime/draft/validation.rs"
        self.assertTrue(check(path, "self.cloud_sync.pending_settings()"))
        self.assertTrue(check(path, 'Some("settings.s3CredentialsIncomplete")'))
        self.assertTrue(check("sync/state.rs", "fn cloud_sync_drive_validation_key("))
        self.assertFalse(check(path, "self.cloud_sync.pending_validation_key()"))

    def test_startup_rows_keep_the_shared_catalog_and_local_binding(self):
        check = check_architecture.settings_choice_errors
        path = "pages/settings/workspace/startup.rs"
        self.assertTrue(check(path, "self.settings.startup_options.to_vec()"))
        self.assertTrue(check(path, "build_group_path(groups, parent)"))
        self.assertTrue(check("selects.rs", 'id.strip_prefix("settings.startup.target.")'))
        self.assertFalse(check(path, "catalog.choices(index, target)"))

    def test_settings_forms_borrow_source_lists(self):
        check = check_architecture.settings_choice_errors
        path = "pages/settings/inputs.rs"
        for expr in ["self.ai.pending_settings()", "self.ai.settings_config().clone()",
                     "config.terminal_ai_actions.clone()", "config.file_ai_actions.clone()",
                     "self.settings.summary().clone()"]:
            self.assertTrue(check(path, expr))
        self.assertFalse(check(path, "let config = self.ai.settings_config();"))
        self.assertFalse(check(path, "#[cfg(test)] let old = self.ai.settings_config().clone();"))

    def test_settings_snapshot_rejects_registry_and_panel_copies(self):
        check = check_architecture.settings_choice_errors
        for kind in ["text", "number"]:
            self.assertTrue(check("pages/settings/flush.rs", f"self.{kind}_input_fields_snapshot()"))
            self.assertTrue(check("pages/settings/panel/mod.rs", f"snapshot.{kind}_inputs.clone()"))
        self.assertFalse(check("pages/settings/flush.rs", "self.text_inputs.settings_number_fields()"))

    def test_settings_section_fields_do_not_reenter_the_global_dispatcher(self):
        check = check_architecture.settings_choice_errors
        for field in ["transfer.editor-type", "terminal.wrap-mode", "recording.rotation",
                      "security.host-key-policy", "interaction.default-encoding"]:
            self.assertTrue(check("selects.rs", f'"settings.{field}" => change(value)'))
        self.assertFalse(check("selects.rs", '"settings.terminal.local-shell-preset" => change(value)'))

    def test_settings_choices_keep_one_owner_for_both_controls(self):
        check = check_architecture.settings_choice_errors
        for option in ["settings-keyword-regex-engine", "appearance-theme-mode", "appearance-cursor-style",
                       "settings.interaction.terminal-right-click-action"]:
            self.assertTrue(check("selects.rs", f'"{option}" => change(value)'))
            self.assertFalse(check("pages/settings/terminal/keywords.rs", f'"{option}"'))
        self.assertTrue(check("pages/settings/panel/mod.rs", "select_subscriptions: Vec<Subscription>"))

    def test_keyword_rows_and_preview_use_settings_presentation(self):
        check = check_architecture.keyword_editor_errors
        path = "pages/settings/terminal/keywords.rs"
        self.assertTrue(check(path, "self.terminal_background(cx)"))
        self.assertTrue(check(path, "builtin_keyword_rule_ids().iter()"))
        self.assertFalse(check(path, "self.settings.keyword_terminal_colors()"))

    def test_keyword_input_is_local_to_the_row(self):
        check = check_architecture.keyword_editor_errors
        self.assertTrue(check("text_inputs.rs", 'id.strip_prefix("keyword.highlight.")'))
        self.assertFalse(check("text_inputs.rs", 'id.strip_prefix("remote.")'))

    def test_keyword_settings_share_the_configuration(self):
        check = check_architecture.keyword_editor_errors
        self.assertTrue(check("pages/settings/flush.rs", "self.settings.keyword_config().clone()"))
        self.assertTrue(check("pages/settings/panel/mod.rs", "panel.settings.keyword_config().rules.clone()"))
        self.assertFalse(check("pages/settings/terminal/keywords.rs", "let config = self.settings.keyword_config.clone()"))

    def test_keyword_selection_reuses_the_list(self):
        check = check_architecture.keyword_editor_errors
        path = "terminal/keyword_highlight_popup.rs"
        self.assertTrue(check(path, "fn sync_list() { self.global.clone() }"))
        self.assertFalse(check(path, "fn sync_list() { delegate.set_rules(&self.session, &self.global, dirty) }"))
        self.assertTrue(check("terminal/keyword_highlight_popup/list.rs", "self.rule_at(ix).cloned()"))

    def test_docker_details_render_outside_the_workspace(self):
        check = check_architecture.docker_details_errors
        path = "pages/remote/docker/details.rs"
        self.assertTrue(check(path, "impl Render for DockerDetailsView"))
        self.assertTrue(check(path, "app.remote_ops.docker_presentation()"))
        self.assertFalse(check(path, "app.remote_ops.docker_details_snapshot()"))

    def test_quick_switch_keeps_independent_search_projections(self):
        check = check_architecture.quick_switch_errors
        path = "panels/quick_switch_overlay.rs"
        self.assertTrue(check(path, "session_key: Vec<String>"))
        self.assertTrue(check(path, "sessions.extend(self.connections.iter().cloned());"))
        self.assertFalse(check(path, "sessions.search_with_saved(&self.connections, &query)"))
        self.assertTrue(check("shell/quick_switch_runtime.rs",
                             "QuickSwitchItem::Connection { connection: Arc::new(connection.clone()) }"))

    def test_plugin_windows_share_catalog_publications(self):
        check = check_architecture.plugin_catalog_errors
        self.assertTrue(check("plugins/process.rs", "snapshot: CatalogSnapshot,"))
        self.assertTrue(check("plugins/view.rs", "fn catalog(&self) -> manager::CatalogSnapshot"))
        self.assertFalse(check("plugins/view.rs", "fn catalog(&self) -> Arc<CatalogSnapshot>"))
        self.assertFalse(check("plugins/process.rs", "snapshot: Arc<CatalogSnapshot>,"))

    def test_recording_rows_render_from_local_snapshots(self):
        check = check_architecture.recording_index_errors
        path = "panels/recording_panel/row.rs"
        self.assertTrue(check(path, "owner: WeakEntity<NyaTermApp>"))
        self.assertTrue(check(path, "recording_file_session_info(file)"))
        self.assertTrue(check("panels/recording_panel.rs", "rows[index].clone()"))
        self.assertFalse(check(path, "RecordingRow::Session(&rows[index])"))

    def test_recording_search_is_local(self):
        self.assertTrue(check_architecture.local_panel_errors(
            "text_inputs.rs", 'id.as_ref() == "recording.search"'))

    def test_recording_rename_uses_local_input_and_library_policy(self):
        self.assertTrue(check_architecture.local_panel_errors(
            "text_inputs.rs", 'id.as_ref() == "recording.rename"'))
        check = check_architecture.recording_index_errors
        path = "panels/recording_panel.rs"
        for source in ("self.open_form_dialog(", "safe_recording_name(&name)", "app.text_input_box("):
            self.assertTrue(check(path, source))
        self.assertFalse(check(path, "lib.rename_from_display_name(&source, &name, active)"))

    def test_playback_worker_stays_outside_desktop(self):
        check = check_architecture.recording_index_errors
        for source in ("reader.next_playback_event()", "filter: PlaybackTextFilter"):
            self.assertTrue(check("recording/playback/worker.rs", source))
        self.assertFalse(check("recording/playback.rs", "Playback::prepare(reader, paths, options)"))

    def test_playback_does_not_scan_the_library_for_each_segment(self):
        check = check_architecture.recording_index_errors
        path = "recording/playback.rs"
        self.assertTrue(check(path, "for path in paths.iter() { let entry = files.iter().find(f) }"))
        self.assertFalse(check(path, "index.playback_metadata(&paths)"))

    def test_session_counts_skip_list_projection(self):
        check = check_architecture.projects_sessions_for_count
        self.assertTrue(check("self.session.ordered_sessions().len()"))
        self.assertTrue(check("self.session\n.ordered_sessions()\n.is_empty()"))
        self.assertFalse(check("self.session.ordered_sessions().iter()"))
        self.assertFalse(check("self.session.catalog_len()"))

    def test_android_discovery_borrows_drafts(self):
        check = check_architecture.local_panel_errors
        for source in ("state.active_editor_draft()", "state.editor_draft_ref()\n.cloned()"):
            self.assertTrue(check("android/runtime.rs", source))
        self.assertFalse(check("android/runtime.rs", "state.editor_draft_ref().is_some()"))

    def test_legitimate_adapters_tests_and_unrelated_ids_are_allowed(self):
        for path, source in (
            ("text_inputs.rs", 'id.strip_prefix("quick-command.ai-prompt")'),
            ("selects.rs", 't!("networktools.common.title"); // id == "sync.groups.search"'),
            ("panels/import_wizard/tests.rs", "cx.observe(&app, f)"),
            ("networktools/config.rs", "#[cfg(test)]\nmod tests {\n cx.observe(&app, f);\n}"),
            ("networktools/port_scan/view.rs", "cx.observe(&app.settings_panel, f)"),
            ("networktools/port_scan/run.rs", "cx.observe(&app, f)"),
            ("sync_input/window.rs", "impl NyaTermApp { fn open(&self) {} }"),
            ("local_form/window.rs", "cx.observe(&app.settings_panel, changed)"),
            ("sync_input/view.rs", 'form.input("sync.groups.search", seed, setup, changed, cx)'),
        ):
            with self.subTest(path=path):
                self.assertEqual(check_architecture.local_panel_errors(path, source), [])


class PluginDependencyTests(unittest.TestCase):
    def check_dependencies(self, sdk, host, overrides=None):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "Cargo.toml").write_text(
                '[workspace.dependencies]\nhidden-transport = { package = "nyaterm-transport", version = "1" }\n',
                encoding="utf-8",
            )
            crates = (
                "nyaterm-executor", "nyaterm-host-tools-gpui",
                "nyaterm-terminal-gpui", "nyaterm-terminal-runtime",
                "nyaterm-i18n", "nyaterm-completion-runtime", "nyaterm-automation-runtime",
                "nyaterm-files", "nyaterm-recording", "nyaterm-remote-ops",
                "nyaterm-core", "nyaterm-android", "nyaterm-x11", "nyaterm-browser", "nyaterm-mosh", "nyaterm-et",
                "nyaterm-transport", "nyaterm-terminal", "nyaterm-store", "nyaterm-sync",
                "nyaterm-remote-desktop", "nyaterm-desktop", "nyaterm-plugin-api", "nyaterm-plugin-host",
                "nyaterm-mcp-host", "nyaterm-agent-client",
                "nyaterm-ai-client", "nyaterm-cloud-storage", "nyaterm-updater", "nyaterm-preview", "nyaterm-translation-client",
            )
            crates = (*crates, "nyaterm-windows-rdp", *check_architecture.PRESENTATION_DEPENDENCIES)
            for crate in crates:
                directory = root / "crates" / crate
                directory.mkdir(parents=True)
                document = sdk if crate == "nyaterm-plugin-api" else host if crate == "nyaterm-plugin-host" else ""
                document = (overrides or {}).get(crate, document)
                (directory / "Cargo.toml").write_text(document, encoding="utf-8")
            with patch.object(check_architecture, "ROOT", root):
                return check_architecture.dependency_errors()

    def test_locale_access_stays_in_the_shared_catalog(self):
        for crate in ("nyaterm-desktop", "nyaterm-connections-gpui", "nyaterm-host-tools-gpui"):
            with self.subTest(crate=crate):
                errors = self.check_dependencies("", "", {
                    crate: '[target.\'cfg(windows)\'.dev-dependencies]\nbackend = { package = "rust-i18n", version = "4" }\n',
                })
                self.assertEqual(errors, [f"crate_boundary: {crate} must use nyaterm-i18n for locale access"])

    def test_plugin_version_selection_stays_out_of_desktop(self):
        errors = self.check_dependencies("", "", {
            "nyaterm-desktop": '[dependencies]\nversions = { package = "semver", version = "1" }\n',
        })
        self.assertEqual(errors, ["crate_boundary: keep plugin version selection outside nyaterm-desktop"])

    def test_platform_dependencies_are_limited_to_target_builds_and_tests(self):
        for crate, dependencies in check_architecture.PLATFORM_DEPENDENCIES.items():
            for package in dependencies:
                for section in ("dependencies", "build-dependencies", "dev-dependencies",
                                "target.'cfg(windows)'.dependencies"):
                    with self.subTest(crate=crate, package=package, section=section):
                        errors = self.check_dependencies("", "", {crate:
                            f'[{section}]\nalias = {{ package = "{package}", version = "1" }}\n'})
                        self.assertEqual(errors, [
                            f"platform_dependency: {crate} must scope {package} to its target"
                        ] if section in {"dependencies", "build-dependencies"} else [])

    def test_feature_presentations_reject_runtime_and_cross_feature_dependencies(self):
        forbidden = {"nyaterm-desktop", "nyaterm-store", "nyaterm-transport", "nyaterm-browser", "gpui-kit", "gpui-base"}
        for source, extra in check_architecture.PRESENTATION_DEPENDENCIES.items():
            allowed = check_architecture.PRESENTATION_BASE | extra | {"gpui", "gpui-platform"}
            targets = allowed | forbidden | set(check_architecture.PRESENTATION_DEPENDENCIES)
            for target in sorted(targets):
                for section in ["dependencies", "dev-dependencies", "build-dependencies", "target.'cfg(windows)'.dev-dependencies"]:
                    with self.subTest(source=source, target=target, section=section):
                        errors = self.check_dependencies("", "", {source:
                            f'[{section}]\nhidden = {{ package = "{target}", version = "1" }}\n'})
                        self.assertEqual(errors, [] if target in allowed else [
                            f"crate_boundary: {source} must not depend on {target}"])

    def test_executor_and_host_tools_boundaries_include_aliases_and_test_dependencies(self):
        allowed_host_tools = {"nyaterm-core", "nyaterm-executor", "nyaterm-i18n", "nyaterm-remote-ops", "nyaterm-ui", "gpui", "gpui-platform"}
        packages = allowed_host_tools | {"nyaterm-desktop", "nyaterm-store", "nyaterm-transport", "gpui-kit", "gpui-component", "gpui-base"}
        for source in ["nyaterm-executor", "nyaterm-host-tools-gpui"]:
            for target in sorted(packages):
                for section in ["dependencies", "dev-dependencies", "build-dependencies", "target.'cfg(windows)'.dev-dependencies"]:
                    with self.subTest(source=source, target=target, section=section):
                        errors = self.check_dependencies("", "", {source:
                            f'[{section}]\nhidden = {{ package = "{target}", version = "1" }}\n'})
                        allowed = source == "nyaterm-host-tools-gpui" and target in allowed_host_tools
                        self.assertEqual(errors, [] if allowed else [f"crate_boundary: {source} must not depend on {target}"])
            self.assertEqual(self.check_dependencies("", "", {source:
                '[dev-dependencies]\nhidden-transport.workspace = true\n'}),
                [f"crate_boundary: {source} must not depend on nyaterm-transport"])

    def test_catalog_and_runtime_dependencies_include_aliased_dev_and_target_entries(self):
        runtimes = {"nyaterm-completion-runtime", "nyaterm-automation-runtime"}
        for source in ["nyaterm-i18n", "nyaterm-mosh", "nyaterm-et", *sorted(runtimes)]:
            for target in ["nyaterm-core", "nyaterm-desktop", "nyaterm-store", "nyaterm-ui", "nyaterm-commands-gpui", "nyaterm-i18n", *sorted(runtimes), "gpui_platform"]:
                for section in ["dependencies", "dev-dependencies", "build-dependencies", "target.'cfg(windows)'.dev-dependencies"]:
                    with self.subTest(source=source, target=target, section=section):
                        errors = self.check_dependencies("", "", {source:
                            f'[{section}]\nhidden = {{ package = "{target}", version = "1" }}\n'})
                        allowed = source in runtimes and target == "nyaterm-core"
                        expected = [] if allowed else [f"crate_boundary: {source} must not depend on {target.replace('_', '-')}" ]
                        self.assertEqual(errors, expected)
            self.assertEqual(self.check_dependencies("", "", {source:
                '[dev-dependencies]\nhidden-transport.workspace = true\n'}),
                [f"crate_boundary: {source} must not depend on nyaterm-transport"])

        for runtime in sorted(runtimes):
            self.assertEqual(self.check_dependencies("", "", {"nyaterm-core":
                f'[dev-dependencies]\nhidden = {{ package = "{runtime}", version = "1" }}\n'}),
                [f"crate_boundary: nyaterm-core must not depend on {runtime}"])

    def test_terminal_runtime_accepts_only_its_four_workspace_dependencies(self):
        allowed = {"nyaterm-core", "nyaterm-terminal", "nyaterm-transport", "nyaterm-recording"}
        for package in sorted(allowed | {"nyaterm-desktop", "nyaterm-terminal-gpui", "nyaterm-ui", "nyaterm-store", "nyaterm-files", "gpui-platform"}):
            for section in ["dependencies", "dev-dependencies", "build-dependencies", "target.'cfg(windows)'.dev-dependencies"]:
                with self.subTest(package=package, section=section):
                    errors = self.check_dependencies("", "", {"nyaterm-terminal-runtime":
                        f'[{section}]\nhidden = {{ package = "{package}", version = "1" }}\n'})
                    self.assertEqual(errors, [] if package in allowed else [
                        f"crate_boundary: nyaterm-terminal-runtime must not depend on {package}"])

    def test_terminal_runtime_never_becomes_a_lower_level_dependency(self):
        for crate in ["nyaterm-core", "nyaterm-terminal", "nyaterm-transport", "nyaterm-recording", "nyaterm-files", "nyaterm-remote-ops"]:
            with self.subTest(crate=crate):
                errors = self.check_dependencies("", "", {crate:
                    '[dev-dependencies]\nhidden = { package = "nyaterm-terminal-runtime", version = "1" }\n'})
                self.assertEqual(errors, [f"crate_boundary: {crate} must not depend on nyaterm-terminal-runtime"])

    def test_guest_and_host_keep_their_allowed_dependencies(self):
        self.assertEqual(self.check_dependencies(
            '[dependencies]\nwit-bindgen = "0.49"\n',
            '[dependencies]\nnyaterm-core = "1"\nnyaterm-store = "1"\nwasmtime = "39"\n',
        ), [])

    def test_workspace_alias_cannot_hide_sdk_transport_dependency(self):
        errors = self.check_dependencies('[dependencies]\nhidden-transport.workspace = true\n', "")
        self.assertEqual(errors, ["crate_boundary: nyaterm-plugin-api must not depend on nyaterm-transport"])

    def test_target_and_build_aliases_cannot_hide_presentation_dependencies(self):
        errors = self.check_dependencies(
            '[target.\'cfg(windows)\'.dev-dependencies]\npresentation = { package = "gpui-base", version = "1" }\n',
            '[build-dependencies]\nshell = { package = "nyaterm-desktop", version = "1" }\n',
        )
        self.assertCountEqual(errors, [
            "crate_boundary: nyaterm-plugin-api must not depend on gpui-base",
            "crate_boundary: nyaterm-plugin-host must not depend on nyaterm-desktop",
        ])

    def test_transport_cannot_depend_on_business_crates_even_through_aliases(self):
        for crate in ["nyaterm-files", "nyaterm-recording", "nyaterm-remote-ops", "nyaterm-tunnels-gpui"]:
            with self.subTest(crate=crate):
                errors = self.check_dependencies("", "", {"nyaterm-transport":
                    f'[target.\'cfg(windows)\'.dev-dependencies]\nhidden = {{ package = "{crate}", version = "1" }}\n'})
                self.assertEqual(errors, [f"crate_boundary: nyaterm-transport must not depend on {crate}"])

    def test_business_crates_remain_independent_and_recording_needs_no_transport(self):
        for source, target in [("nyaterm-files", "nyaterm-remote-ops"),
                               ("nyaterm-remote-ops", "nyaterm-recording"),
                               ("nyaterm-recording", "nyaterm-transport")]:
            with self.subTest(source=source, target=target):
                errors = self.check_dependencies("", "", {source:
                    f'[dependencies]\nhidden = {{ package = "{target}", version = "1" }}\n'})
                self.assertEqual(errors, [f"crate_boundary: {source} must not depend on {target}"])

    def test_native_adapters_accept_core_and_network_dependencies(self):
        for crate in ["nyaterm-ai-client", "nyaterm-cloud-storage", "nyaterm-updater", "nyaterm-preview", "nyaterm-translation-client"]:
            with self.subTest(crate=crate):
                self.assertEqual(self.check_dependencies("", "", {crate:
                    '[dependencies]\nnyaterm-core = "1"\nreqwest = "0.13"\ntokio = "1"\n'}), [])

    def test_native_adapters_accept_external_wire_contract_but_reject_application_dependencies(self):
        allowed = {"nyaterm-core", "nyaterm-native-protocol"}
        for source in ["nyaterm-android", "nyaterm-x11", "nyaterm-browser"]:
            self.check_native_wire_dependencies(source, allowed)

        self.assertEqual(self.check_dependencies("", "", {"nyaterm-ai-client":
            '[dependencies]\nhidden = { package = "nyaterm-native-protocol", version = "1" }\n'}),
            ["crate_boundary: nyaterm-ai-client must not depend on nyaterm-native-protocol"])

    def check_native_wire_dependencies(self, source, allowed):
        for target in sorted(allowed | {"nyaterm-desktop", "nyaterm-transport", "nyaterm-files",
                                       "nyaterm-store", "nyaterm-ui", "gpui-platform"}):
            for section in ["dependencies", "dev-dependencies", "build-dependencies",
                            "target.'cfg(windows)'.dependencies",
                            "target.'cfg(windows)'.dev-dependencies",
                            "target.'cfg(windows)'.build-dependencies"]:
                with self.subTest(source=source, target=target, section=section):
                    errors = self.check_dependencies("", "", {source:
                        f'[{section}]\nhidden = {{ package = "{target}", version = "1" }}\n'})
                    self.assertEqual(errors, [] if target in allowed else [
                        f"crate_boundary: {source} must not depend on {target}"])

    def test_native_adapters_reject_all_other_project_crates_in_every_dependency_category(self):
        for source in ["nyaterm-ai-client", "nyaterm-cloud-storage", "nyaterm-updater", "nyaterm-preview", "nyaterm-translation-client"]:
            for target in ["nyaterm-desktop", "nyaterm-store", "nyaterm-ui",
                           "nyaterm-transport", "nyaterm-files", "nyaterm-sync",
                           "nyaterm-recording", "nyaterm-remote-ops",
                           *[crate for crate in ["nyaterm-ai-client", "nyaterm-cloud-storage", "nyaterm-updater", "nyaterm-preview", "nyaterm-translation-client"]
                             if crate != source]]:
                for section in ["dependencies", "dev-dependencies", "build-dependencies",
                                "target.'cfg(windows)'.dependencies",
                                "target.'cfg(windows)'.dev-dependencies",
                                "target.'cfg(windows)'.build-dependencies"]:
                    with self.subTest(source=source, target=target, section=section):
                        errors = self.check_dependencies("", "", {source:
                            f'[{section}]\nhidden = {{ package = "{target}", version = "1" }}\n'})
                        self.assertEqual(errors, [f"crate_boundary: {source} must not depend on {target}"])

    def test_workspace_alias_cannot_hide_native_adapter_transport_dependency(self):
        for crate in ["nyaterm-ai-client", "nyaterm-cloud-storage", "nyaterm-updater", "nyaterm-preview", "nyaterm-translation-client"]:
            with self.subTest(crate=crate):
                errors = self.check_dependencies("", "", {crate:
                    '[dev-dependencies]\nhidden-transport.workspace = true\n'})
                self.assertEqual(errors, [f"crate_boundary: {crate} must not depend on nyaterm-transport"])

    def test_native_adapters_reject_aliased_gpui_platform_and_components(self):
        for crate in ["nyaterm-ai-client", "nyaterm-cloud-storage", "nyaterm-updater", "nyaterm-preview", "nyaterm-translation-client"]:
            for package in ["gpui", "gpui_platform", "gpui-kit", "gpui-base"]:
                with self.subTest(crate=crate, package=package):
                    errors = self.check_dependencies("", "", {crate:
                        f'[target.\'cfg(windows)\'.dev-dependencies]\nhidden = {{ package = "{package}", version = "1" }}\n'})
                    normalized = package.replace("_", "-")
                    self.assertEqual(errors, [f"crate_boundary: {crate} must not depend on {normalized}"])

    def test_agent_and_mcp_adapters_enforce_dependencies_in_all_categories(self):
        sections = ["dependencies", "dev-dependencies", "build-dependencies",
                    "target.'cfg(windows)'.dependencies", "target.'cfg(windows)'.dev-dependencies",
                    "target.'cfg(windows)'.build-dependencies"]
        for source in ["nyaterm-agent-client", "nyaterm-mcp-host"]:
            allowed = {"nyaterm-core"}
            if source == "nyaterm-mcp-host":
                allowed.add("nyaterm-mcp-protocol")
            for target in ["nyaterm-core", "nyaterm-mcp-protocol", "nyaterm-agent-client",
                           "nyaterm-mcp-host", "nyaterm-ai-client", "nyaterm-desktop",
                           "nyaterm-store", "nyaterm-transport", "nyaterm-files",
                           "gpui", "gpui_platform", "gpui-kit"]:
                if source == target:
                    continue
                for section in sections:
                    with self.subTest(source=source, target=target, section=section):
                        errors = self.check_dependencies("", "", {source:
                            f'[{section}]\nhidden = {{ package = "{target}", version = "1" }}\n'})
                        expected = [] if target in allowed else [f"crate_boundary: {source} must not depend on {target.replace('_', '-')}" ]
                        self.assertEqual(errors, expected)
            self.assertEqual(self.check_dependencies("", "", {source:
                '[dev-dependencies]\nhidden-transport.workspace = true\n'}),
                [f"crate_boundary: {source} must not depend on nyaterm-transport"])


    def test_terminal_presentation_accepts_ui_but_rejects_reverse_dependencies(self):
        for section in ["dependencies", "dev-dependencies", "build-dependencies",
                        "target.'cfg(windows)'.dependencies", "target.'cfg(windows)'.dev-dependencies",
                        "target.'cfg(windows)'.build-dependencies"]:
            for package in ["nyaterm-desktop", "nyaterm-store", "nyaterm-files",
                            "nyaterm-core", "nyaterm-terminal", "nyaterm-ui", "gpui"]:
                with self.subTest(section=section, package=package):
                    errors = self.check_dependencies("", "", {"nyaterm-terminal-gpui":
                        f'[{section}]\nhidden = {{ package = "{package}", version = "1" }}\n'})
                    expected = [f"crate_boundary: nyaterm-terminal-gpui must not depend on {package}"] if package in {"nyaterm-desktop", "nyaterm-store", "nyaterm-files"} else []
                    self.assertEqual(errors, expected)
        self.assertEqual(self.check_dependencies("", "", {"nyaterm-terminal-gpui":
            '[dev-dependencies]\nhidden-transport.workspace = true\n'}),
            ["crate_boundary: nyaterm-terminal-gpui must not depend on nyaterm-transport"])


if __name__ == "__main__":
    unittest.main()
