pub type DashboardHandler = Rc<dyn Fn(DashboardAction, Option<&mut Window>, &mut App)>;
use super::models::MonitoringSortKey;
use gpui::{App, ClickEvent, Window};
use nyaterm_core::MonitoringDashboardLayout;
use std::rc::Rc;
#[derive(Clone)]
pub enum DashboardAction {
    New,
    Edit,
    Clear,
    Delete,
    SetRunning(bool),
    Layout(MonitoringDashboardLayout),
    Columns(usize),
    Hover(String, bool),
    Open(String),
    Retry(String),
    Sort(MonitoringSortKey),
}
#[derive(Clone)]
pub struct DashboardActions(pub DashboardHandler);
impl DashboardActions {
    pub(super) fn click(
        &self,
        action: DashboardAction,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<> {
        let dispatch = self.0.clone();
        move |_, window, cx| {
            if matches!(action, DashboardAction::Open(_) | DashboardAction::Retry(_)) {
                cx.stop_propagation();
            }
            dispatch(action.clone(), Some(window), cx)
        }
    }
    pub(super) fn hover(&self, id: String) -> impl Fn(&bool, &mut Window, &mut App) + use<> {
        let dispatch = self.0.clone();
        move |hovered, window, cx| {
            dispatch(
                DashboardAction::Hover(id.clone(), *hovered),
                Some(window),
                cx,
            )
        }
    }
    pub(super) fn double_click(
        &self,
        id: String,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<> {
        let dispatch = self.0.clone();
        move |event, window, cx| {
            if matches!(event,ClickEvent::Mouse(mouse) if mouse.up.button==gpui::MouseButton::Left&& event.click_count()==2)
            {
                dispatch(DashboardAction::Open(id.clone()), Some(window), cx)
            }
        }
    }
}
