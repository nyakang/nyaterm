use std::borrow::Cow;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use nyaterm_store::{FlushBarrier, StoreBlockingClient, StoreConfig, StoreRuntime};

pub(crate) use nyaterm_core::test_support::TestTempDir as TestConfigDir;

/// Runs GPUI's test cleanup when a plain Rust test leaves its context's scope.
///
/// `add_window_view` and `add_empty_window` retain visual contexts until `quit`.
/// Dropping the original `TestAppContext` alone leaves those contexts, windows,
/// entities and their workers alive. Unlike `#[gpui::test]`, `#[test]` does not
/// call `quit` for us. Keep this guard in the owning scope, including when the
/// context variable is shadowed by a borrowed visual context.
#[must_use = "keep the cleanup guard alive until the test context is no longer used"]
pub(crate) struct TestAppCleanup {
    cx: gpui::TestAppContext,
}

impl TestAppCleanup {
    pub(crate) fn new(cx: &gpui::TestAppContext) -> Self {
        Self { cx: cx.clone() }
    }
}

impl Drop for TestAppCleanup {
    fn drop(&mut self) {
        self.cx.quit();
    }
}

/// Opens an isolated test store and waits until its redb worker is ready.
///
/// Waiting on the barrier is part of the cleanup contract: without it, a very
/// short test can remove its untouched directory before the worker starts, and
/// the late worker then recreates `config/nyaterm.redb` after cleanup.
pub(crate) fn blocking_test_store(root: &Path) -> StoreBlockingClient {
    let runtime = StoreRuntime::spawn(StoreConfig {
        config_dir: root.join("config"),
        portable_key_path: None,
    })
    .expect("spawn test store");
    let store = runtime.blocking_client();
    store
        .request(0, FlushBarrier)
        .expect("receive test store barrier")
        .outcome
        .expect("initialize test store");
    store
}

pub(crate) fn spawn_webdav_service_unavailable_server() -> (String, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("mock WebDAV listener");
    let endpoint = format!("http://{}", listener.local_addr().expect("mock address"));
    listener
        .set_nonblocking(true)
        .expect("nonblocking listener");
    let server = std::thread::spawn(move || {
        // Sync jobs queue behind the process-wide lock during parallel test runs.
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(Instant::now() < deadline, "WebDAV request was not sent");
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(error) => panic!("mock accept failed: {error}"),
            }
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("read timeout");
        let mut request = Vec::new();
        let mut buffer = [0; 1024];
        let read_deadline = Instant::now() + Duration::from_secs(15);
        while !request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
            let count = match stream.read(&mut buffer) {
                Ok(count) => count,
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock
                            | std::io::ErrorKind::TimedOut
                            | std::io::ErrorKind::Interrupted
                    ) =>
                {
                    assert!(
                        Instant::now() < read_deadline,
                        "WebDAV request headers timed out"
                    );
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                Err(error) => panic!("mock request headers: {error}"),
            };
            assert!(count > 0, "incomplete request");
            request.extend_from_slice(&buffer[..count]);
            assert!(request.len() < 16 * 1024, "oversized mock request");
        }
        assert!(request.starts_with(b"MKCOL "));
        stream
            .write_all(
                b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
            .expect("mock response");
    });
    (endpoint, server)
}

/// Strictly exercises the metadata reads used by a connection probe.
pub(crate) fn spawn_webdav_healthy_server() -> (String, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("mock WebDAV listener");
    let endpoint = format!("http://{}", listener.local_addr().expect("mock address"));
    listener
        .set_nonblocking(true)
        .expect("nonblocking listener");
    let server = std::thread::spawn(move || {
        for method in ["PROPFIND", "GET"] {
            let deadline = Instant::now() + Duration::from_secs(60);
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < deadline, "missing WebDAV {method}");
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("mock accept failed: {error}"),
                }
            };
            stream.set_nonblocking(false).expect("blocking stream");
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .expect("read timeout");
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).expect("request headers");
                request.push(byte[0]);
                assert!(request.len() < 16 * 1024, "oversized mock headers");
            }
            let head = String::from_utf8(request).expect("HTTP headers");
            let mut line = head
                .lines()
                .next()
                .expect("request line")
                .split_whitespace();
            assert_eq!(line.next(), Some(method));
            let path = line.next().expect("request path");
            let header = |name: &str| {
                head.lines()
                    .filter_map(|line| line.split_once(':'))
                    .find_map(|(key, value)| key.eq_ignore_ascii_case(name).then(|| value.trim()))
            };
            let length: usize = header("Content-Length").unwrap_or("0").parse().unwrap();
            assert!(length < 16 * 1024, "oversized mock body");
            let mut body = vec![0; length];
            stream.read_exact(&mut body).expect("request body");
            if method == "PROPFIND" {
                assert!(path.ends_with("/sync/heads/"), "unexpected listing path");
                assert_eq!(header("Depth"), Some("1"));
                assert!(body.windows(8).any(|part| part == b"propfind"));
                let body = "<D:multistatus xmlns:D=\"DAV:\"/>";
                write!(stream, "HTTP/1.1 207 Multi-Status\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            } else {
                assert!(
                    path.ends_with("/sync/latest.redb"),
                    "unexpected pointer path"
                );
                assert!(body.is_empty());
                stream
                    .write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    )
                    .unwrap();
            }
        }
        assert!(
            matches!(listener.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock)
        );
    });
    (endpoint, server)
}

/// An asset source that resolves icons exactly like the application does.
///
/// The shell serves NyaTerm's own icon bundle first and falls back to
/// gpui-kit's *default* icon pack, which only holds a small subset of the
/// Lucide catalog. A probe that served the complete catalog would paint icons
/// the real application cannot resolve, so a broken icon would look fine in
/// the probe and stay blank in the shell.
///
/// This source reads the icons the application actually ships from disk and
/// resolves everything else through the same fallback the shell uses.
pub(crate) struct ProbeAssets {
    root: PathBuf,
}

impl ProbeAssets {
    pub(crate) fn new() -> Self {
        Self {
            root: Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("nyaterm-app")
                .join("assets"),
        }
    }
}

impl gpui::AssetSource for ProbeAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let relative = path.trim_start_matches('/');
        if relative.is_empty() {
            return Ok(None);
        }
        if let Ok(bytes) = std::fs::read(self.root.join(relative)) {
            return Ok(Some(Cow::Owned(bytes)));
        }
        // The shell reports an icon it cannot resolve as "no asset" rather
        // than as an error, so a missing icon paints nothing instead of
        // failing the whole render.
        match gpui_kit_assets::Assets.load(path) {
            Ok(asset) => Ok(asset),
            Err(_) => Ok(None),
        }
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<gpui::SharedString>> {
        let prefix = path.trim_start_matches('/').trim_end_matches('/');
        let mut entries = Vec::new();
        collect_asset_files(&self.root, &self.root, prefix, &mut entries);
        if let Ok(pack) = gpui_kit_assets::Assets.list(prefix) {
            for entry in pack {
                if !entries.contains(&entry) {
                    entries.push(entry);
                }
            }
        }
        Ok(entries)
    }
}

/// Collect the shipped asset files below `prefix` as paths relative to `root`.
fn collect_asset_files(root: &Path, dir: &Path, prefix: &str, out: &mut Vec<gpui::SharedString>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_asset_files(root, &path, prefix, out);
            continue;
        }
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let relative = relative.to_string_lossy().replace('\\', "/");
        if relative.starts_with(prefix) {
            out.push(gpui::SharedString::from(relative));
        }
    }
}

#[test]
fn test_config_dir_removes_its_tree_on_drop() {
    let path = {
        let dir = TestConfigDir::new("nyaterm-test-cleanup");
        std::fs::create_dir_all(dir.path().join("config")).expect("create test tree");
        dir.path().to_path_buf()
    };

    assert!(!path.exists(), "temporary test tree was not removed");
}

#[test]
fn synchronized_test_store_cannot_recreate_its_tree_after_cleanup() {
    let path = {
        let dir = TestConfigDir::new("nyaterm-test-store-cleanup");
        let path = dir.path().to_path_buf();
        let store = blocking_test_store(dir.path());
        assert!(path.join("config/nyaterm.redb").is_file());
        drop(store);
        path
    };

    // This delay would expose the old race: an unsynchronized worker could
    // start after the guard returned and recreate the database behind it.
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(
        !path.exists(),
        "the storage worker recreated its temporary tree after cleanup"
    );
}

/// GPUI readback uses straight-alpha BGRA. The PNG encoder expects RGBA.
pub(crate) fn save_screenshot(
    image: gpui::BgraImage,
    path: impl AsRef<Path>,
) -> image::ImageResult<()> {
    let size = image.size();
    let mut pixels = image.into_bytes();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    image::save_buffer(
        path,
        &pixels,
        size.width.0 as u32,
        size.height.0 as u32,
        image::ColorType::Rgba8,
    )
}

#[test]
fn screenshot_preserves_straight_alpha_and_swaps_red_and_blue() {
    let dir = TestConfigDir::new("nyaterm-readback");
    std::fs::create_dir_all(dir.path()).unwrap();
    let path = dir.join("readback.png");
    let image = gpui::BgraImage::from_bgra(1, 1, vec![32, 64, 128, 192]).unwrap();
    save_screenshot(image, &path).unwrap();
    assert_eq!(
        image::open(path).unwrap().to_rgba8().as_raw(),
        &[128, 64, 32, 192]
    );
}

#[cfg(test)]
mod gpui_cleanup_tests {
    use std::cell::Cell;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::rc::Rc;

    use gpui::{Context, Entity, IntoElement, Render, TestAppContext, Window, div};

    use crate::features::NyaTermApp;
    use crate::features::test_support::app_with_visible_local_session;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    struct WindowProbe {
        released: Rc<Cell<usize>>,
    }

    impl Render for WindowProbe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    impl Drop for WindowProbe {
        fn drop(&mut self) {
            self.released.set(self.released.get() + 1);
        }
    }

    fn assert_visual_cleanup(panic_in_test: bool) {
        let released = Rc::new(Cell::new(0));
        let quit_called = Rc::new(Cell::new(false));
        let result = catch_unwind(AssertUnwindSafe(|| {
            let mut cx = TestAppContext::single();
            let _test_app_cleanup = TestAppCleanup::new(&cx);
            let quit_called = Rc::clone(&quit_called);
            cx.on_quit(move || quit_called.set(true));
            cx.add_empty_window();
            for _ in 0..2 {
                let released = Rc::clone(&released);
                let (_, cx) = cx.add_window_view(move |_, _| WindowProbe { released });
                cx.run_until_parked();
            }
            assert_eq!(released.get(), 0);
            if panic_in_test {
                panic!("exercise GPUI cleanup on unwind");
            }
        }));
        assert_eq!(result.is_err(), panic_in_test);
        assert!(quit_called.get(), "GPUI quit callbacks were not run");
        assert_eq!(released.get(), 2, "window entities survived test cleanup");
    }

    #[test]
    fn visual_contexts_release_window_entities_at_scope_exit() {
        assert_visual_cleanup(false);
    }

    #[test]
    fn visual_contexts_release_window_entities_during_panic_unwind() {
        assert_visual_cleanup(true);
    }

    struct AppWindow {
        _app: Entity<NyaTermApp>,
    }

    impl Render for AppWindow {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[test]
    fn repeated_visual_tests_release_apps_and_their_worker_owned_resources() {
        for _ in 0..16 {
            let root = TestConfigDir::new("nyaterm-visual-test-cleanup");
            let weak = {
                let mut cx = TestAppContext::single();
                let _test_app_cleanup = TestAppCleanup::new(&cx);
                let app = app_with_visible_local_session(&mut cx, root.path(), "session");
                let weak = app.downgrade();
                cx.add_window_view(move |_, _| AppWindow { _app: app });
                weak
            };
            assert!(
                weak.upgrade().is_none(),
                "test window retained its NyaTermApp"
            );
            assert!(
                !root.path().exists(),
                "worker-owned app resources survived cleanup"
            );
        }
    }
}
