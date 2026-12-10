use super::ShellFeatureState;
use gpui::RenderImage;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Window geometry and viewport-derived caches.
pub(in crate::features::shell) struct ShellViewportState {
    pub(in crate::features::shell) size: (f32, f32),
    pub(in crate::features::shell) wallpaper: WallpaperCache,
    pub(in crate::features::shell) last_change_at: Option<Instant>,
    pub(in crate::features::shell) title_drag_active_until: Option<Instant>,
}

#[derive(Clone)]
pub(in crate::features) struct WallpaperAsset {
    pub(super) image: Arc<RenderImage>,
    pub(super) width: u32,
    pub(super) height: u32,
}

impl WallpaperAsset {
    pub(in crate::features) fn image(&self) -> &Arc<RenderImage> {
        &self.image
    }

    pub(in crate::features) fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }
}

#[derive(Default)]
pub(in crate::features::shell) struct WallpaperCache {
    pub(super) requested_path: Option<String>,
    pub(super) asset: Option<WallpaperAsset>,
}
impl ShellViewportState {
    pub(in crate::features) fn update_size(&mut self, size: (f32, f32), now: Instant) -> bool {
        if self.size == size {
            return false;
        }
        self.size = size;
        self.last_change_at = Some(now);
        true
    }

    pub(in crate::features) fn mark_title_drag(&mut self, now: Instant, hold: Duration) {
        self.title_drag_active_until = Some(now + hold);
    }

    pub(in crate::features) fn title_drag_active(&self, now: Instant) -> bool {
        self.title_drag_active_until
            .is_some_and(|until| now < until)
    }
}
impl ShellFeatureState {
    #[cfg(test)]
    pub(in crate::features) fn clear_title_drag_activity_for_test(&mut self) {
        self.viewport.title_drag_active_until = None;
    }

    pub(in crate::features) fn viewport_size(&self) -> (f32, f32) {
        self.viewport.size
    }

    #[cfg(test)]
    pub(in crate::features) fn set_viewport_size_for_test(&mut self, size: (f32, f32)) {
        self.viewport.update_size(size, Instant::now());
    }

    pub(in crate::features) fn wallpaper_asset(&self) -> Option<&WallpaperAsset> {
        self.viewport.wallpaper.asset.as_ref()
    }

    pub(in crate::features) fn request_wallpaper(&mut self, path: Option<String>) -> bool {
        if self.viewport.wallpaper.requested_path == path {
            return false;
        }
        self.viewport.wallpaper.requested_path = path;
        self.viewport.wallpaper.asset = None;
        true
    }

    pub(in crate::features) fn wallpaper_is_requested(&self, path: &str) -> bool {
        self.viewport.wallpaper.requested_path.as_deref() == Some(path)
    }

    pub(in crate::features) fn cache_wallpaper(
        &mut self,
        path: String,
        image: Arc<RenderImage>,
        width: u32,
        height: u32,
    ) -> bool {
        if self.viewport.wallpaper.requested_path.as_deref() != Some(path.as_str()) {
            return false;
        }
        self.viewport.wallpaper.asset = Some(WallpaperAsset {
            image,
            width,
            height,
        });
        true
    }
}
