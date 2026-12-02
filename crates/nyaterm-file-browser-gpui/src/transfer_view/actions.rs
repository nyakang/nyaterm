use gpui::{
    ClickEvent, Context, KeyDownEvent, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Window,
};

/// Synchronous interaction intent. The host resolves and validates its current target.
pub enum BrowserAction<'a> {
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

pub enum TransferQueueAction<'a> {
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
