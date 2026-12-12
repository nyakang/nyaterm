//! Real WKWebView regression probe; the harness runs on AppKit's main thread.
#[cfg(any(target_os = "macos", test))]
mod fixture {
    use std::io::{self, BufRead, BufReader, Read, Write};
    use std::net::TcpStream;

    pub(super) fn serve(mut stream: TcpStream) -> io::Result<()> {
        // Darwin can inherit O_NONBLOCK from the listener. Every accepted
        // connection must finish reading its headers before we choose a page.
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(std::time::Duration::from_secs(2)))?;
        stream.set_write_timeout(Some(std::time::Duration::from_secs(2)))?;
        let response = response(&mut stream)?;
        stream.write_all(response.as_bytes())
    }

    fn response(reader: impl Read) -> io::Result<String> {
        let mut reader = BufReader::new(reader.take(8192));
        let mut request = String::new();
        loop {
            let start = request.len();
            if reader.read_line(&mut request)? == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "incomplete fixture request",
                ));
            }
            if &request[start..] == "\r\n" {
                break;
            }
        }
        let path = request
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1));
        let seed = path == Some("/seed");
        let late_title = path == Some("/late-title");
        let retained = request.lines().skip(1).any(|line| {
            line.split_once(':').is_some_and(|(name, value)| {
                name.eq_ignore_ascii_case("cookie")
                    && value
                        .split(';')
                        .any(|cookie| cookie.trim() == "marker=retained")
            })
        });
        let title = if seed {
            "seed"
        } else if late_title {
            "waiting"
        } else if retained {
            "retained"
        } else {
            "isolated"
        };
        let cookie = if seed {
            "Set-Cookie: marker=retained; Path=/\r\n"
        } else {
            ""
        };
        let script = if late_title {
            "<script>window.addEventListener('load', () => setTimeout(() => { document.title = 'updated'; }, 100));</script>"
        } else {
            ""
        };
        let body = format!(
            "<!doctype html><html><head><meta charset=\"utf-8\"><title>{title}</title></head><body>find this phrase{script}</body></html>"
        );
        Ok(format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n{cookie}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ))
    }

    #[cfg(test)]
    mod tests {
        use std::io::{self, Cursor, Read, Write};
        use std::net::{TcpListener, TcpStream};

        use super::{response, serve};

        struct Fragmented<'a>(Cursor<&'a [u8]>);

        impl Read for Fragmented<'_> {
            fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
                let count = output.len().min(1);
                self.0.read(&mut output[..count])
            }
        }

        #[test]
        fn fragmented_requests_preserve_seed_and_cookie_checks() {
            for (request, title) in [
                ("GET /seed HTTP/1.1\r\nHost: localhost\r\n\r\n", "seed"),
                (
                    "GET /check HTTP/1.1\r\ncookie: other=1; marker=retained\r\n\r\n",
                    "retained",
                ),
                ("GET /check HTTP/1.1\r\nHost: localhost\r\n\r\n", "isolated"),
                (
                    "GET /late-title HTTP/1.1\r\nHost: localhost\r\n\r\n",
                    "waiting",
                ),
            ] {
                let response = response(Fragmented(Cursor::new(request.as_bytes()))).unwrap();
                assert!(response.contains(&format!("<title>{title}</title>")));
                assert_eq!(response.contains("Set-Cookie:"), title == "seed");
                assert_eq!(
                    response.contains("document.title = 'updated'"),
                    title == "waiting"
                );
                let (headers, body) = response.split_once("\r\n\r\n").unwrap();
                assert!(headers.contains(&format!("Content-Length: {}", body.len())));
            }
        }

        #[test]
        fn accepted_nonblocking_connections_are_served_to_completion() {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            client
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let (stream, _) = listener.accept().unwrap();
            // Model Darwin's inherited listener flags on every platform.
            stream.set_nonblocking(true).unwrap();
            let worker = std::thread::spawn(move || serve(stream));
            client
                .write_all(b"GET /seed HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .unwrap();
            let mut response = String::new();
            client.read_to_string(&mut response).unwrap();
            worker.join().unwrap().unwrap();
            assert!(response.contains("<title>seed</title>"));
            assert!(response.contains("Set-Cookie: marker=retained;"));
        }

        #[test]
        fn incomplete_or_oversized_headers_never_produce_a_fixture_page() {
            for request in ["GET /seed HTTP/1.1\r\n".to_string(), "x".repeat(8193)] {
                assert_eq!(
                    response(request.as_bytes()).unwrap_err().kind(),
                    io::ErrorKind::UnexpectedEof
                );
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    native::run();
}

#[cfg(target_os = "macos")]
mod native {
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
                let Ok((stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                let _ = super::fixture::serve(stream);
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
        // Navigation callbacks alone miss titles updated after the load. This
        // page changes its title on a timer and must reach the same event sink.
        first
            .send(BrowserCommand::Navigate {
                url: format!("{base}late-title"),
            })
            .unwrap();
        title(&first, "updated");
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
        let mut title_seen = false;
        let mut loaded = false;
        wait(helper, expected, |event| {
            title_seen |=
                matches!(event, BrowserEvent::TitleChanged { title } if title == expected);
            loaded |= matches!(event, BrowserEvent::LoadingFinished { success: true, .. });
            title_seen && loaded
        });
    }
    fn wait(helper: &BrowserHelper, stage: &str, mut predicate: impl FnMut(&BrowserEvent) -> bool) {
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
