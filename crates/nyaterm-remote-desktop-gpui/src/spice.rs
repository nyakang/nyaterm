use gpui::{App, ClickEvent, Div, Window, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_remote_desktop::spice::{keyboard::GuestShortcut, protocol::SpiceTransferState};
use nyaterm_ui::{NyaButton, NyaDropdownMenu, NyaMenuItem, ThemePalette};
#[derive(Clone, Copy)]
pub enum SpiceAction {
    Shortcut(GuestShortcut),
    Release,
    Menu(bool),
    NextMonitor,
    Mute,
    Send,
    Cancel,
}
pub struct Transfer<'a> {
    pub completed: u64,
    pub total: u64,
    pub state: &'a SpiceTransferState,
}
pub struct SpiceToolbar<'a> {
    pub input_enabled: bool,
    pub index: usize,
    pub count: usize,
    pub relative: bool,
    pub owned: bool,
    pub muted: bool,
    pub audio: bool,
    pub can_send: bool,
    pub transfer: Option<Transfer<'a>>,
}
impl SpiceToolbar<'_> {
    pub fn render(
        self,
        id: &str,
        palette: ThemePalette,
        handler: impl Fn(&SpiceAction, &mut Window, &mut App) + 'static,
    ) -> Div {
        let Self {
            input_enabled,
            index,
            count,
            relative,
            owned,
            muted,
            audio,
            can_send,
            transfer,
        } = self;
        let menu = std::rc::Rc::new(handler);
        let click = |action| {
            let handler = menu.clone();
            move |_: &ClickEvent, w: &mut Window, cx: &mut App| handler(&action, w, cx)
        };
        let shortcuts = [
            ("Ctrl+Alt+Delete".to_owned(), GuestShortcut::SecureAttention),
            ("Alt+Tab".to_owned(), GuestShortcut::NextWindow),
            ("Alt+Shift+Tab".to_owned(), GuestShortcut::PreviousWindow),
            ("Alt+F4".to_owned(), GuestShortcut::CloseWindow),
            ("Super / Windows".to_owned(), GuestShortcut::StartMenu),
            ("Super / Windows+D".to_owned(), GuestShortcut::ShowDesktop),
            ("Super / Windows+L".to_owned(), GuestShortcut::LockDesktop),
        ];
        let key_menu: Vec<NyaMenuItem> = shortcuts
            .into_iter()
            .chain((1..=12).map(|number| {
                (
                    format!("Ctrl+Alt+F{number}"),
                    GuestShortcut::VirtualTerminal(number),
                )
            }))
            .map(|(label, shortcut)| {
                NyaMenuItem::action(label)
                    .disabled(!input_enabled)
                    .on_click(click(SpiceAction::Shortcut(shortcut)))
            })
            .collect();
        let transfer_label = transfer.as_ref().map(|transfer| match transfer.state {
            SpiceTransferState::Running => t!(
                "spice.transferProgress",
                completed = transfer.completed,
                total = transfer.total
            )
            .to_string(),
            SpiceTransferState::Completed => t!("spice.transferCompleted").to_string(),
            SpiceTransferState::Cancelled => t!("spice.transferCancelled").to_string(),
            SpiceTransferState::Failed => t!("spice.errors.fileTransfer").to_string(),
        });
        let can_cancel = transfer
            .as_ref()
            .is_some_and(|t| *t.state == SpiceTransferState::Running);
        div()
            .w_full()
            .min_h(px(34.))
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .bg(rgb(palette.surface))
            .when(relative, |bar| {
                if owned {
                    bar.child(
                        NyaButton::new(
                            format!("spice-release-pointer-{id}"),
                            t!("spice.releasePointer"),
                        )
                        .on_click(click(SpiceAction::Release)),
                    )
                } else {
                    bar.child(
                        div()
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(t!("spice.capturePointerHint")),
                    )
                }
            })
            .child(
                NyaDropdownMenu::new(format!("spice-keys-{id}"))
                    .label(t!("spice.sendKeys"))
                    .tooltip(t!("spice.sendKeysHint"))
                    .items(key_menu)
                    .on_open_change({
                        let menu = menu.clone();
                        move |&open, window: &mut Window, cx: &mut App| {
                            menu(&SpiceAction::Menu(open), window, cx)
                        }
                    }),
            )
            .child(
                NyaButton::new(
                    format!("spice-monitor-{id}"),
                    t!("spice.monitor", index = index, count = count),
                )
                .disabled(count < 2)
                .on_click(click(SpiceAction::NextMonitor)),
            )
            .child(
                NyaButton::new(
                    format!("spice-audio-{id}"),
                    if muted {
                        t!("spice.unmute")
                    } else {
                        t!("spice.mute")
                    },
                )
                .disabled(!audio)
                .on_click(click(SpiceAction::Mute)),
            )
            .child(
                NyaButton::new(format!("spice-send-{id}"), t!("spice.sendFiles"))
                    .disabled(!can_send)
                    .on_click(click(SpiceAction::Send)),
            )
            .when_some(transfer_label, |bar, label| {
                bar.child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(label),
                )
            })
            .when(can_cancel, |bar| {
                bar.child(
                    NyaButton::new(format!("spice-cancel-{id}"), t!("common.cancel"))
                        .on_click(click(SpiceAction::Cancel)),
                )
            })
    }
}
