use std::{cell::RefCell, collections::HashMap, rc::Rc, sync::Arc};

use gpui::{
    Context, Entity, IntoElement, Modifiers, Render, ScrollStrategy, TestAppContext,
    UniformListScrollHandle, VisualTestContext, Window, point, prelude::*, px, rgb, size,
};
use nyaterm_remote_ops::docker::{
    DockerComposeProject, DockerComposeService, DockerContainer, DockerImage, DockerNetwork,
    DockerVolume, RemoteDockerOverview,
};
use nyaterm_ui::sizing::{UiDensity, UiMetrics};
use nyaterm_ui::{NyaInputState, ThemePalette};

use crate::actions::RemoteMonitorAction;
use crate::docker_view::docker_panel;
use crate::formatting::docker_compose_project_key;
use crate::models::{DockerConfirmAction, DockerTab};
use crate::panels::{PanelChrome, RemoteMonitorKind, RemoteMonitorPanel};
use crate::presentation::{DockerDerivedItems, DockerPresentationState};
use crate::test_support::TestAppCleanup;

const TABS: [DockerTab; 5] = [
    DockerTab::Containers,
    DockerTab::Images,
    DockerTab::Volumes,
    DockerTab::Networks,
    DockerTab::Compose,
];

struct DockerListFixture {
    panel: Entity<RemoteMonitorPanel>,
    search: Entity<NyaInputState>,
    state: DockerPresentationState,
    tab: DockerTab,
    scroll: UniformListScrollHandle,
    palette: ThemePalette,
    metrics: UiMetrics,
}

impl DockerListFixture {
    fn row_id(&self, index: usize) -> String {
        let overview = self.state.overview.as_ref().unwrap();
        match self.tab {
            DockerTab::Containers => format!("docker-container-c{index:03}"),
            DockerTab::Images => format!("docker-image-{index}"),
            DockerTab::Volumes => format!("docker-volume-{}", overview.volumes[index].name),
            DockerTab::Networks => format!("docker-network-n{index}"),
            DockerTab::Compose => {
                let project = &overview.compose_projects[index];
                format!(
                    "docker-compose-project-{}",
                    docker_compose_project_key(&project.name, None)
                )
            }
        }
    }
}

impl Render for DockerListFixture {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        nyaterm_ui::sizing::publish_window_metrics(window, self.metrics, cx);
        let overview = self.state.overview.as_ref().unwrap();
        let data = match self.tab {
            DockerTab::Containers => {
                DockerDerivedItems::Containers(overview.containers.clone().into())
            }
            DockerTab::Images => DockerDerivedItems::Images(overview.images.clone().into()),
            DockerTab::Volumes => DockerDerivedItems::Volumes(overview.volumes.clone().into()),
            DockerTab::Networks => DockerDerivedItems::Networks(overview.networks.clone().into()),
            DockerTab::Compose => {
                DockerDerivedItems::Compose(overview.compose_projects.clone().into())
            }
        };
        let chrome = PanelChrome {
            metrics: self.metrics,
            palette: self.palette,
            surface: rgb(self.palette.surface),
            transparent_surface: rgb(self.palette.surface),
            transparent_section_header: rgb(self.palette.section_header),
        };
        let width = f32::from(window.viewport_size().width);
        self.panel.update(cx, |_, cx| {
            docker_panel(
                chrome,
                true,
                self.state.clone(),
                data,
                self.tab,
                width,
                self.search.clone(),
                self.scroll.clone(),
                self.scroll.clone(),
                Default::default(),
                cx,
            )
        })
    }
}

fn overview(count: usize) -> RemoteDockerOverview {
    RemoteDockerOverview {
        available: true,
        compose_available: true,
        containers: (0..count)
            .map(|index| DockerContainer {
                id: format!("c{index:03}"),
                name: format!("container-{index:03}-{}", "long-name-".repeat(12)),
                image: "registry.example.test/team/long-image-name:latest".repeat(4),
                status: "Up".into(),
                state: "running".into(),
                ports: String::new(),
                created_at: String::new(),
                size: String::new(),
                stats: None,
            })
            .collect(),
        images: (0..count)
            .map(|index| DockerImage {
                id: format!("i{index}"),
                repository: "long/repository/name/".repeat(12),
                tag: "latest".into(),
                size: "123 MB".into(),
                created_since: "2 hours ago".into(),
            })
            .collect(),
        volumes: (0..count)
            .map(|index| DockerVolume {
                name: format!("volume-{index}-{}", "long-name-".repeat(12)),
                driver: "local".into(),
            })
            .collect(),
        networks: (0..count)
            .map(|index| DockerNetwork {
                id: format!("n{index}"),
                name: "long-network-name-".repeat(12),
                driver: "bridge".into(),
                scope: "local".into(),
            })
            .collect(),
        compose_projects: (0..count)
            .map(|index| DockerComposeProject {
                name: format!("project-{index}-{}", "long-name-".repeat(12)),
                status: "running(1)".into(),
                config_files: String::new(),
            })
            .collect(),
        ..RemoteDockerOverview::default()
    }
}

fn fixture(
    cx: &mut TestAppContext,
    count: usize,
    events: Rc<RefCell<Vec<RemoteMonitorAction>>>,
) -> Entity<DockerListFixture> {
    cx.update(nyaterm_ui::init_components);
    let panel = cx.new(|_| {
        RemoteMonitorPanel::new(
            RemoteMonitorKind::Docker,
            Rc::new(move |action, _, _| {
                if matches!(action, RemoteMonitorAction::CheckContainer(_)) {
                    return true;
                }
                events.borrow_mut().push(action);
                true
            }),
        )
    });
    let search = cx.new(|cx| NyaInputState::new(cx, ""));
    cx.new(|_| DockerListFixture {
        panel,
        search,
        tab: DockerTab::Containers,
        scroll: UniformListScrollHandle::new(),
        palette: nyaterm_ui::theme_palette("github-dark"),
        metrics: UiMetrics::default(),
        state: DockerPresentationState {
            selection: Default::default(),
            resolved: None,
            generation: 0,
            authorization_required: false,
            overview: Some(Arc::new(overview(count))),
            loaded_resources: TABS.into_iter().collect(),
            status: String::new(),
            details: None,
            details_container_id: None,
            container_menu_id: None,
            compose_menu_id: None,
            tab_menu_open: false,
            search_draft: String::new(),
            compose_expanded: Arc::default(),
            compose_services: Arc::default(),
            compose_service_errors: Arc::default(),
            pending: false,
        },
    })
}

fn bounds(cx: &mut VisualTestContext, selector: String) -> Option<gpui::Bounds<gpui::Pixels>> {
    // GPUI's test lookup requires static selectors; these bounded fixture IDs
    // live only for the test process.
    cx.debug_bounds(Box::leak(selector.into_boxed_str()))
}

fn row_bounds(
    cx: &mut VisualTestContext,
    fixture: &Entity<DockerListFixture>,
    index: usize,
) -> Option<gpui::Bounds<gpui::Pixels>> {
    let id = cx.read(|cx| fixture.read(cx).row_id(index));
    bounds(cx, id)
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        _ = window.draw(cx);
    });
}

fn test_context() -> TestAppContext {
    // The shared catalog must be initialized on its dedicated worker before a
    // GPUI test thread renders translated Docker labels.
    nyaterm_i18n::preload().expect("catalog");
    TestAppContext::single()
}

#[test]
fn docker_rows_keep_two_lines_and_actions_inside_narrow_panels() {
    let mut cx = test_context();
    let _cleanup = TestAppCleanup::new(&cx);
    let fixture = fixture(&mut cx, 2, Rc::default());
    let (_, ref mut cx) =
        cx.add_window_view(|window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
    for (theme, density) in ["github-dark", "github-light"]
        .into_iter()
        .flat_map(|theme| [UiDensity::Standard, UiDensity::Compact].map(|density| (theme, density)))
    {
        let metrics = UiMetrics::new(density);
        for width in [200., 320., 480.] {
            cx.simulate_resize(size(px(width), px(320.)));
            for tab in TABS {
                fixture.update(cx, |fixture, cx| {
                    fixture.tab = tab;
                    fixture.metrics = metrics;
                    fixture.palette = nyaterm_ui::theme_palette(theme);
                    nyaterm_ui::apply_component_theme(
                        fixture.palette,
                        gpui::font("monospace"),
                        px(13.),
                        cx,
                    );
                    cx.notify();
                });
                draw(cx);
                let id = cx.read(|cx| fixture.read(cx).row_id(0));
                let row = bounds(cx, id.clone()).expect("first row");
                let next = row_bounds(cx, &fixture, 1).expect("second row");
                let title = bounds(cx, format!("{id}-title")).unwrap();
                let detail = bounds(cx, format!("{id}-detail")).unwrap();
                assert_eq!(
                    row.size.height,
                    px(metrics.docker_row_height()),
                    "{tab:?}/{width}/{theme}/{density:?}"
                );
                assert_eq!(next.top(), row.bottom(), "no card gaps");
                assert_eq!(
                    row.top(),
                    px(metrics.choose(88., 80.) + 4. + metrics.form_control_height()),
                    "engine selector, search and tabs directly precede the list"
                );
                assert!(
                    title.right() <= row.right() - px(36.),
                    "reserve action space: {tab:?}"
                );
                assert!(detail.right() <= row.right() - px(36.));
                assert!(title.bottom() <= detail.top());
                assert!(detail.bottom() < row.bottom());
                assert!(
                    row.right() <= px(width),
                    "row bounds {row:?}: {tab:?}/{width}/{theme}"
                );
            }
        }
    }
}

#[test]
fn docker_virtual_lists_reach_the_last_row_at_the_same_height() {
    let mut cx = test_context();
    let _cleanup = TestAppCleanup::new(&cx);
    let fixture = fixture(&mut cx, 100, Rc::default());
    let (_, ref mut cx) =
        cx.add_window_view(|window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
    cx.simulate_resize(size(px(320.), px(320.)));
    for (tab, density) in TABS
        .into_iter()
        .filter(|tab| *tab != DockerTab::Compose)
        .flat_map(|tab| [UiDensity::Standard, UiDensity::Compact].map(|density| (tab, density)))
    {
        let metrics = UiMetrics::new(density);
        fixture.update(cx, |fixture, cx| {
            fixture.tab = tab;
            fixture.metrics = metrics;
            fixture.scroll = UniformListScrollHandle::new();
            cx.notify();
        });
        draw(cx);
        fixture.update(cx, |fixture, cx| {
            assert!(fixture.scroll.is_scrollable());
            fixture
                .scroll
                .scroll_to_item_strict(99, ScrollStrategy::Top);
            cx.notify();
        });
        draw(cx);
        let last = row_bounds(cx, &fixture, 99).expect("last row reachable");
        assert_eq!(last.size.height, px(metrics.docker_row_height()));
        assert!(last.bottom() <= px(312.));
        assert!(row_bounds(cx, &fixture, 0).is_none());
    }
}

#[test]
fn docker_row_actions_keep_details_confirmations_and_compose_expansion_separate() {
    let mut cx = test_context();
    let _cleanup = TestAppCleanup::new(&cx);
    let events = Rc::default();
    let fixture = fixture(&mut cx, 2, Rc::clone(&events));
    let (_, ref mut cx) =
        cx.add_window_view(|window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
    cx.simulate_resize(size(px(320.), px(320.)));
    for tab in TABS {
        fixture.update(cx, |fixture, cx| {
            fixture.tab = tab;
            cx.notify();
        });
        draw(cx);
        let row = row_bounds(cx, &fixture, 0).unwrap();
        events.borrow_mut().clear();
        cx.simulate_click(
            point(row.right() - px(24.), row.center().y),
            Modifiers::none(),
        );
        let events = events.borrow();
        assert_eq!(
            events.len(),
            1,
            "action must not also trigger the row: {tab:?}"
        );
        assert!(match (&events[0], tab) {
            (RemoteMonitorAction::ToggleContainerMenu(id), DockerTab::Containers) => id == "c000",
            (RemoteMonitorAction::ConfirmDocker(confirm), DockerTab::Images) =>
                matches!(confirm.action, DockerConfirmAction::ImageRemove { .. }),
            (RemoteMonitorAction::ConfirmDocker(confirm), DockerTab::Volumes) =>
                matches!(confirm.action, DockerConfirmAction::VolumeRemove { .. }),
            (RemoteMonitorAction::ConfirmDocker(confirm), DockerTab::Networks) =>
                matches!(confirm.action, DockerConfirmAction::NetworkRemove { .. }),
            (RemoteMonitorAction::ToggleComposeMenu(_), DockerTab::Compose) => true,
            _ => false,
        });
    }
    for tab in [DockerTab::Containers, DockerTab::Compose] {
        fixture.update(cx, |fixture, cx| {
            fixture.tab = tab;
            cx.notify();
        });
        draw(cx);
        let row = row_bounds(cx, &fixture, 0).unwrap();
        events.borrow_mut().clear();
        cx.simulate_click(row.center(), Modifiers::none());
        assert!(events.borrow().iter().any(|event| match (event, tab) {
            (RemoteMonitorAction::ContainerDetails(id), DockerTab::Containers) => id == "c000",
            (RemoteMonitorAction::ToggleComposeProject(_, _), DockerTab::Compose) => true,
            _ => false,
        }));
    }
    let project_name = fixture.update(cx, |fixture, cx| {
        let project = &fixture.state.overview.as_ref().unwrap().compose_projects[0];
        let key = docker_compose_project_key(&project.name, None);
        fixture.state.compose_expanded = Arc::new([key.clone()].into_iter().collect());
        fixture.state.compose_services = Arc::new(HashMap::from([(
            key,
            vec![DockerComposeService {
                name: "web".into(),
                status: "running".into(),
                containers: Vec::new(),
            }],
        )]));
        cx.notify();
        project.name.clone()
    });
    draw(cx);
    let project = row_bounds(cx, &fixture, 0).unwrap();
    let service = bounds(cx, format!("docker-compose-service-{project_name}-web")).unwrap();
    assert_eq!(service.top(), project.bottom());
    assert_eq!(service.left(), project.left() + px(16.));
    assert_eq!(service.size.height, px(56.));
    events.borrow_mut().clear();
    cx.simulate_click(
        point(service.right() - px(24.), service.center().y),
        Modifiers::none(),
    );
    assert!(matches!(
        events.borrow().as_slice(),
        [RemoteMonitorAction::ToggleComposeMenu(_)]
    ));
}

#[test]
fn docker_floating_menus_receive_clicks_over_following_rows() {
    let mut cx = test_context();
    let _cleanup = TestAppCleanup::new(&cx);
    let events = Rc::default();
    let fixture = fixture(&mut cx, 3, Rc::clone(&events));
    let (_, ref mut cx) =
        cx.add_window_view(|window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
    cx.simulate_resize(size(px(320.), px(480.)));
    for (tab, selector) in [
        (DockerTab::Containers, "docker-container-action-menu"),
        (DockerTab::Compose, "docker-compose-project-action-menu"),
    ] {
        fixture.update(cx, |fixture, cx| {
            fixture.tab = tab;
            fixture.state.container_menu_id = Some("c000".into());
            let project = &fixture.state.overview.as_ref().unwrap().compose_projects[0];
            fixture.state.compose_menu_id = Some(format!(
                "compose-project:{}",
                docker_compose_project_key(&project.name, None)
            ));
            cx.notify();
        });
        draw(cx);
        let menu = cx
            .debug_bounds(selector)
            .expect("menu floats over the list");
        let next = row_bounds(cx, &fixture, 1).unwrap();
        let position = point(menu.center().x, menu.top() + px(18.));
        assert!(
            next.contains(&position),
            "menu action overlaps the following row"
        );
        events.borrow_mut().clear();
        cx.simulate_click(position, Modifiers::none());
        let events = events.borrow();
        assert_eq!(
            events.len(),
            2,
            "only menu dismissal and its action are dispatched"
        );
        assert!(match (&events[1], tab) {
            (RemoteMonitorAction::ContainerLogs(id), DockerTab::Containers) => id == "c000",
            (RemoteMonitorAction::ComposeAction(_, _, action), DockerTab::Compose) =>
                *action == "up",
            _ => false,
        });
    }
}
