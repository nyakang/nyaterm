# NyaScript runtime

This crate compiles and executes the limited NyaScript language. Its only
workspace dependency is `nyaterm-core`; it owns no transport, credentials,
persistence, GPUI state, files, or external process execution.

`syntax::compile` returns source diagnostics and a `Program` whose `bindings()`
list describes the literal connection, session, and secret aliases the desktop
must bind before execution. Source documents live in the versioned terminal
macro envelope in `nyaterm_core::terminal_macro::script`.

`runtime::start_with_control` starts one admitted worker with a private Tokio
runtime. `RunHandle` owns cancellation; dropping it cancels without blocking.
Children created by `spawn` are asynchronous tasks on that worker. There are at
most 16 root workers; a worker releases admission before publishing `Finished`,
so a batch coordinator can immediately start a replacement. Cancellation is
complete only when `Finished` arrives, including bounded host cleanup.

Desktop implements `host::Host`. All connection and terminal effects use typed
requests with a task and operation identity. Connect and attach return a frozen
`SessionHandle` plus a continuously observed, bounded normalized output stream.
The host must establish the stream before returning and revalidate ownership,
input instance, and credential access before each side effect. The runtime
never receives secret plaintext. Cleanup `Release` remains valid after
cancellation and leaves the terminal open; `Disconnect` is an explicit effect.

Successful waits consume through the matched text and retain the suffix.
Timeouts consume nothing. Send does not reset receive state. `DiscardPending`
must return the terminal parser's ordered cursor; a local buffer clear is not
a substitute. Regex matching observes currently received text, chooses the
leftmost match, and breaks ties by pattern declaration order. Capture indices
begin at zero for the first explicit group; the whole match is `result.text`.

See the Chinese and English NyaScript user guides under `docs-site` for syntax
and limits. Tests compile every guide example and exercise streaming order,
control flow, cancellation, structured tasks, pause, limits, secret boundaries,
and worker admission. Runtime logs and errors have redacted `Debug`
implementations; user log messages are delivered only through `RunEvent::Log`.
