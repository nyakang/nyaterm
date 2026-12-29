use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use futures::{FutureExt, channel::mpsc};
use nyaterm_core::automation::{
    SessionHandle,
    stream::{OutputStreamEvent, StreamEndReason, StreamId},
};

use crate::expect::{Pattern, Patterns, ReceiveBuffer};
use crate::host::{
    AutomationError, ErrorKind, Host, HostRequest, HostResponse, RunEvent, SendInput,
    SessionConnection,
};
use crate::runtime::{RunControl, RunOptions, run_blocking};
use crate::syntax::{BindingKind, SourceLocation, compile};

#[derive(Default)]
struct MockState {
    requests: Mutex<Vec<HostRequest>>,
    events: Mutex<Vec<RunEvent>>,
    changed: Condvar,
    streams: Mutex<BTreeMap<String, (mpsc::UnboundedSender<OutputStreamEvent>, u64)>>,
    initial: String,
    response: String,
}
#[derive(Clone, Default)]
struct MockHost(Arc<MockState>);
impl MockHost {
    fn new(initial: &str, response: &str) -> Self {
        Self(Arc::new(MockState {
            initial: initial.into(),
            response: response.into(),
            ..Default::default()
        }))
    }
    fn logs(&self) -> Vec<String> {
        self.0
            .events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| {
                if let RunEvent::Log { message, .. } = event {
                    Some(message.clone())
                } else {
                    None
                }
            })
            .collect()
    }
    fn emit(&self, id: &str, text: &str) {
        let mut streams = self.0.streams.lock().unwrap();
        let (sender, cursor) = streams.get_mut(id).unwrap();
        sender
            .unbounded_send(OutputStreamEvent::Data {
                stream_id: StreamId(1),
                start: *cursor,
                text: text.into(),
            })
            .unwrap();
        *cursor += text.len() as u64;
    }
    fn wait_until_waiting(&self) {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut events = self.0.events.lock().unwrap();
        while !events
            .iter()
            .any(|event| matches!(event, RunEvent::Waiting { .. }))
        {
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(!remaining.is_zero(), "worker did not reach a wait");
            events = self.0.changed.wait_timeout(events, remaining).unwrap().0;
        }
    }
}
impl Host for MockHost {
    fn request(
        &self,
        request: HostRequest,
    ) -> futures::future::BoxFuture<'static, Result<HostResponse, AutomationError>> {
        let host = self.clone();
        async move {
            host.0.requests.lock().unwrap().push(request.clone());
            match request {
                HostRequest::Connect { alias } | HostRequest::Attach { alias } => {
                    let (sender, receiver) = mpsc::unbounded();
                    sender
                        .unbounded_send(OutputStreamEvent::Ready {
                            stream_id: StreamId(1),
                            cursor: 0,
                        })
                        .unwrap();
                    host.0
                        .streams
                        .lock()
                        .unwrap()
                        .insert(alias.clone(), (sender, 0));
                    if !host.0.initial.is_empty() {
                        host.emit(&alias, &host.0.initial);
                    }
                    Ok(HostResponse::Session(SessionConnection {
                        handle: SessionHandle {
                            id: alias,
                            instance: 1,
                        },
                        output: Box::pin(receiver),
                    }))
                }
                HostRequest::Send { session, .. } => {
                    if !host.0.response.is_empty() {
                        host.emit(&session.id, &host.0.response);
                    }
                    Ok(HostResponse::Unit)
                }
                HostRequest::DiscardPending { session } => Ok(HostResponse::Cursor(
                    host.0.streams.lock().unwrap().get(&session.id).unwrap().1,
                )),
                HostRequest::Release { session } | HostRequest::Disconnect { session } => {
                    host.0.streams.lock().unwrap().remove(&session.id);
                    Ok(HostResponse::Unit)
                }
                HostRequest::SendKey { .. } => Ok(HostResponse::Unit),
            }
        }
        .boxed()
    }
    fn event(&self, event: RunEvent) {
        self.0.events.lock().unwrap().push(event);
        self.0.changed.notify_all();
    }
}
fn execute(source: &str, host: &MockHost) -> crate::runtime::RunOutcome {
    run_blocking(
        compile(source).unwrap_or_else(|errors| panic!("{errors:?}")),
        Arc::new(host.clone()),
        RunOptions::default(),
        RunControl::default(),
    )
}

#[test]
fn compile_discovers_frozen_literal_bindings_and_rejects_unsupported_capabilities() {
    let program=compile(r#"let s=connect("router"); sendln(s,secret("login")); let t=spawn {let b=attach("console"); send(b,"ok");}; join(t);"#).unwrap();
    assert_eq!(program.bindings().len(), 3);
    assert!(
        program
            .bindings()
            .iter()
            .any(|binding| binding.alias == "login" && binding.kind == BindingKind::Secret)
    );
    for source in [
        r#"let name="router";connect(name);"#,
        r#"connect("same");attach("same");"#,
        r#"read_file("path");"#,
        r#"log(secret("login"));"#,
        r#"let s=attach("x");let t=spawn {send(s,"oops");};"#,
        r#"if 1 { log("oops"); }"#,
        r#"break;"#,
    ] {
        assert!(compile(source).is_err(), "unexpected acceptance");
    }
}
#[test]
fn parser_rejects_deep_operator_postfix_and_unary_chains() {
    for source in [
        format!("let x={};", vec!["1"; 10_000].join("+")),
        format!("let x=true;let y={}x;", "!".repeat(10_000)),
        format!("let x=1;let y=x{};", ".field".repeat(10_000)),
        format!("{}if true {{}}", "if true {} else ".repeat(10_000)),
    ] {
        assert!(compile(&source).is_err());
    }
}
#[test]
fn conditions_loops_assignment_return_and_catch_execute_deterministically() {
    let host = MockHost::default();
    let result = execute(
        r#"
let n=0;
while n<5 { n=n+1; if n==2 {continue;} if n==4 {break;} log("tick"); }
for item in ["a","b"] {log(item);}
try {fail("expected");} catch error {if error.kind=="Failed" {log(error.message);}}
if n==4 && true {log("done");} else {fail("wrong");}
return;
log("unreachable");
"#,
        &host,
    );
    assert!(result.succeeded(), "{:?}", result.error);
    assert_eq!(host.logs(), ["tick", "tick", "a", "b", "expected", "done"]);
}
#[test]
fn waiting_consumes_only_through_match_and_send_does_not_clear_pending_output() {
    let host = MockHost::new("old#", "value=42#tail");
    let result = execute(
        r#"let s=attach("router");sendln(s,"show");let a=wait(s,"old#",1000);let b=wait_regex(s,r"value=(\d+)#",1000);log(b.groups[0]);let c=wait(s,"tail",1000);log(c.text);"#,
        &host,
    );
    assert!(result.succeeded(), "{:?}", result.error);
    assert_eq!(host.logs(), ["42", "tail"]);
}
#[test]
fn timeout_consumes_nothing_and_can_be_caught() {
    let host = MockHost::new("ready", "");
    let result = execute(
        r#"let s=attach("router");try {wait(s,"absent",0);} catch error {log(error.kind);}let m=wait(s,"ready",1000);log(m.text);"#,
        &host,
    );
    assert!(result.succeeded(), "{:?}", result.error);
    assert_eq!(host.logs(), ["Timeout", "ready"]);
}

#[test]
fn optional_prompt_handler_only_suppresses_timeout_errors() {
    let host = MockHost::new("ready", "");
    let result = execute(
        r#"let s=attach("router");try {wait(s,"absent",0);} catch error {if error.kind!="Timeout" {fail(error.message);}}log("continued");"#,
        &host,
    );
    assert!(result.succeeded(), "{result:?}");
    assert_eq!(host.logs(), ["continued"]);

    let host = MockHost::new("ready", "");
    let result = execute(
        r#"let s=attach("router");let key="invalid";try {send_key(s,key);} catch error {if error.kind!="Timeout" {fail(error.message);}}"#,
        &host,
    );
    assert!(!result.succeeded());
    assert_eq!(result.error.unwrap().kind, ErrorKind::Failed);
}

#[test]
fn discard_pending_uses_host_barrier_before_matching_new_output() {
    let host = MockHost::new("old#", "new#");
    let result = execute(
        r#"let s=attach("router");discard_pending(s);sendln(s,"show");let m=wait_any(s,[text("old#"),regex(r"new#")],1000);if m.index==1 {log("new");} else {fail("stale");}"#,
        &host,
    );
    assert!(result.succeeded(), "{:?}", result.error);
    assert_eq!(host.logs(), ["new"]);
}
#[test]
fn secret_values_only_reach_the_typed_send_boundary() {
    let host = MockHost::default();
    let result = execute(
        r#"let s=attach("router");sendln(s,secret("login"));"#,
        &host,
    );
    assert!(result.succeeded());
    let requests = host.0.requests.lock().unwrap();
    assert!(requests.iter().any(|request|matches!(request,HostRequest::Send{input:SendInput::Secret(secret),enter:true,..}if secret.alias=="login")));
    assert!(!format!("{requests:?}").contains("login"));
}
#[test]
fn spawn_snapshots_values_and_joins_implicitly_without_sharing_handles() {
    let host = MockHost::default();
    let result = execute(
        r#"let value="before";let child=spawn {sleep(20);log(value);return "joined";};value="after";log(join(child));let other=spawn {sleep(10);log("implicit");};"#,
        &host,
    );
    assert!(result.succeeded(), "{:?}", result.error);
    assert_eq!(host.logs(), ["before", "joined", "implicit"]);
}
#[test]
fn cancelling_a_child_does_not_cancel_the_parent() {
    let host = MockHost::default();
    let result = execute(
        r#"let child=spawn {sleep(10000);log("unexpected");};cancel(child);join(child);log("parent");"#,
        &host,
    );
    assert!(result.succeeded(), "{:?}", result.error);
    assert_eq!(host.logs(), ["parent"]);
}
#[test]
fn unhandled_child_failure_cancels_siblings() {
    let host = MockHost::default();
    let result = execute(
        r#"let a=spawn {fail("child failure");};let b=spawn {sleep(10000);log("unexpected");};"#,
        &host,
    );
    assert_eq!(result.error.unwrap().kind, ErrorKind::Failed);
    assert!(host.logs().is_empty());
}
#[test]
fn cancellation_during_implicit_join_never_reports_success() {
    let host = MockHost::default();
    let control = RunControl::default();
    let worker_host = host.clone();
    let worker_control = control.clone();
    let program = compile(r#"let child=spawn {sleep(10000);};"#).unwrap();
    let worker = std::thread::spawn(move || {
        run_blocking(
            program,
            Arc::new(worker_host),
            RunOptions::default(),
            worker_control,
        )
    });
    host.wait_until_waiting();
    control.cancel();
    assert_eq!(
        worker.join().unwrap().error.unwrap().kind,
        ErrorKind::Cancelled
    );
}
#[test]
fn pause_freezes_deadline_but_keeps_receiving_output() {
    let host = MockHost::default();
    let control = RunControl::default();
    let worker_host = host.clone();
    let worker_control = control.clone();
    let program =
        compile(r#"let s=attach("router");let m=wait(s,"ready",50);log(m.text);"#).unwrap();
    let worker = std::thread::spawn(move || {
        run_blocking(
            program,
            Arc::new(worker_host),
            RunOptions::default(),
            worker_control,
        )
    });
    host.wait_until_waiting();
    control.pause();
    std::thread::sleep(Duration::from_millis(80));
    host.emit("router", "ready");
    control.resume();
    let result = worker.join().unwrap();
    assert!(result.succeeded(), "{:?}", result.error);
    assert_eq!(host.logs(), ["ready"]);
}
#[test]
fn instruction_and_live_value_budgets_stop_unbounded_programs() {
    let host = MockHost::default();
    for source in [
        "while true {}",
        r#"let value="xxxxxxxx";while true {value=value+value;}"#,
        r#"let value=[];while true {value=[value];}"#,
    ] {
        let result = run_blocking(
            compile(source).unwrap(),
            Arc::new(host.clone()),
            RunOptions {
                max_instructions: 1000,
                max_value_bytes: 1024,
                ..Default::default()
            },
            RunControl::default(),
        );
        assert_eq!(result.error.unwrap().kind, ErrorKind::Limit);
    }
}
#[test]
fn log_budget_emits_one_truncation_marker_and_run_continues() {
    let host = MockHost::default();
    let result = run_blocking(
        compile(r#"for item in ["a","b","c","d"] {log(item);}"#).unwrap(),
        Arc::new(host.clone()),
        RunOptions {
            max_log_entries: 3,
            ..Default::default()
        },
        RunControl::default(),
    );
    assert!(result.succeeded());
    assert_eq!(host.logs(), ["a", "b", "Script log truncated"]);
    let events = host.0.events.lock().unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(
                event,
                RunEvent::Log {
                    truncated: true,
                    ..
                }
            ))
            .count(),
        1
    );
}

fn buffer() -> ReceiveBuffer {
    let mut buffer = ReceiveBuffer::default();
    buffer
        .feed(OutputStreamEvent::Ready {
            stream_id: StreamId(7),
            cursor: 0,
        })
        .unwrap();
    buffer
}
fn feed(buffer: &mut ReceiveBuffer, text: &str) {
    let start = buffer.received_cursor();
    buffer
        .feed(OutputStreamEvent::Data {
            stream_id: StreamId(7),
            start,
            text: text.into(),
        })
        .unwrap();
}
#[test]
fn streaming_matches_unicode_chunks_and_earliest_start_before_declaration_order() {
    let mut buffer = buffer();
    feed(&mut buffer, "中文ear");
    feed(&mut buffer, "ly late tail");
    let patterns =
        Patterns::new(&[Pattern::Text("late".into()), Pattern::Regex("early".into())]).unwrap();
    let result = buffer.expect(&patterns).unwrap().unwrap();
    assert_eq!(result.index, 1);
    assert_eq!(result.text, "early");
    let late = buffer.expect(&patterns).unwrap().unwrap();
    assert_eq!(late.index, 0);
    assert_eq!(buffer.pending_bytes(), 5);
}
#[test]
fn regex_captures_boundaries_and_pattern_limits_are_explicit() {
    let mut buffer = buffer();
    feed(&mut buffer, "answer=12");
    let result = buffer
        .expect(&Patterns::new(&[Pattern::Regex(r"answer=(\d+)".into())]).unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(result.groups, ["12"]);
    for pattern in ["", "a*", "("] {
        assert!(Patterns::new(&[Pattern::Regex(pattern.into())]).is_err());
    }
    assert!(Patterns::new(&vec![Pattern::Text("x".into()); 33]).is_err());
    assert!(Patterns::new(&[Pattern::Text("x".repeat(4097))]).is_err());
}
#[test]
fn discard_barrier_ahead_of_receiver_drops_queued_old_data_and_keeps_suffix() {
    let mut buffer = buffer();
    feed(&mut buffer, "old");
    assert!(!buffer.discard_through(6).unwrap());
    assert_eq!(buffer.pending_bytes(), 0);
    feed(&mut buffer, "oldnew");
    assert!(buffer.discard_through(6).unwrap());
    assert_eq!(
        buffer
            .expect(&Patterns::new(&[Pattern::Text("new".into())]).unwrap())
            .unwrap()
            .unwrap()
            .text,
        "new"
    );
}

#[test]
fn receive_buffer_compacts_consumed_prefix_without_changing_matching_or_cursor() {
    let mut buffer = buffer();
    let text = "x".repeat(70 * 1024);
    feed(&mut buffer, &text);
    let pattern = Patterns::new(&[Pattern::Text("x".into())]).unwrap();
    for _ in 0..(65 * 1024) {
        assert_eq!(buffer.expect(&pattern).unwrap().unwrap().text, "x");
    }
    assert_eq!(buffer.pending_bytes(), 5 * 1024);
    assert_eq!(buffer.received_cursor(), 70 * 1024);
    assert!(buffer.discard_through(70 * 1024).unwrap());
    assert_eq!(buffer.pending_bytes(), 0);
}
#[test]
fn stream_loss_and_overflow_are_fatal_and_never_match_queued_stale_data() {
    let mut buffer = buffer();
    feed(&mut buffer, "ready");
    assert!(
        buffer
            .feed(OutputStreamEvent::End {
                stream_id: StreamId(7),
                reason: StreamEndReason::OutputLost
            })
            .is_err()
    );
    assert!(
        buffer
            .expect(&Patterns::new(&[Pattern::Text("ready".into())]).unwrap())
            .is_err()
    );
    let mut overflow = super::tests::buffer();
    assert!(
        overflow
            .feed(OutputStreamEvent::Data {
                stream_id: StreamId(7),
                start: 0,
                text: "x".repeat(1024 * 1024 + 1)
            })
            .is_err()
    );
    assert!(overflow.error().unwrap().fatal());
}

#[test]
fn published_chinese_and_english_examples_compile_with_the_current_language() {
    for document in [
        include_str!("../../../docs-site/docs/guide/nyascript.md"),
        include_str!(
            "../../../docs-site/i18n/en/docusaurus-plugin-content-docs/current/guide/nyascript.md"
        ),
    ] {
        // Exercise both checkout conventions on every platform.
        let document = document.replace("\r\n", "\n");
        for document in [document.clone(), document.replace('\n', "\r\n")] {
            let examples: Vec<_> = document
                .split("```")
                .filter_map(|section| {
                    let (language, source) = section.split_once('\n')?;
                    (language.trim_end_matches('\r') == "text").then_some(source)
                })
                .collect();
            assert!(examples.len() >= 4);
            for example in examples {
                assert!(
                    compile(example).is_ok(),
                    "documentation example must compile"
                );
            }
        }
    }
}

#[test]
fn initially_paused_control_performs_no_host_effects_until_resumed() {
    let host = MockHost::default();
    let control = RunControl::default();
    control.pause();
    let worker_host = host.clone();
    let worker_control = control.clone();
    let program = compile(r#"let s=attach("router");sendln(s,"show");"#).unwrap();
    let worker = std::thread::spawn(move || {
        run_blocking(
            program,
            Arc::new(worker_host),
            RunOptions::default(),
            worker_control,
        )
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut events = host.0.events.lock().unwrap();
    while !events
        .iter()
        .any(|event| matches!(event, RunEvent::Status(crate::host::RunStatus::Paused)))
    {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero());
        events = host.0.changed.wait_timeout(events, remaining).unwrap().0;
    }
    drop(events);
    assert!(host.0.requests.lock().unwrap().is_empty());
    control.resume();
    assert!(worker.join().unwrap().succeeded());
    assert!(
        host.0
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|request| matches!(request, HostRequest::Send { .. }))
    );
}

#[test]
fn finished_callback_can_admit_a_replacement_at_the_worker_limit() {
    struct ReplacementHost {
        replacement: Mutex<Option<Result<crate::runtime::RunHandle, AutomationError>>>,
        changed: Condvar,
    }
    impl Host for ReplacementHost {
        fn request(
            &self,
            _request: HostRequest,
        ) -> futures::future::BoxFuture<'static, Result<HostResponse, AutomationError>> {
            async { Ok(HostResponse::Unit) }.boxed()
        }
        fn event(&self, event: RunEvent) {
            if matches!(event, RunEvent::Finished { .. }) {
                let replacement = crate::runtime::start(
                    compile("sleep(10000);").unwrap(),
                    Arc::new(MockHost::default()),
                    RunOptions::default(),
                );
                *self.replacement.lock().unwrap() = Some(replacement);
                self.changed.notify_all();
            }
        }
    }
    let mut held = Vec::new();
    for _ in 0..15 {
        held.push(
            crate::runtime::start(
                compile("sleep(10000);").unwrap(),
                Arc::new(MockHost::default()),
                RunOptions::default(),
            )
            .unwrap(),
        );
    }
    let host = Arc::new(ReplacementHost {
        replacement: Mutex::new(None),
        changed: Condvar::new(),
    });
    let last = crate::runtime::start(
        compile("sleep(10);").unwrap(),
        host.clone(),
        RunOptions::default(),
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut result = host.replacement.lock().unwrap();
    while result.is_none() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero());
        result = host.changed.wait_timeout(result, remaining).unwrap().0;
    }
    assert!(
        result.as_ref().unwrap().is_ok(),
        "finished worker must release admission before its callback"
    );
    result.take();
    drop(result);
    drop(last);
    drop(held);
}

#[test]
fn receive_session_task_and_environment_limits_fail_before_further_side_effects() {
    let host = MockHost::new(&"x".repeat(64), "");
    let outcome = run_blocking(
        compile(r#"let s=attach("router");sendln(s,"must not send");"#).unwrap(),
        Arc::new(host.clone()),
        RunOptions {
            max_receive_bytes: 32,
            ..Default::default()
        },
        RunControl::default(),
    );
    assert_eq!(outcome.error.unwrap().kind, ErrorKind::Limit);
    assert!(
        !host
            .0
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|request| matches!(request, HostRequest::Send { .. }))
    );
    let host = MockHost::default();
    let outcome = run_blocking(
        compile(r#"let a=attach("a");let b=attach("b");"#).unwrap(),
        Arc::new(host.clone()),
        RunOptions {
            max_sessions: 1,
            ..Default::default()
        },
        RunControl::default(),
    );
    assert_eq!(outcome.error.unwrap().kind, ErrorKind::Limit);
    assert_eq!(
        host.0
            .requests
            .lock()
            .unwrap()
            .iter()
            .filter(|request| matches!(request, HostRequest::Attach { .. }))
            .count(),
        1
    );
    for (source, options) in [
        (
            "let task=spawn {};",
            RunOptions {
                max_tasks: 1,
                ..Default::default()
            },
        ),
        (
            "let value=1;",
            RunOptions {
                max_value_bytes: 32,
                ..Default::default()
            },
        ),
    ] {
        let outcome = run_blocking(
            compile(source).unwrap(),
            Arc::new(MockHost::default()),
            options,
            RunControl::default(),
        );
        assert_eq!(outcome.error.unwrap().kind, ErrorKind::Limit);
    }
}

#[test]
fn cancellation_interrupts_an_unresolved_host_request() {
    struct PendingHost {
        called: Arc<(Mutex<bool>, Condvar)>,
    }
    impl Host for PendingHost {
        fn request(
            &self,
            _request: HostRequest,
        ) -> futures::future::BoxFuture<'static, Result<HostResponse, AutomationError>> {
            *self.called.0.lock().unwrap() = true;
            self.called.1.notify_all();
            futures::future::pending().boxed()
        }
        fn event(&self, _event: RunEvent) {}
    }
    let called = Arc::new((Mutex::new(false), Condvar::new()));
    let host = Arc::new(PendingHost {
        called: called.clone(),
    });
    let control = RunControl::default();
    let worker_control = control.clone();
    let (finished, result) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || {
        finished
            .send(run_blocking(
                compile(r#"let s=connect("router");"#).unwrap(),
                host,
                RunOptions::default(),
                worker_control,
            ))
            .unwrap()
    });
    let mut ready = called.0.lock().unwrap();
    while !*ready {
        let (next, timeout) = called
            .1
            .wait_timeout(ready, Duration::from_secs(5))
            .unwrap();
        assert!(!timeout.timed_out());
        ready = next;
    }
    drop(ready);
    control.cancel();
    assert_eq!(
        result
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
            .error
            .unwrap()
            .kind,
        ErrorKind::Cancelled
    );
    worker.join().unwrap();
}

#[test]
fn static_warnings_preserve_runtime_type_catches_and_list_comparison_behavior() {
    let host = MockHost::default();
    let outcome = execute(
        r#"
let s=attach("target");
try {regex("[");} catch error {log(error.kind);}
try {send_key(s,"ctrl+x");} catch error {log(error.kind);}
try {sleep(-1);} catch error {log(error.kind);}
let pattern=regex("ok");
try {let same=pattern==pattern;} catch error {log(error.kind);}
if [secret("password")]==[] {fail("wrong");}
log("completed");
"#,
        &host,
    );
    assert!(outcome.succeeded(), "{:?}", outcome.error);
    assert_eq!(host.logs(), ["Type", "Type", "Type", "Type", "completed"]);
    assert!(
        !host
            .0
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|request| matches!(request, HostRequest::SendKey { .. }))
    );
}

#[test]
fn dynamic_parameters_keep_runtime_validation_and_fatal_limits() {
    let host = MockHost::default();
    let outcome = execute(
        r#"
let s=attach("target");
let pattern="[";let timeout=-1;let key="unknown";
try {regex(pattern);} catch error {log(error.kind);}
try {sleep(timeout);} catch error {log(error.kind);}
try {send_key(s,key);} catch error {log(error.kind);}
let patterns=[];
try {wait_any(s,patterns);} catch error {log("must not catch");}
"#,
        &host,
    );
    assert_eq!(outcome.error.unwrap().kind, ErrorKind::Limit);
    assert_eq!(host.logs(), ["Type", "Type", "Type"]);
}

#[test]
fn log_events_and_propagated_child_failures_retain_their_source_task() {
    let host = MockHost::default();
    let outcome = execute(
        "let child=spawn {\n    log(\"child message\");\n    fail(\"child failed\");\n};\njoin(child);",
        &host,
    );
    let error = outcome.error.unwrap();
    assert_eq!(error.task, Some(1));
    assert_eq!((error.line, error.column), (3, 5));
    let events = host.0.events.lock().unwrap();
    assert!(events.iter().any(|event| matches!(
        event,
        RunEvent::Log { task: 1, location: SourceLocation { line: 2, column: 5 }, message, truncated: false }
            if message == "child message"
    )));
    assert!(!format!("{events:?}").contains("child message"));
    assert!(!format!("{error:?}").contains("child failed"));
}

#[test]
fn error_location_fills_only_missing_origin_fields() {
    let error = AutomationError::new(ErrorKind::Type, "fixed diagnostic")
        .located(7, SourceLocation { line: 3, column: 4 });
    let propagated = error.clone().located(
        0,
        SourceLocation {
            line: 10,
            column: 20,
        },
    );
    assert_eq!(propagated, error);
    let mut unknown_location = AutomationError::new(ErrorKind::Type, "fixed diagnostic");
    unknown_location.task = Some(7);
    let propagated = unknown_location.located(
        0,
        SourceLocation {
            line: 10,
            column: 20,
        },
    );
    assert_eq!(
        (propagated.line, propagated.column, propagated.task),
        (0, 0, Some(7))
    );
}
