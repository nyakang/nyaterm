//! Selection and confirmation views receive counts only, never credential values.
use gpui::{
    AnyElement, App, Entity, FontWeight, IntoElement, Window, div,
    prelude::{FluentBuilder, ParentElement, Styled},
    px, rgb,
};
use nyaterm_core::session_export::{SessionExportOptions, protocol_name};
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaButton, NyaButtonVariant, NyaCheckbox, NyaInput, NyaInputState, NyaSelect, NyaSelectState,
    ThemePalette,
};
use std::rc::Rc;

#[derive(Clone, Copy)]
pub enum ExportAction {
    Recursive,
    Protocol(&'static str),
    All,
    Invert,
    Details,
    Notes,
    Passwords,
    Keys,
    Passphrases,
    Accept,
    Back,
}

pub type Handler = Rc<dyn Fn(ExportAction, &mut Window, &mut App)>;

pub struct ExportForm<'a> {
    pub scope: &'a Entity<NyaSelectState>,
    pub group: bool,
    pub recursive: bool,
    pub protocols: Vec<(&'static str, usize, bool)>,
    pub options: SessionExportOptions,
    pub count: usize,
    pub sheets: usize,
    pub confirm: Option<[usize; 3]>,
    pub accepted: bool,
    pub password: &'a Entity<NyaInputState>,
    pub error: Option<&'static str>,
    pub busy: bool,
}

impl ExportForm<'_> {
    pub fn render(self, palette: ThemePalette, handler: Handler) -> AnyElement {
        use ExportAction as A;
        let check = |id: String, label: String, checked: bool, action: A| {
            let handler = handler.clone();
            NyaCheckbox::new(id)
                .checked(checked)
                .label(label)
                .disabled(self.busy)
                .on_click(move |_, window, cx| handler(action, window, cx))
        };
        let button = |id: &'static str, label: String, action: A| {
            let handler = handler.clone();
            NyaButton::new(id, label)
                .variant(NyaButtonVariant::Ghost)
                .small()
                .disabled(self.busy)
                .on_click(move |_, window, cx| handler(action, window, cx))
        };
        let header = |text: String| div().font_weight(FontWeight::SEMIBOLD).child(text);
        let row = || div().flex().items_center().flex_wrap().gap_3();
        let options = self.options;
        let secrets = options.secrets;
        let mut form = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .text_sm()
            .text_color(rgb(palette.text));
        if let Some(counts) = self.confirm {
            let mut list = div().flex().flex_col().gap_1();
            for (included, key, n) in [
                (secrets.passwords, "excel.passwords", counts[0]),
                (secrets.keys, "excel.keys", counts[1]),
                (secrets.passphrases, "excel.passphrases", counts[2]),
            ] {
                if included {
                    list = list.child(format!("{}  ·  {n}", t!(key)));
                }
            }
            form = form
                .child(
                    row()
                        .justify_between()
                        .child(header(t!("excel.confirm").into_owned()))
                        .child(button("excel-back", t!("excel.back").into_owned(), A::Back)),
                )
                .child(list)
                .child(
                    div()
                        .text_color(rgb(palette.danger))
                        .child(t!("excel.warning")),
                )
                .child(header(t!("excel.master").into_owned()))
                .child(
                    div()
                        .w_full()
                        .h(px(34.))
                        .child(NyaInput::new(self.password)),
                )
                .child(check(
                    "excel-accept".into(),
                    t!("excel.accept").into_owned(),
                    self.accepted,
                    A::Accept,
                ));
        } else {
            let mut protocols = row();
            for (id, count, enabled) in self.protocols {
                protocols = protocols.child(div().w(px(148.)).child(check(
                    format!("excel-{id}"),
                    format!("{} ({count})", protocol_name(id)),
                    enabled,
                    A::Protocol(id),
                )));
            }
            form = form
                .child(header(t!("excel.scope").into_owned()))
                .child(div().w_full().h(px(34.)).child(NyaSelect::new(self.scope)))
                .when(self.group, |view| {
                    view.child(check(
                        "excel-recursive".into(),
                        t!("excel.recursive").into_owned(),
                        self.recursive,
                        A::Recursive,
                    ))
                })
                .child(
                    row()
                        .child(header(t!("excel.protocol").into_owned()))
                        .child(button(
                            "excel-all",
                            t!("excel.selectAll").into_owned(),
                            A::All,
                        ))
                        .child(button(
                            "excel-invert",
                            t!("excel.invert").into_owned(),
                            A::Invert,
                        )),
                )
                .child(protocols)
                .child(header(t!("excel.content").into_owned()))
                .child(
                    row()
                        .child(
                            NyaCheckbox::new("excel-base")
                                .label(t!("excel.base"))
                                .checked(true)
                                .disabled(true),
                        )
                        .child(check(
                            "excel-details".into(),
                            t!("excel.details").into_owned(),
                            options.details,
                            A::Details,
                        ))
                        .child(check(
                            "excel-notes".into(),
                            t!("excel.includeNotes").into_owned(),
                            options.notes,
                            A::Notes,
                        )),
                )
                .child(header(t!("excel.credentials").into_owned()))
                .child(
                    row()
                        .child(check(
                            "excel-passwords".into(),
                            t!("excel.passwords").into_owned(),
                            secrets.passwords,
                            A::Passwords,
                        ))
                        .child(check(
                            "excel-keys".into(),
                            t!("excel.keys").into_owned(),
                            secrets.keys,
                            A::Keys,
                        ))
                        .child(check(
                            "excel-passphrases".into(),
                            t!("excel.passphrases").into_owned(),
                            secrets.passphrases,
                            A::Passphrases,
                        )),
                )
                .child(
                    div()
                        .text_color(rgb(if secrets.any() {
                            palette.danger
                        } else {
                            palette.text_muted
                        }))
                        .child(if secrets.any() {
                            t!("excel.warning")
                        } else {
                            t!("excel.notice")
                        }),
                );
        }
        form.child(
            div()
                .border_t_1()
                .border_color(rgb(palette.border))
                .pt_2()
                .child(t!(
                    "excel.summary",
                    count = self.count,
                    sheets = self.sheets
                )),
        )
        .when_some(self.error, |view, error| {
            view.child(div().text_color(rgb(palette.danger)).child(t!(error)))
        })
        .into_any_element()
    }
}
