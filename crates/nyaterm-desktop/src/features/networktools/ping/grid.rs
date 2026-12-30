use std::rc::Rc;
use std::sync::Arc;

use gpui::{App, Entity, IntoElement, Window};
use nyaterm_networktools_gpui::tables::ping_grid::PingCellSample;
pub use nyaterm_networktools_gpui::tables::ping_grid::{PingGridActions, PingGridState};
use nyaterm_ui::ThemePalette;

use crate::features::NyaTermApp;

pub fn render_ping_grid(
    state: &mut PingGridState,
    app: &Entity<NyaTermApp>,
    targets: Arc<[String]>,
    palette: ThemePalette,
    actions: &PingGridActions,
    window: &Window,
) -> impl IntoElement {
    let app = app.clone();
    let lookup = Rc::new(move |cx: &App, ip: &str| {
        app.read(cx)
            .networktools
            .ping
            .results
            .get(ip)
            .map(|res| PingCellSample {
                success: res.success,
                latency_ms: res.latency_ms,
                error: res.error.clone(),
            })
    });
    nyaterm_networktools_gpui::tables::ping_grid::render_ping_grid(
        state, lookup, targets, palette, actions, window,
    )
}
