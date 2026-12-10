//! Real WKWebView regression probe; the harness runs on AppKit's main thread.
#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    native::run();
}

#[cfg(target_os = "macos")]
mod native {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use nyaterm_browser::profile::Profile;
    use nyaterm_browser::{
        BrowserCommand, BrowserEvent, BrowserHelper, PROTOCOL_VERSION, PhysicalRect, SpawnOptions,
    };
    use objc2::rc::Retained;
    use objc2::{MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{NSApplication, NSBackingStoreType, NSWindow, NSWindowStyleMask};
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_foundation::{NSDate, NSRunLoop};

    pub fn run() {
        let mtm = MainThreadMarker::new().expect("native probe must run on main thread");
        let app = NSApplication::sharedApplication(mtm);
        app.finishLaunching();
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(640.0, 480.0)),
                NSWindowStyleMask::Borderless,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        window.orderFrontRegardless();
        let parent = window
            .contentView()
            .map(|view| Retained::as_ptr(&view) as u64)
            .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}/", listener.local_addr().unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let server = std::thread::spawn(move || {
            while !stopping.load(Ordering::Acquire) {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut request = [0; 8192];
                let Ok(count) = stream.read(&mut request) else {
                    continue;
                };
                let request = String::from_utf8_lossy(&request[..count]);
                let seed = request.starts_with("GET /seed ");
                let title = if seed {
                    "seed"
                } else if request.contains("marker=retained") {
                    "retained"
                } else {
                    "isolated"
                };
                let cookie = if seed {
                    "Set-Cookie: marker=retained; Path=/\r\n"
                } else {
                    ""
                };
                let body = format!(
                    "<html><head><title>{title}</title></head><body>find this phrase</body></html>"
                );
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n{cookie}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let profile = Profile::new();
        let mut first = open(parent, &profile, &format!("{base}seed"));
        title(&first, "seed");
        for forward in [true, false] {
            first
                .send(BrowserCommand::Find {
                    query: "find this phrase".into(),
                    forward,
                    match_case: true,
                })
                .unwrap();
            wait(&first, "find", |event| {
                matches!(event, BrowserEvent::FindResult { found: true })
            });
        }
        close(&mut first);
        let mut restarted = open(parent, &profile, &format!("{base}check"));
        title(&restarted, "retained");
        close(&mut restarted);
        drop(profile);
        let isolated = Profile::new();
        let mut separate = open(parent, &isolated, &format!("{base}check"));
        title(&separate, "isolated");
        close(&mut separate);
        drop(isolated);
        let transient = Profile::new();
        let mut closing = open(parent, &transient, &format!("{base}check"));
        // The worker has not yet created its view. Release the window before
        // pumping its queued creation/disposal callbacks.
        closing.shutdown();
        window.setContentView(None);
        drop(window);
        close(&mut closing);
        drop(transient);
        pump();
        stop.store(true, Ordering::Release);
        server.join().unwrap();
    }

    fn open(parent: u64, profile: &Profile, url: &str) -> BrowserHelper {
        let helper = BrowserHelper::spawn_in_process(
            SpawnOptions {
                parent,
                user_data_dir: profile.path().into(),
                proxy: None,
                allow_invalid_certificates: false,
                label: "WKWebView regression".into(),
            },
            Some(profile.clone()),
            Arc::new(()),
        )
        .unwrap();
        helper
            .send(BrowserCommand::Initialize {
                protocol: PROTOCOL_VERSION,
                url: url.into(),
                origin_url: url.into(),
                rect: PhysicalRect::new(0, 0, 640, 480),
                scale_milli: 1000,
            })
            .unwrap();
        helper
            .send(BrowserCommand::SetVisible { visible: true })
            .unwrap();
        helper
    }
    fn title(helper: &BrowserHelper, expected: &str) {
        wait(
            helper,
            expected,
            |event| matches!(event, BrowserEvent::TitleChanged { title } if title == expected),
        );
    }
    fn wait(helper: &BrowserHelper, stage: &str, predicate: impl Fn(&BrowserEvent) -> bool) {
        eprintln!("WKWebView probe: waiting for {stage}");
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            pump();
            for event in helper.drain_events() {
                // Only test-stage/event kinds are logged, never page contents,
                // URLs or credentials.
                eprintln!("{stage}: {:?}", std::mem::discriminant(&event));
                assert!(
                    !matches!(
                        event,
                        BrowserEvent::Fatal { .. } | BrowserEvent::ProcessFailed { .. }
                    ),
                    "native browser failed during {stage}"
                );
                assert!(
                    !matches!(event, BrowserEvent::LoadingFinished { success: false, .. }),
                    "page load failed during {stage}"
                );
                if predicate(&event) {
                    return;
                }
            }
            assert!(
                Instant::now() < deadline,
                "WKWebView did not produce the expected {stage} event"
            );
        }
    }
    fn close(helper: &mut BrowserHelper) {
        helper.shutdown();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !helper.is_closed() {
            pump();
            assert!(Instant::now() < deadline, "WKWebView did not close");
        }
    }
    fn pump() {
        NSRunLoop::currentRunLoop().runUntilDate(&NSDate::dateWithTimeIntervalSinceNow(0.01));
    }
}
