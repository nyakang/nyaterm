//! Entry point: wire stdin to a UI thread that owns the webview.
//!
//! Two threads by design. WebView2 objects are apartment-bound, so everything
//! that touches the controller — commands and callbacks alike — has to happen on
//! one thread that also pumps messages. The main thread therefore does nothing
//! but read frames, which keeps a slow or blocking stdin from ever stalling the
//! compositor.

mod args;
mod emitter;
#[cfg(windows)]
mod host;
#[cfg(windows)]
mod view;
#[cfg(windows)]
mod window;

fn main() {
    let code = match args::Args::parse(std::env::args_os().skip(1)) {
        Ok(args) => run(args),
        Err(message) => {
            eprintln!("nyaterm-browser-helper: {message}");
            2
        }
    };
    std::process::exit(code);
}

#[cfg(windows)]
fn run(args: args::Args) -> i32 {
    host::run(args)
}

#[cfg(not(windows))]
fn run(_args: args::Args) -> i32 {
    // The policy layer already degrades `embedded` to the system browser on
    // these platforms; this exists so the workspace still builds and so a
    // mistaken direct launch explains itself.
    eprintln!(
        "nyaterm-browser-helper: this build has no webview host; open the connection in the system browser"
    );
    3
}
