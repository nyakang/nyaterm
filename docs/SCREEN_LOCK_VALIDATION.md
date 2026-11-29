# Screen-lock window validation (#1389)

The desktop installs a complete-root replacement on every application workspace
and content child window. Original entities remain alive, so ordinary drafts and
undo histories survive. Password drafts and their input history are discarded.
The replacement owns a separate unlock field for each window. Verification is
bound to its window, lock epoch, request and input revision.

No persisted settings, credentials, backup or sync formats change.

## Automated regression coverage

Run the full workspace suite with `RUST_MIN_STACK=16777216`, matching CI's
stack allowance for unoptimized GPUI and connection fixtures.

- `cargo test -p nyaterm-ui root::replacement`: no private first frame; hidden
  content, dialogs (including closing animations) and notifications are not
  painted; hidden inputs cannot receive editing shortcuts; ordinary drafts survive.
- `cargo test -p nyaterm-desktop --lib window_lock`: manual/idle locking,
  per-window unlock forms, stale results, cross-workspace broadcast, connection
  protocol drafts, and saves crossing a lock boundary.
- `cargo test -p nyaterm-desktop --lib screen_lock_discards_passwords`: batch
  password drafts are cleared in every scope without converting them to a
  request to delete stored credentials.

## Native acceptance checks

These checks require an interactive desktop and real protocol sessions. Headless
GPUI tests do not establish Windows, macOS or Linux compositor behavior.

1. On Windows 10 22H2, enable a one-minute idle lock and open New Connection.
   Enter a name, host and password. Wait without input. Both the parent and
   modal editor must show only the lock page and a generic native title.
   Unlock in the modal editor: the parent need not receive input. Name/host
   survive; passwords and password undo history do not.
2. Repeat for editing an existing connection and default-session settings,
   switching protocols before and after locking. Saving unrelated metadata must
   retain previously stored credentials.
3. Repeat with batch editing, quick commands, sync groups, network-tool
   configuration, keyword highlighting, notes, file editing/preview and external
   editor sync prompts. Window positions and non-secret drafts must survive.
   Closing a locked child through its title bar, OS controls or keyboard must
   neither save nor discard a draft nor authorize an upload.
4. Open two workspaces and child windows. Keep typing in a child beyond the
   idle interval: no other workspace may lock the process. Then stop input;
   every window must lock. Type different passwords in two windows. A failure
   affects only its source; one valid result unlocks all and clears both fields.
5. While locked, try Tab/Shift-Tab, copy/paste, application shortcuts, context
   menus and existing confirmations. Only the unlock form and supported window
   movement/minimization controls may respond.
6. Start saving a connection with “connect after save”, then lock before the
   result is applied. Persistence completes, but no connection starts, including
   when the application unlocks before the result arrives. Repeat with a window
   opening concurrently and with rapid lock/unlock/relock cycles.
7. Test detached RDP/VNC/SPICE fullscreen windows. Hold a remote modifier or
   button while locking. Input and pointer capture must be released; no new
   input or managed clipboard operation may reach the remote session while
   locked. Unlock requires a fresh valid remote focus before capture resumes.
8. With Windows Native RDP, confirm the ActiveX surface disappears behind the
   lock page and stays hidden through polling, resize and connection events.
   Verify native focus and system-component clipboard behavior separately.
9. Repeat modal unlock, close handling, focus restoration, title hiding and
   minimization on Linux and macOS. Check note autosave, completed saves,
   disconnected sessions and deleted documents during lock: unlocking must not
   revive stale content or replay a deferred user action.

External editors, external mstsc windows and system file pickers are outside
NyaTerm's window tree. Their returned actions still pass the desktop's execution
gates.
