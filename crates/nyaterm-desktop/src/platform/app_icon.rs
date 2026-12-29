//! Native icon pixels are prepared on the background executor. Only installation
//! touches GPUI windows or operating system UI objects.
use gpui::{App, WindowOptions};
use nyaterm_core::themes::appearance::AppIconColors;
#[cfg(not(target_os = "macos"))]
use nyaterm_preview::icons::render_app_icon;

#[cfg(not(target_os = "macos"))]
const MARK: &str = include_str!("../../../nyaterm-app/assets/icons/logo.svg");

pub(crate) struct Artwork {
    #[cfg(not(target_os = "macos"))]
    pub tray: Vec<u8>,
    #[cfg(target_os = "linux")]
    window: std::sync::Arc<gpui::BgraImage>,
    #[cfg(target_os = "linux")]
    property: Vec<u32>,
    #[cfg(target_os = "linux")]
    atom: Option<u32>,
    #[cfg(windows)]
    windows: [Vec<u8>; 2],
    #[cfg(windows)]
    resource: Option<std::path::PathBuf>,
}

#[cfg(target_os = "linux")]
struct WindowIcon(std::sync::Arc<gpui::BgraImage>);
#[cfg(target_os = "linux")]
impl gpui::Global for WindowIcon {}

#[cfg(windows)]
fn png(colors: AppIconColors, size: u32) -> Option<Vec<u8>> {
    let image = render_app_icon(MARK, colors, size, false)?;
    let mut out = std::io::Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

impl Artwork {
    pub(crate) fn render(
        colors: AppIconColors,
        #[cfg(windows)] directory: &std::path::Path,
    ) -> Option<Self> {
        #[cfg(target_os = "macos")]
        {
            // macOS restores the bundle icon when the process exits. The
            // bundle contains the authoritative Dock artwork, so do not create
            // a second runtime icon that would differ while the app is open.
            let _ = colors;
        }
        #[cfg(target_os = "linux")]
        let (window, property) = {
            let mut pixels = render_app_icon(MARK, colors, 128, false)?.into_raw();
            for px in pixels.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
            let image = gpui::BgraImage::from_bgra(128, 128, pixels).ok()?;
            let mut data = vec![128, 128];
            data.extend(image.pixels().iter().copied().map(u32::from_le_bytes));
            (std::sync::Arc::new(image), data)
        };
        Some(Self {
            #[cfg(not(target_os = "macos"))]
            tray: render_app_icon(MARK, colors, 32, false)?.into_raw(),
            #[cfg(target_os = "linux")]
            window,
            #[cfg(target_os = "linux")]
            property,
            #[cfg(target_os = "linux")]
            atom: super::linux::window_icon_atom(),
            #[cfg(windows)]
            windows: [png(colors, 32)?, png(colors, 64)?],
            #[cfg(windows)]
            resource: resource::write(directory, colors)
                .map_err(|_| tracing::warn!("could not cache taskbar icon"))
                .ok(),
        })
    }

    pub(crate) fn install(&self, #[cfg(windows)] installed: bool, cx: &mut App) {
        #[cfg(target_os = "linux")]
        {
            cx.set_global(WindowIcon(self.window.clone()));
            let Some(atom) = self.atom else { return };
            for handle in cx.windows() {
                let _ = handle.update(cx, |_, window, _| {
                    super::linux::set_window_icon(window, atom, &self.property)
                });
            }
        }
        #[cfg(windows)]
        windows::install(&self.windows, self.resource.as_deref(), installed, cx);
        // macOS deliberately keeps the bundle's CFBundleIconFile as the Dock
        // icon. Setting a generated NSApplication icon here makes the running
        // and stopped states use different artwork.
        let _ = cx;
    }
}

pub(crate) fn window_options(options: WindowOptions, cx: &mut App) -> WindowOptions {
    #[cfg(target_os = "linux")]
    if let Some(icon) = cx.try_global::<WindowIcon>() {
        return WindowOptions {
            icon: Some(icon.0.clone()),
            ..options
        };
    }
    #[cfg(windows)]
    windows::schedule_apply_pending(cx);
    #[cfg(target_os = "macos")]
    let _ = cx;
    options
}

#[cfg(any(windows, all(test, not(target_os = "macos"))))]
mod resource;
#[cfg(windows)]
mod windows;
