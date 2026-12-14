use nyaterm_core::models::settings::{
    AppSettingsSummary, TERMINAL_LETTER_SPACING_TENTHS, TERMINAL_LINE_HEIGHT_PERCENT,
};
use nyaterm_ui::NyaNumberInputOptions;

#[derive(Clone, Copy)]
pub(in crate::features) enum TerminalSpacing {
    LineHeight,
    LetterSpacing,
}

impl TerminalSpacing {
    pub const ALL: [Self; 2] = [Self::LineHeight, Self::LetterSpacing];

    pub fn input_id(self) -> &'static str {
        match self {
            Self::LineHeight => "appearance.number.terminal-line-height",
            Self::LetterSpacing => "appearance.number.terminal-letter-spacing",
        }
    }

    pub fn value(self, settings: &AppSettingsSummary) -> f64 {
        match self {
            Self::LineHeight => f64::from(settings.terminal_line_height_percent) / 100.,
            Self::LetterSpacing => f64::from(settings.terminal_letter_spacing_tenths) / 10.,
        }
    }

    pub fn default_value(self) -> f64 {
        match self {
            Self::LineHeight => 1.,
            Self::LetterSpacing => 0.,
        }
    }

    pub fn options(self) -> NyaNumberInputOptions {
        match self {
            Self::LineHeight => NyaNumberInputOptions::default()
                .range(
                    f64::from(*TERMINAL_LINE_HEIGHT_PERCENT.start()) / 100.,
                    f64::from(*TERMINAL_LINE_HEIGHT_PERCENT.end()) / 100.,
                )
                .step(0.05)
                .decimal_places(2),
            Self::LetterSpacing => NyaNumberInputOptions::default()
                .range(
                    f64::from(*TERMINAL_LETTER_SPACING_TENTHS.start()) / 10.,
                    f64::from(*TERMINAL_LETTER_SPACING_TENTHS.end()) / 10.,
                )
                .step(0.5)
                .decimal_places(1),
        }
    }
}
