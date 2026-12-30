use crate::panel::{QuickCommandAction, QuickCommandPanelProps};
use crate::view::QuickCommandViewMode;
use gpui::{App, IntoElement, Window, px};
use nyaterm_core::quick_command_list::QuickCommandSortMode;
use nyaterm_core::{
    QuickCommand, QuickCommandCategory, quick_command_list::ordered_quick_command_categories,
};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaDropdownMenu, NyaMenuItem};

impl QuickCommandPanelProps {
    pub fn new_command_menu(&self) -> Vec<NyaMenuItem> {
        vec![
            NyaMenuItem::action(t!("quickCommands.addCommand"))
                .icon("icons/conn/terminal.svg")
                .on_click(self.click(|_| QuickCommandAction::New, false)),
        ]
    }

    pub fn command_menu(
        &self,
        id: String,
        send_to_all_disabled: bool,
        extended: Option<(Option<&QuickCommand>, &[QuickCommandCategory])>,
    ) -> Vec<NyaMenuItem> {
        let on_action = |make: fn(String) -> QuickCommandAction| {
            let id = id.clone();
            self.click(move |_| make(id.clone()), false)
        };
        let mut items = vec![
            NyaMenuItem::action(t!("quickCommands.edit"))
                .icon("icons/net/edit.svg")
                .on_click(on_action(QuickCommandAction::Edit)),
            NyaMenuItem::action(t!("quickCommands.duplicate"))
                .icon("icons/copy.svg")
                .on_click(on_action(QuickCommandAction::Duplicate)),
        ];
        if let Some((command, categories)) = extended {
            let is_pinned = command.and_then(|item| item.pinned).unwrap_or_default();
            let current = command
                .and_then(|item| item.category_id.as_deref())
                .filter(|id| !id.trim().is_empty());
            let move_to = |category: Option<String>| {
                let id = id.clone();
                self.click(
                    move |_| QuickCommandAction::Move(id.clone(), category.clone()),
                    false,
                )
            };
            let mut category_items = vec![
                NyaMenuItem::action(t!("quickCommands.uncategorized"))
                    .checked(current.is_none())
                    .on_click(move_to(None)),
            ];
            for (category, depth) in ordered_quick_command_categories(categories) {
                category_items.push(
                    NyaMenuItem::action(category.name.clone())
                        .checked(current == Some(category.id.as_str()))
                        .label_indent(px(depth as f32 * 12.))
                        .on_click(move_to(Some(category.id.clone()))),
                );
            }
            items.push(
                NyaMenuItem::action(if is_pinned {
                    t!("quickCommands.unpin")
                } else {
                    t!("quickCommands.pin")
                })
                .icon("icons/pin.svg")
                .on_click(on_action(QuickCommandAction::TogglePin)),
            );
            items.push(
                NyaMenuItem::submenu(t!("quickCommands.moveToCategory"), category_items)
                    .icon("icons/conn/folder.svg")
                    .submenu_min_width(px(168.))
                    .submenu_max_height(px(280.))
                    .submenu_scrollable(true),
            );
        }
        items.extend([
            NyaMenuItem::action(t!("quickCommands.copyCommand"))
                .icon("icons/copy.svg")
                .on_click(on_action(QuickCommandAction::CopyCurrent)),
            NyaMenuItem::action(t!("quickCommands.sendToAll"))
                .icon("icons/menu/broadcast.svg")
                .disabled(send_to_all_disabled)
                .on_click(on_action(QuickCommandAction::SendToAll)),
            NyaMenuItem::separator(),
            NyaMenuItem::action(t!("common.delete"))
                .icon("icons/settings/trash.svg")
                .danger()
                .on_click(on_action(QuickCommandAction::Delete)),
        ]);
        items
    }
}

pub fn sort_menu(
    id: &'static str,
    current: QuickCommandSortMode,
    select: impl Fn(QuickCommandSortMode, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let choices = [
        (
            QuickCommandSortMode::Created,
            t!("quickCommands.sortByCreated"),
        ),
        (QuickCommandSortMode::Name, t!("quickCommands.sortByName")),
        (
            QuickCommandSortMode::Usage,
            t!("quickCommands.sortByUseCount"),
        ),
        (QuickCommandSortMode::Custom, t!("quickCommands.sortCustom")),
    ];
    let label: &str = choices
        .iter()
        .find(|(mode, _)| *mode == current)
        .map(|(_, label)| label.as_ref())
        .unwrap_or_default();
    let tooltip = format!("{} · {}", t!("quickCommands.sort"), label);
    let select = std::rc::Rc::new(select);
    let mut items = Vec::new();
    for (mode, label) in choices {
        let select = select.clone();
        items.push(
            NyaMenuItem::action(label)
                .checked(current == mode)
                .on_click(move |_, window, cx| select(mode, window, cx)),
        );
    }
    NyaDropdownMenu::new(id)
        .icon("icons/conn/sort.svg")
        .icon_size(px(14.))
        .selected(current != QuickCommandSortMode::Created)
        .tooltip(tooltip)
        .min_width(px(154.))
        .items(items)
}

pub fn view_menu(
    id: &'static str,
    current: QuickCommandViewMode,
    select: impl Fn(QuickCommandViewMode, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let choices = [
        (QuickCommandViewMode::List, t!("quickCommands.listMode")),
        (
            QuickCommandViewMode::Compact,
            t!("quickCommands.compactListMode"),
        ),
        (QuickCommandViewMode::Tile, t!("quickCommands.tileMode")),
        (
            QuickCommandViewMode::CommandBar,
            t!("quickCommands.commandBarMode"),
        ),
        (
            QuickCommandViewMode::Sidebar,
            t!("quickCommands.sidebarMode"),
        ),
    ];
    let label: &str = choices
        .iter()
        .find(|(mode, _)| *mode == current)
        .map(|(_, label)| label.as_ref())
        .unwrap_or_default();
    let tooltip = format!("{} · {}", t!("quickCommands.viewMode"), label);
    let select = std::rc::Rc::new(select);
    let mut items = Vec::new();
    for (mode, label) in choices {
        if mode == QuickCommandViewMode::CommandBar {
            items.push(NyaMenuItem::separator());
        }
        let select = select.clone();
        items.push(
            NyaMenuItem::action(label)
                .checked(current == mode)
                .on_click(move |_, window, cx| select(mode, window, cx)),
        );
    }
    NyaDropdownMenu::new(id)
        .icon(current.icon_path())
        .icon_size(px(14.))
        .tooltip(tooltip)
        .min_width(px(154.))
        .items(items)
}
