use gpui::{
    ClickEvent, Context, KeyDownEvent, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Window,
};

pub enum BrowserPath {
    Current,
    Parent,
    Entry(String),
}

pub fn middle_click_path<H: BrowserViewHost>(
    path: Option<BrowserPath>,
    cx: &Context<H>,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut gpui::App) + 'static {
    cx.listener(move |panel, _, window, cx| {
        // A row (including an inline editor) must never fall through to the background.
        cx.stop_propagation();
        if let Some(path) = &path {
            panel.dispatch_browser(BrowserAction::SendPathToTerminal(path), Some(window), cx);
        }
    })
}

/// Synchronous interaction intent. The host resolves and validates its current target.
pub enum BrowserAction<'a> {
    EditPath,
    Favorites(&'a MouseDownEvent),
    CancelPath,
    AcceptCandidate(usize, &'a nyaterm_files::sftp::RemoteFilePath),
    OpenPath(String),
    History(String),
    Children(String, Option<String>, &'a MouseDownEvent),
    Overflow(
        Vec<super::navigation::TransferBrowserBreadcrumbSegment>,
        &'a MouseDownEvent,
    ),
    UploadMenu(&'a MouseDownEvent),
    SendPathToTerminal(&'a BrowserPath),
    ParentOpen,
    ParentContext,
    EntryMouseDown {
        key: &'a str,
        event: &'a MouseDownEvent,
    },
    EntryMouseMove {
        key: &'a str,
        event: &'a MouseMoveEvent,
    },
    EntryMouseUp(&'a MouseUpEvent),
    EntryClick {
        key: &'a str,
        event: &'a ClickEvent,
    },
    EntryMouseUpOutside {
        key: &'a str,
    },
    EntryContext {
        key: &'a str,
    },
    NameClick {
        key: &'a str,
        event: &'a ClickEvent,
    },
    RenameDoubleClick {
        key: &'a str,
    },
    RenameKey(&'a KeyDownEvent),
    SuppressContext,
    TreeClick {
        key: &'a str,
        event: &'a ClickEvent,
    },
    TreeExpand {
        key: &'a str,
    },
    TreeContext {
        key: &'a str,
        root: bool,
    },
    BeginContext,
    CurrentContext,
    KeyDown(&'a KeyDownEvent),
}

/// A narrow host contract keeps GPUI callbacks on their creating entity.
pub trait BrowserViewHost: Sized + 'static {
    fn dispatch_browser(
        &mut self,
        action: BrowserAction<'_>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    );
}

#[derive(Clone, Copy)]
pub enum TransferQueueAction<'a> {
    Toggle,
    Focus,
    KeyDown(&'a KeyDownEvent),
    Select(&'a str),
    Context {
        id: &'a str,
        event: &'a MouseDownEvent,
    },
    PauseAll,
    ResumeAll,
    CancelAll,
    ClearCompleted,
    ClearStopped,
    RevealDownloadDirectory,
}
pub trait TransferQueueHost: Sized + 'static {
    fn dispatch_queue(
        &mut self,
        action: TransferQueueAction<'_>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    );
}
