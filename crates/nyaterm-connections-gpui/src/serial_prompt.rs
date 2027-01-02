//! Controls are owned by the panel for one pending serial connection.
use gpui::{AnyElement, IntoElement, ParentElement, Styled, div, prelude::FluentBuilder, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::ThemePalette;
use nyaterm_ui::visual::radius;

pub struct Controls {
    pub device: Option<AnyElement>,
    pub manual: Option<AnyElement>,
    pub baud: Option<AnyElement>,
}

pub struct Presentation {
    pub connection_name: String,
    pub loading: bool,
    pub load_error: Option<String>,
    pub reconnect_error: Option<String>,
    pub error: Option<&'static str>,
    pub height: f32,
}

pub fn render(palette: ThemePalette, model: Presentation, controls: Controls) -> AnyElement {
    let Presentation {
        connection_name,
        loading,
        load_error,
        reconnect_error,
        error: error_key,
        height,
    } = model;
    let mut content = div().min_w_0().flex().flex_col().gap_3().child(
        div()
            .text_xs()
            .text_color(rgb(palette.text_muted))
            .line_height(gpui::rems(1.0))
            .child(t!(
                "serialPrompt.description",
                name = connection_name.as_str()
            )),
    );

    if controls.device.is_some() || controls.manual.is_some() {
        let mut group = div().flex().flex_col().gap_1().child(
            div()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child(t!("dialog.serialPort")),
        );
        if let Some(device) = controls.device {
            group = group.child(device);
        } else {
            group = group.child(
                div()
                    .h(px(height))
                    .w_full()
                    .rounded(radius::SMALL)
                    .border_1()
                    .border_color(rgb(palette.border))
                    .px_2()
                    .flex()
                    .items_center()
                    .text_xs()
                    .text_color(rgb(palette.text_dimmed))
                    .child(if loading {
                        t!("dialog.loadingSerialPorts").to_string()
                    } else if load_error.is_some() {
                        t!("dialog.serialPortsLoadFailed").to_string()
                    } else {
                        t!("dialog.noSerialPortsFound").to_string()
                    }),
            );
        }
        if let Some(manual) = controls.manual {
            group = group
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_dimmed))
                        .child(t!("serialPrompt.manualPortHint")),
                )
                .child(manual);
        }
        content = content.child(group);
    }

    if let Some(baud) = controls.baud {
        content = content.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("dialog.baudRate")),
                )
                .child(baud),
        );
    }
    content
        .when_some(load_error, |this, error| {
            this.child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.danger))
                    .child(format!("{}: {error}", t!("dialog.serialPortsLoadFailed"))),
            )
        })
        .when_some(reconnect_error, |this, error| {
            this.child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.danger))
                    .child(error),
            )
        })
        .when_some(error_key, |this, key| {
            this.child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.danger))
                    .child(t!(key)),
            )
        })
        .into_any_element()
}
