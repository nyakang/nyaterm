use super::TransferPathPart;
use crate::features::NyaTermApp;
use crate::models::{TransferBrowserContextTarget, TransferPathPromptKind};
use gpui::Context;
use nyaterm_files::file_browser::creation::Kind as CreateKind;
use nyaterm_files::sftp::SftpFileEntry;
use nyaterm_i18n::t;
use nyaterm_ui::NyaMenuItem;

impl NyaTermApp {
    fn transfer_context_action_bar(
        &mut self,
        has_target: bool,
        cx: &mut Context<Self>,
    ) -> NyaMenuItem {
        use super::context_menu_policy::transfer_action_bar_enabled;

        let selection_count = if has_target {
            self.selected_transfer_entries().len()
        } else {
            0
        };
        let can_paste = self.can_paste_transfer_file_clipboard(cx);
        let [can_cut, can_copy, can_paste, can_rename, can_delete] =
            transfer_action_bar_enabled(selection_count, can_paste);
        NyaMenuItem::action_bar([
            NyaMenuItem::action(t!("menu.cut"))
                .icon("icons/scissors.svg")
                .disabled(!can_cut)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.capture_transfer_file_clipboard(true, cx);
                })),
            NyaMenuItem::action(t!("menu.copy"))
                .icon("icons/copy.svg")
                .disabled(!can_copy)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.capture_transfer_file_clipboard(false, cx);
                })),
            NyaMenuItem::action(t!("menu.paste"))
                .icon("icons/menu/paste.svg")
                .disabled(!can_paste)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.paste_transfer_file_clipboard(window, cx);
                })),
            NyaMenuItem::action(t!("fileExplorer.cmRename"))
                .icon("icons/edit.svg")
                .disabled(!can_rename)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_transfer_rename_dialog(window, cx);
                })),
            NyaMenuItem::action(t!("fileExplorer.cmDelete"))
                .icon("icons/delete.svg")
                .danger()
                .disabled(!can_delete)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_selected_transfer_delete_dialog(window, cx);
                })),
        ])
    }

    pub(in crate::features::pages::transfers) fn transfer_browser_context_menu_items(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Vec<NyaMenuItem> {
        match self.transfer.browser_view().context_target.clone() {
            TransferBrowserContextTarget::CurrentDirectory => {
                self.transfer_browser_current_context_menu_items(cx)
            }
            TransferBrowserContextTarget::ParentDirectory => {
                self.transfer_browser_parent_context_menu_items(cx)
            }
            TransferBrowserContextTarget::Entry(path) => {
                if self.transfer.rename_dialog_is_open() {
                    return Vec::new();
                }
                let Some(entry) = (if self.settings.summary().ui_file_explorer_view_mode
                    == nyaterm_core::TransferBrowserViewMode::Tree
                {
                    self.selected_transfer_entry()
                } else {
                    self.transfer
                        .browser_view()
                        .entries
                        .iter()
                        .find(|entry| entry.matches_identity(&path))
                        .cloned()
                }) else {
                    return Vec::new();
                };
                self.transfer_browser_entry_context_menu_items(entry, cx)
            }
            TransferBrowserContextTarget::Suppressed => Vec::new(),
        }
    }

    pub(in crate::features::pages::transfers) fn transfer_browser_current_context_menu_items(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Vec<NyaMenuItem> {
        use super::context_menu_policy::{
            TransferContextMenuAction as Action, TransferContextMenuNode as Node,
            transfer_current_directory_context_menu_policy, transfer_visible_context_menu_nodes,
        };

        let policy = transfer_current_directory_context_menu_policy(
            self.transfer_context_terminal_available(),
        );
        let target_directory = self.transfer_browser_operation_target_directory();
        let local_backend = self.session.active_file_browser_backend()
            == Some(nyaterm_files::file_browser::FileBrowserBackendKind::Local);
        let mut items = Vec::with_capacity(policy.len() + 2);
        if !local_backend {
            items.push(self.transfer_context_action_bar(false, cx));
            items.push(NyaMenuItem::separator());
        }
        let backend = if local_backend {
            nyaterm_files::file_browser::FileBrowserBackendKind::Local
        } else {
            nyaterm_files::file_browser::FileBrowserBackendKind::Remote
        };
        for node in transfer_visible_context_menu_nodes(
            policy,
            backend,
            self.browser_supports_ordinary_transfer(),
        ) {
            let item = match node {
                Node::Separator => NyaMenuItem::separator(),
                Node::Action(Action::Refresh) => NyaMenuItem::action(t!("fileExplorer.cmRefresh"))
                    .icon("icons/fe/refresh.svg")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.refresh_transfer_browser(window, cx);
                        this.defer_transfer_panel_snapshot_flush(cx);
                    })),
                Node::Action(Action::Upload) => {
                    let upload_file_dir = target_directory.clone();
                    let upload_folder_dir = target_directory.clone();
                    let upload_contents_dir = target_directory.clone();
                    NyaMenuItem::submenu(
                        t!("fileExplorer.cmUpload"),
                        vec![
                            NyaMenuItem::action(t!("fileExplorer.upload"))
                                .icon("icons/fe/upload.svg")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.prompt_transfer_browser_upload_path_at(
                                        TransferPathPromptKind::UploadFile,
                                        upload_file_dir.clone(),
                                        cx,
                                    );
                                })),
                            NyaMenuItem::action(t!("fileExplorer.uploadFolder"))
                                .icon("icons/fe/upload-folder.svg")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.prompt_transfer_browser_upload_path_at(
                                        TransferPathPromptKind::UploadDirectory,
                                        upload_folder_dir.clone(),
                                        cx,
                                    );
                                })),
                            NyaMenuItem::action(t!("fileExplorer.uploadFolderContents"))
                                .icon("icons/fe/upload-folder.svg")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.prompt_transfer_browser_upload_path_at(
                                        TransferPathPromptKind::UploadDirectoryContents,
                                        upload_contents_dir.clone(),
                                        cx,
                                    );
                                })),
                        ],
                    )
                    .icon("icons/fe/upload.svg")
                }
                Node::Action(Action::NewFile) => NyaMenuItem::action(t!("fileExplorer.newFile"))
                    .icon("icons/fe/new-file.svg")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_transfer_creation(CreateKind::File, None, window, cx);
                    })),
                Node::Action(Action::NewFolder) => {
                    NyaMenuItem::action(t!("fileExplorer.newFolder"))
                        .icon("icons/fe/new-folder.svg")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_transfer_creation(CreateKind::Folder, None, window, cx);
                        }))
                }
                Node::Action(Action::NewSymlink) => {
                    NyaMenuItem::action(t!("fileExplorer.newSymlink"))
                        .icon("icons/conn/symlink.svg")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_transfer_creation(CreateKind::Symlink, None, window, cx);
                        }))
                }
                Node::Action(Action::CopyDirectoryPath) => {
                    NyaMenuItem::action(t!("fileExplorer.cmCopyDirPath"))
                        .icon("icons/copy.svg")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.copy_current_transfer_browser_path(cx);
                        }))
                }
                Node::Action(Action::Terminal) => {
                    let enter_path = self.transfer_browser_operation_target_directory();
                    let new_terminal_path = enter_path.clone();
                    NyaMenuItem::submenu(
                        t!("fileExplorer.cmTerminal"),
                        vec![
                            NyaMenuItem::action(t!("fileExplorer.cmEnterDirectory")).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.enter_transfer_directory_in_terminal(&enter_path, cx);
                                }),
                            ),
                            NyaMenuItem::action(t!("fileExplorer.cmOpenDirectoryNewTerminal"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_transfer_directory_in_new_terminal(
                                        &new_terminal_path,
                                        window,
                                        cx,
                                    );
                                })),
                            NyaMenuItem::separator(),
                            NyaMenuItem::action(t!("fileExplorer.cmTerminalDirPath"))
                                .icon("icons/fe/send-path.svg")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.send_current_transfer_browser_path_to_terminal(window, cx);
                                })),
                        ],
                    )
                    .icon("icons/fe/send-path.svg")
                }
                Node::Action(Action::Properties) => {
                    NyaMenuItem::action(t!("fileExplorer.cmProperties"))
                        .icon("icons/menu/info.svg")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_current_transfer_browser_properties(window, cx);
                        }))
                }
                // The current-directory policy only emits the nodes handled above;
                // anything else would be a policy/handler drift, so skip it.
                Node::Action(_) => continue,
            };
            items.push(item);
        }
        items
    }

    pub(in crate::features::pages::transfers) fn transfer_browser_parent_context_menu_items(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Vec<NyaMenuItem> {
        use super::context_menu_policy::{
            TransferContextMenuAction as Action, TransferContextMenuNode as Node,
            transfer_parent_directory_context_menu_policy,
        };

        let policy = transfer_parent_directory_context_menu_policy();
        let remote_backend = self.session.active_file_browser_backend()
            == Some(nyaterm_files::file_browser::FileBrowserBackendKind::Remote);
        let mut items = Vec::with_capacity(policy.len() + 2);
        if remote_backend {
            items.push(self.transfer_context_action_bar(false, cx));
            items.push(NyaMenuItem::separator());
        }
        for node in policy {
            let item = match node {
                Node::Separator => NyaMenuItem::separator(),
                Node::Action(Action::GoUp) => NyaMenuItem::action(t!("fileExplorer.goUp"))
                    .icon("icons/fe/up.svg")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_transfer_parent_directory(window, cx);
                        this.defer_transfer_panel_snapshot_flush(cx);
                    })),
                Node::Action(Action::Refresh) => NyaMenuItem::action(t!("fileExplorer.cmRefresh"))
                    .icon("icons/fe/refresh.svg")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.refresh_transfer_browser(window, cx);
                        this.defer_transfer_panel_snapshot_flush(cx);
                    })),
                Node::Action(_) => continue,
            };
            items.push(item);
        }
        items
    }

    pub(in crate::features::pages::transfers) fn transfer_browser_entry_context_menu_items(
        &mut self,
        entry: SftpFileEntry,
        cx: &mut Context<Self>,
    ) -> Vec<NyaMenuItem> {
        use super::context_menu_policy::{
            TransferContextMenuAction as Action, TransferContextMenuNode as Node,
            TransferEntryMenuCapabilities, transfer_entry_context_menu_policy,
            transfer_visible_context_menu_nodes,
        };

        let ai_actions = self.enabled_transfer_file_ai_actions_for_entry(&entry);
        let send_targets = self.transfer_send_to_targets();
        let is_tree_view = self.settings.summary().ui_file_explorer_view_mode
            == nyaterm_core::TransferBrowserViewMode::Tree;
        let terminal_available = self.transfer_context_terminal_available();
        let policy = transfer_entry_context_menu_policy(TransferEntryMenuCapabilities {
            is_directory: entry.is_directory(),
            legacy_editor_internal: (self.session.active_file_browser_backend()
                != Some(nyaterm_files::file_browser::FileBrowserBackendKind::Remote))
            .then(|| self.settings.summary().transfer_editor_type == "internal"),
            has_ai_actions: !ai_actions.is_empty(),
            has_send_targets: !send_targets.is_empty(),
            is_tree_view,
            terminal_available,
        });
        let local_backend = self.session.active_file_browser_backend()
            == Some(nyaterm_files::file_browser::FileBrowserBackendKind::Local);
        let entry_backend = if local_backend {
            nyaterm_files::file_browser::FileBrowserBackendKind::Local
        } else {
            nyaterm_files::file_browser::FileBrowserBackendKind::Remote
        };
        let target_directory = if entry.is_directory() {
            entry.path.clone()
        } else {
            nyaterm_files::file_browser::file_browser_parent(entry_backend, &entry.path)
        };
        let mut items = Vec::with_capacity(policy.len() + 2);
        if !local_backend {
            items.push(self.transfer_context_action_bar(true, cx));
            items.push(NyaMenuItem::separator());
        }

        let backend = if local_backend {
            nyaterm_files::file_browser::FileBrowserBackendKind::Local
        } else {
            nyaterm_files::file_browser::FileBrowserBackendKind::Remote
        };
        for node in transfer_visible_context_menu_nodes(
            policy,
            backend,
            self.browser_supports_ordinary_transfer(),
        ) {
            let item = match node {
                Node::Separator => NyaMenuItem::separator(),
                Node::Action(
                    action @ (Action::Open
                    | Action::Edit
                    | Action::Preview
                    | Action::OpenSystem
                    | Action::OpenInternal
                    | Action::OpenExternal),
                ) => {
                    use crate::features::transfers::file_open::FileOpenMode;
                    let (label, icon, mode) = match action {
                        Action::Open => (
                            t!("fileExplorer.cmOpen"),
                            "icons/session/folder-open.svg",
                            FileOpenMode::Default,
                        ),
                        Action::Preview => (
                            t!("fileExplorer.cmPreview"),
                            "icons/eye.svg",
                            FileOpenMode::Preview,
                        ),
                        Action::OpenSystem => (
                            t!("fileExplorer.cmOpenSystem"),
                            "icons/session/folder-open.svg",
                            FileOpenMode::System,
                        ),
                        Action::OpenInternal => (
                            t!("fileExplorer.cmOpenInternalEditor"),
                            "icons/net/edit.svg",
                            FileOpenMode::Edit,
                        ),
                        Action::OpenExternal => (
                            t!("fileExplorer.cmOpenExternalEditor"),
                            "icons/net/edit.svg",
                            FileOpenMode::Edit,
                        ),
                        _ => (
                            t!("fileManager.editFile"),
                            "icons/net/edit.svg",
                            FileOpenMode::Edit,
                        ),
                    };
                    let target = entry.clone();
                    let session = self.session.active_id_owned();
                    let generation = session
                        .as_deref()
                        .and_then(|id| self.file_access_generation(id));
                    NyaMenuItem::action(label).icon(icon).on_click(cx.listener(
                        move |this, _, window, cx| {
                            if this.session.active_id() != session.as_deref()
                                || generation
                                    != session
                                        .as_deref()
                                        .and_then(|id| this.file_access_generation(id))
                            {
                                return;
                            }
                            if action == Action::OpenExternal {
                                this.open_transfer_external_for_session(
                                    target.clone(),
                                    session.clone(),
                                    cx,
                                );
                            } else {
                                this.open_transfer_action(target.clone(), mode, window, cx);
                            }
                        },
                    ))
                }
                Node::Action(Action::Refresh) => NyaMenuItem::action(t!("fileExplorer.cmRefresh"))
                    .icon("icons/fe/refresh.svg")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.refresh_transfer_browser(window, cx);
                        this.defer_transfer_panel_snapshot_flush(cx);
                    })),
                Node::Action(Action::Upload) => {
                    let upload_file_dir = target_directory.clone();
                    let upload_folder_dir = target_directory.clone();
                    let upload_contents_dir = target_directory.clone();
                    NyaMenuItem::submenu(
                        t!("fileExplorer.cmUpload"),
                        vec![
                            NyaMenuItem::action(t!("fileExplorer.upload"))
                                .icon("icons/fe/upload.svg")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.prompt_transfer_browser_upload_path_at(
                                        TransferPathPromptKind::UploadFile,
                                        upload_file_dir.clone(),
                                        cx,
                                    );
                                })),
                            NyaMenuItem::action(t!("fileExplorer.uploadFolder"))
                                .icon("icons/fe/upload-folder.svg")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.prompt_transfer_browser_upload_path_at(
                                        TransferPathPromptKind::UploadDirectory,
                                        upload_folder_dir.clone(),
                                        cx,
                                    );
                                })),
                            NyaMenuItem::action(t!("fileExplorer.uploadFolderContents"))
                                .icon("icons/fe/upload-folder.svg")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.prompt_transfer_browser_upload_path_at(
                                        TransferPathPromptKind::UploadDirectoryContents,
                                        upload_contents_dir.clone(),
                                        cx,
                                    );
                                })),
                        ],
                    )
                    .icon("icons/fe/upload.svg")
                }
                Node::Action(Action::Download) => {
                    NyaMenuItem::action(t!("fileExplorer.cmDownload"))
                        .icon("icons/fe/download.svg")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start_selected_sftp_download_jobs(window, cx);
                            this.defer_transfer_panel_snapshot_flush(cx);
                        }))
                }
                Node::Action(Action::DownloadToDirectory) => {
                    NyaMenuItem::action(t!("fileExplorer.cmDownloadToDirectory"))
                        .icon("icons/fe/download.svg")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start_selected_sftp_download_to_directory(window, cx);
                            this.defer_transfer_panel_snapshot_flush(cx);
                        }))
                }
                Node::Action(Action::Move) => NyaMenuItem::action(t!("fileExplorer.cmMove"))
                    .icon("icons/net/move.svg")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_transfer_move_dialog_for_selection(window, cx);
                    })),
                Node::Action(Action::SendTo) => {
                    let send_items = send_targets
                        .iter()
                        .map(|target| {
                            let target = target.clone();
                            NyaMenuItem::action(target.label.clone())
                                .shortcut(target.directory_hint())
                                .icon("icons/send.svg")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.start_send_selected_transfers_to_session(&target, cx);
                                    this.defer_transfer_panel_snapshot_flush(cx);
                                }))
                        })
                        .collect::<Vec<_>>();
                    NyaMenuItem::submenu(t!("fileExplorer.cmSendTo"), send_items)
                        .submenu_min_width(gpui::px(320.))
                        .icon("icons/send.svg")
                }
                Node::Action(Action::AddToFavorites) => {
                    let favorite_path = entry.path.clone();
                    NyaMenuItem::action(t!("fileExplorer.addToFavorites"))
                        .icon("icons/fe/star.svg")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.add_transfer_browser_favorite_path(favorite_path.clone(), cx);
                            this.defer_transfer_panel_snapshot_flush(cx);
                        }))
                }
                Node::Action(Action::CopyInfo) => NyaMenuItem::submenu(
                    t!("fileExplorer.cmCopyInfo"),
                    vec![
                        NyaMenuItem::action(t!("fileExplorer.cmCopyPath"))
                            .icon("icons/copy.svg")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.copy_selected_transfer_path(TransferPathPart::Full, cx);
                            })),
                        NyaMenuItem::action(t!("fileExplorer.cmCopyName"))
                            .icon("icons/copy.svg")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.copy_selected_transfer_path(TransferPathPart::Name, cx);
                            })),
                        NyaMenuItem::action(t!("fileExplorer.cmCopyDirPath"))
                            .icon("icons/copy.svg")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.copy_selected_transfer_path(TransferPathPart::Directory, cx);
                            })),
                    ],
                )
                .icon("icons/copy.svg"),
                Node::Action(Action::Terminal) => {
                    let mut terminal_items = Vec::new();
                    if super::context_menu_policy::transfer_directory_terminal_actions_visible(
                        entry.is_directory(),
                        entry.is_symlink(),
                    ) {
                        let enter_path = entry.path.clone();
                        let new_terminal_path = entry.path.clone();
                        terminal_items.extend([
                            NyaMenuItem::action(t!("fileExplorer.cmEnterDirectory")).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.enter_transfer_directory_in_terminal(&enter_path, cx);
                                }),
                            ),
                            NyaMenuItem::action(t!("fileExplorer.cmOpenDirectoryNewTerminal"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_transfer_directory_in_new_terminal(
                                        &new_terminal_path,
                                        window,
                                        cx,
                                    );
                                })),
                            NyaMenuItem::separator(),
                        ]);
                    }
                    terminal_items.extend([
                        NyaMenuItem::action(t!("fileExplorer.cmTerminalPath"))
                            .icon("icons/fe/send-path.svg")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.send_selected_transfer_path_to_terminal(
                                    TransferPathPart::Full,
                                    window,
                                    cx,
                                );
                            })),
                        NyaMenuItem::action(t!("fileExplorer.cmTerminalName"))
                            .icon("icons/fe/send-path.svg")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.send_selected_transfer_path_to_terminal(
                                    TransferPathPart::Name,
                                    window,
                                    cx,
                                );
                            })),
                        NyaMenuItem::action(t!("fileExplorer.cmTerminalDirPath"))
                            .icon("icons/fe/send-path.svg")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.send_selected_transfer_path_to_terminal(
                                    TransferPathPart::Directory,
                                    window,
                                    cx,
                                );
                            })),
                    ]);
                    NyaMenuItem::submenu(t!("fileExplorer.cmTerminal"), terminal_items)
                        .icon("icons/fe/send-path.svg")
                }
                Node::Action(Action::Ai) => {
                    let ai_items = ai_actions
                        .iter()
                        .cloned()
                        .map(|action| {
                            let ai_entry = entry.clone();
                            NyaMenuItem::action(action.name.clone()).on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.start_transfer_file_ai_action(
                                        ai_entry.clone(),
                                        action.clone(),
                                        window,
                                        cx,
                                    );
                                },
                            ))
                        })
                        .collect();
                    NyaMenuItem::submenu("AI", ai_items).icon("icons/ai.svg")
                }
                Node::Action(Action::Properties) => {
                    NyaMenuItem::action(t!("fileExplorer.cmProperties"))
                        .icon("icons/menu/info.svg")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_selected_transfer_properties(window, cx);
                        }))
                }
                Node::Action(Action::NewFile) => {
                    let target_directory = target_directory.clone();
                    NyaMenuItem::action(t!("fileExplorer.newFile"))
                        .icon("icons/fe/new-file.svg")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_transfer_creation(
                                CreateKind::File,
                                Some(target_directory.clone()),
                                window,
                                cx,
                            );
                        }))
                }
                Node::Action(Action::NewFolder) => {
                    let target_directory = target_directory.clone();
                    NyaMenuItem::action(t!("fileExplorer.newFolder"))
                        .icon("icons/fe/new-folder.svg")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_transfer_creation(
                                CreateKind::Folder,
                                Some(target_directory.clone()),
                                window,
                                cx,
                            );
                        }))
                }
                Node::Action(Action::NewSymlink) => {
                    let target_directory = target_directory.clone();
                    NyaMenuItem::action(t!("fileExplorer.newSymlink"))
                        .icon("icons/conn/symlink.svg")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_transfer_creation(
                                CreateKind::Symlink,
                                Some(target_directory.clone()),
                                window,
                                cx,
                            );
                        }))
                }
                Node::Action(Action::GoUp | Action::CopyDirectoryPath) => continue,
            };
            items.push(item);
        }
        items
    }
}
