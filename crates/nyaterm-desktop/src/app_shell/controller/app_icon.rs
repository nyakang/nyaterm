use std::{collections::VecDeque, sync::Arc};

use gpui::{AppContext as _, Context};
use nyaterm_core::themes::appearance::{AppIconColors, SystemAppearance, effective_theme_id};

use super::DesktopController;
use crate::platform::app_icon::Artwork;

#[derive(Default)]
pub(super) struct IconState {
    appearance: SystemAppearance,
    requested: Option<AppIconColors>,
    generation: u64,
    // Each entry contains every size needed on this platform. Most recent first.
    cache: VecDeque<(AppIconColors, Arc<Artwork>)>,
}

impl IconState {
    fn request(&mut self, colors: AppIconColors) -> Option<(u64, Option<Arc<Artwork>>)> {
        if self.requested == Some(colors) {
            return None;
        }
        self.requested = Some(colors);
        self.generation += 1;
        let cached = self
            .cache
            .iter()
            .find(|(key, _)| *key == colors)
            .map(|(_, art)| art.clone());
        Some((self.generation, cached))
    }

    fn complete(&mut self, generation: u64, result: Option<Arc<Artwork>>) -> Option<&Artwork> {
        if self.generation != generation {
            return None;
        }
        let colors = self.requested?;
        let Some(art) = result else {
            self.requested = None;
            tracing::warn!("could not render application icon");
            return None;
        };
        self.cache.retain(|(key, _)| *key != colors);
        self.cache.push_front((colors, art));
        self.cache.truncate(8);
        self.cache.front().map(|(_, art)| art.as_ref())
    }
}

impl DesktopController {
    pub(in crate::app_shell) fn icon_appearance_changed(
        &mut self,
        appearance: SystemAppearance,
        cx: &mut Context<Self>,
    ) {
        if self.app_icon.appearance != appearance {
            self.app_icon.appearance = appearance;
            self.refresh_icon(cx);
        }
    }

    // Process state contains committed settings only, including during a live theme preview.
    pub(super) fn refresh_icon(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        {
            // The Dock reads the bundle's `icon.icns` while NyaTerm is stopped.
            // AppKit would replace it with a generated image while running,
            // leaving two visibly different Dock icons across process states.
            // Keep macOS on the bundle artwork so both states stay identical.
            let _ = cx;
            return;
        }
        let Some(state) = &self.process_state else {
            return;
        };
        let settings = &state.read(cx).snapshot().settings;
        let theme = effective_theme_id(settings, self.app_icon.appearance);
        let palette = nyaterm_ui::resolve_theme_palette(theme, &settings.custom_themes);
        let colors = settings
            .app_icon_color
            .colors([palette.primary, palette.primary_hover]);
        let Some((generation, cached)) = self.app_icon.request(colors) else {
            return;
        };
        #[cfg(windows)]
        let directory = self.runtime.local_dir().join("icons");
        cx.spawn(async move |this, cx| {
            let result = match cached {
                Some(art) => Some(art),
                None => {
                    cx.background_spawn(async move {
                        Artwork::render(
                            colors,
                            #[cfg(windows)]
                            &directory,
                        )
                        .map(Arc::new)
                    })
                    .await
                }
            };
            let _ = this.update(cx, |controller, cx| {
                if controller.process_quitting {
                    return;
                }
                let Some(art) = controller.app_icon.complete(generation, result) else {
                    return;
                };
                art.install(
                    #[cfg(windows)]
                    (controller.runtime.mode() == nyaterm_core::RuntimeMode::Installed),
                    cx,
                );
                #[cfg(not(target_os = "macos"))]
                controller.refresh_tray_icon();
            });
        })
        .detach();
    }

    #[cfg(not(target_os = "macos"))]
    pub(super) fn refresh_tray_icon(&self) {
        if let (Some(tray), Some((_, art))) = (&self.tray, self.app_icon.cache.front()) {
            tray.set_artwork(art.tray.clone());
        }
    }
}

#[test]
fn icon_cache_rejects_stale_results_and_reuses_recent_gradients() {
    use nyaterm_core::themes::appearance::AppIconColor;
    let mut state = IconState::default();
    let sample = |start, end| AppIconColors {
        gradient: [start, end],
        mark: 0xffffff,
    };
    #[cfg(windows)]
    let dir = tempfile::tempdir().unwrap();
    let art = Arc::new(
        Artwork::render(
            AppIconColor::Mint.colors([0, 0]),
            #[cfg(windows)]
            dir.path(),
        )
        .unwrap(),
    );
    let (first, _) = state.request(sample(1, 2)).unwrap();
    assert!(state.request(sample(1, 2)).is_none());
    let (next, _) = state.request(sample(2, 3)).unwrap();
    assert!(state.complete(first, Some(art.clone())).is_none());
    assert!(state.complete(next, Some(art.clone())).is_some());
    for i in 3..=10 {
        let (generation, cached) = state.request(sample(i, i + 1)).unwrap();
        assert!(cached.is_none());
        state.complete(generation, Some(art.clone()));
    }
    assert_eq!(state.cache.len(), 8);
    let (generation, cached) = state.request(sample(3, 4)).unwrap();
    assert!(Arc::ptr_eq(&cached.unwrap(), &art));
    state.complete(generation, Some(art.clone()));
    let gold = AppIconColors {
        gradient: [3, 4],
        mark: AppIconColor::BlackGold.mark(),
    };
    let (generation, cached) = state.request(gold).unwrap();
    assert!(cached.is_none());
    state.complete(generation, Some(art));
    let (generation, cached) = state.request(sample(2, 3)).unwrap();
    assert!(cached.is_none());
    assert!(state.complete(generation, None).is_none());
    assert!(state.request(sample(2, 3)).is_some());
}
