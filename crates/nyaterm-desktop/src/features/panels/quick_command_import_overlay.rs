use gpui::{Context, IntoElement};

use crate::features::NyaTermApp;
use crate::models::QuickCommandImportPathPromptKind;
use nyaterm_commands_gpui::dialogs::{ImportSource, import_dialog};

impl NyaTermApp {
    pub(in crate::features) fn quick_command_import_dialog_content(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let docs_url = if self
            .settings
            .summary()
            .language
            .to_ascii_lowercase()
            .starts_with("zh")
        {
            "https://nyaterm.app/docs/guide/quick-commands#%E5%AF%BC%E5%85%A5%E5%BF%AB%E6%8D%B7%E5%91%BD%E4%BB%A4"
        } else {
            "https://nyaterm.app/docs/guide/quick-commands#import-quick-commands"
        };

        let app = cx.weak_entity();
        import_dialog(
            palette,
            std::rc::Rc::new(move |source, window, cx| {
                let kind = match source {
                    ImportSource::WindTermQuickbar => {
                        QuickCommandImportPathPromptKind::WindTermQuickbar
                    }
                    ImportSource::XshellXts => QuickCommandImportPathPromptKind::XshellXts,
                    ImportSource::NyatermJson => QuickCommandImportPathPromptKind::NyatermJson,
                };
                app.update(cx, |app, cx| {
                    app.select_quick_command_import_source(kind, window, cx)
                })
                .ok();
            }),
            cx.listener(move |this, _, _, cx| this.open_external_url_for_ui(docs_url, cx)),
        )
    }
}
