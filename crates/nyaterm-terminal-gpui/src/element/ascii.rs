//! Reuse GPUI's grid positions for printable ASCII and numeric updates in CJK logs.
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hasher};
use std::sync::{Arc, Weak};

use gpui::{
    FontId, GlyphId, Hsla, LineLayout, Pixels, ShapedGlyphs, ShapedLine, ShapedRun, SharedString,
    TextRun, WindowTextSystem, px,
};

use smallvec::SmallVec;

const FIRST: u8 = b' ';
const LAST: u8 = b'~';
const COUNT: usize = (LAST - FIRST + 1) as usize;
const MAX_COLUMNS: usize = 512;
const MAX_TEMPLATES: usize = 512;
const MAX_RUNS: usize = 32;
const MAX_FONTS: usize = 4; // Regular, bold, italic and bold italic.
type GlyphTable = [GlyphId; COUNT];
type RunKey = SmallVec<[(usize, FontId, Hsla); 4]>;

#[derive(Debug)]
pub(super) struct AsciiLayoutCache {
    style: u64,
    fonts: HashMap<FontId, Option<GlyphTable>>,
    blank_spaces: SmallVec<[(FontId, GlyphId); MAX_FONTS]>,
    // A template never extends the lifetime of a row evicted by the layout cache.
    // Keep changing CJK output from evicting the ASCII templates.
    templates: HashMap<(RunKey, u64), Weak<ShapedLine>>,
    numeric: HashMap<(RunKey, u64), Weak<ShapedLine>>,
}

impl AsciiLayoutCache {
    pub(super) fn shape(
        cache: &mut Option<Box<Self>>,
        system: &WindowTextSystem,
        style: u64,
        text: SharedString,
        runs: &[TextRun],
        size: Pixels,
        cell_width: Pixels,
    ) -> Arc<ShapedLine> {
        let shape = |text| Arc::new(system.shape_line(text, size, runs, Some(cell_width)));
        if !(2..=MAX_COLUMNS).contains(&text.len()) {
            return shape(text);
        }
        let numeric = if text.bytes().all(|b| (FIRST..=LAST).contains(&b)) {
            None
        } else if let Some(key) = numeric_pattern(&text) {
            Some(key)
        } else {
            return shape(text);
        };
        let Some(key) = run_key(runs, text.len(), |run| system.resolve_font(&run.font)) else {
            return shape(text);
        };
        if cache.as_ref().is_none_or(|c| c.style != style) {
            *cache = Some(Box::new(Self {
                style,
                fonts: HashMap::new(),
                blank_spaces: SmallVec::new(),
                templates: HashMap::new(),
                numeric: HashMap::new(),
            }));
        }
        let cache = cache.as_mut().unwrap();
        for (run, &(_, font, _)) in runs.iter().zip(&key) {
            if cache.fonts.len() >= MAX_FONTS && !cache.fonts.contains_key(&font) {
                return shape(text);
            }
            let table = cache.fonts.entry(font).or_insert_with(|| {
                let sample = (FIRST..=LAST)
                    .chain((FIRST..=LAST).rev())
                    .map(char::from)
                    .collect::<String>();
                let mut sample_run = run.clone();
                sample_run.len = sample.len();
                // Probe without forced width so proportional fonts cannot pass as monospaced.
                let probe = system.shape_line(sample.into(), size, &[sample_run], None);
                // A fallback elsewhere in the sample may disqualify the
                // template. The leading space can still be verified on its own.
                if let Some(first) = probe.runs.first()
                    && first.font_id == font
                    && let Some(space) = first.glyphs.first()
                    && space.index == 0
                    && !space.is_emoji
                    && space.id != GlyphId(0)
                    && system
                        .typographic_bounds(font, size, ' ')
                        .is_ok_and(|bounds| {
                            bounds.size.width == px(0.) && bounds.size.height == px(0.)
                        })
                {
                    cache.blank_spaces.push((font, space.id));
                }
                ascii_glyphs(&probe, font)
            });
            if table.is_none() {
                let line = system.shape_line(text, size, runs, Some(cell_width));
                if numeric.is_none()
                    && !cache.blank_spaces.is_empty()
                    && line.text.as_bytes().contains(&b' ')
                {
                    return Arc::new(replace_glyphs(
                        &line,
                        line.text.clone(),
                        &HashMap::new(),
                        &cache.blank_spaces,
                    ));
                }
                return Arc::new(line);
            }
        }
        let templates = if numeric.is_some() {
            &mut cache.numeric
        } else {
            &mut cache.templates
        };
        let key = (key, numeric.unwrap_or_default());
        if let Some(slot) = templates.get_mut(&key)
            && let Some(template) = slot.upgrade()
            && (numeric.is_none() || same_numeric_pattern(&template.text, &text))
        {
            // Sparse paint layouts must never become templates: a following
            // row may put a visible character where this one has a space.
            let skip = if numeric.is_none() {
                cache.blank_spaces.as_slice()
            } else {
                &[]
            };
            let line = Arc::new(replace_glyphs(&template, text, &cache.fonts, skip));
            if skip.is_empty() {
                *slot = Arc::downgrade(&line);
            }
            return line;
        }
        let line = shape(text);
        if matches_template(&line, &key.0, &cache.fonts) {
            if templates.len() >= MAX_TEMPLATES {
                templates.clear();
            }
            templates.insert(key, Arc::downgrade(&line));
        }
        line
    }
}

// Use a digest to find candidates without retaining terminal text. Check the
// actual bytes on every hit. Complex scripts and attached marks stay with GPUI.
fn numeric_pattern(text: &str) -> Option<u64> {
    if !text.bytes().any(|b| b.is_ascii_digit())
        || !text.chars().all(|ch| {
            matches!(ch, ' '..='~' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}'
            | '，' | '。' | '：' | '；' | '！' | '？' | '、' | '（' | '）' | '【' | '】')
        })
    {
        return None;
    }
    let mut hasher = DefaultHasher::new();
    for b in text.bytes() {
        hasher.write_u8(if b.is_ascii_digit() { b'0' } else { b });
    }
    Some(hasher.finish())
}

fn same_numeric_pattern(old: &str, new: &str) -> bool {
    old.len() == new.len()
        && old
            .bytes()
            .zip(new.bytes())
            .all(|(a, b)| a == b || (a.is_ascii_digit() && b.is_ascii_digit()))
}

// GPUI stores decoration runs inside ShapedLine. Match every boundary and
// colour, even when the shaper merged adjacent runs using the same font.
fn run_key(
    runs: &[TextRun],
    len: usize,
    mut resolve: impl FnMut(&TextRun) -> FontId,
) -> Option<RunKey> {
    if runs.is_empty() || runs.len() > MAX_RUNS {
        return None;
    }
    let mut key = RunKey::new();
    let mut end = 0usize;
    for run in runs {
        if run.len == 0
            || run.background_color.is_some()
            || run.underline.is_some()
            || run.strikethrough.is_some()
        {
            return None;
        }
        end = end.checked_add(run.len)?;
        key.push((end, resolve(run), run.color));
    }
    (end == len).then_some(key)
}

fn matches_template(
    line: &ShapedLine,
    key: &RunKey,
    fonts: &HashMap<FontId, Option<GlyphTable>>,
) -> bool {
    let numeric = !line.text.is_ascii();
    let mut chars = line.text.char_indices();
    let mut spans = key.iter().peekable();
    for run in &line.runs {
        let ids = fonts.get(&run.font_id).and_then(Option::as_ref);
        for glyph in run.glyphs.iter() {
            let Some((index, ch)) = chars.next() else {
                return false;
            };
            if glyph.index != index || glyph.is_emoji {
                return false;
            }
            // A fallback font can paint the fixed CJK characters. Only the
            // mutable digits must belong to a validated, fixed-width font.
            if numeric && !ch.is_ascii_digit() {
                continue;
            }
            while spans.peek().is_some_and(|span| span.0 <= index) {
                spans.next();
            }
            let Some(ids) = ids else {
                return false;
            };
            if spans.peek().is_none_or(|span| span.1 != run.font_id)
                || glyph.position.y != px(0.)
                || glyph.id != ids[(ch as u8 - FIRST) as usize]
            {
                return false;
            }
        }
    }
    chars.next().is_none()
}

fn ascii_glyphs(probe: &ShapedLine, font: FontId) -> Option<[GlyphId; COUNT]> {
    let [run] = probe.runs.as_slice() else {
        return None;
    };
    if run.font_id != font || run.glyphs.len() != COUNT * 2 {
        return None;
    }
    let advance = probe.width() / (COUNT * 2) as f32;
    if !f32::from(advance).is_finite() || advance <= px(0.) {
        return None;
    }
    let mut ids = [GlyphId(0); COUNT];
    for (i, glyph) in run.glyphs.iter().enumerate() {
        if glyph.index != i
            || glyph.is_emoji
            || glyph.id == GlyphId(0)
            || glyph.position.y != px(0.)
            || (glyph.position.x - advance * i as f32).abs() > px(0.01)
        {
            return None;
        }
        if i < COUNT {
            ids[i] = glyph.id;
        } else if ids[COUNT * 2 - 1 - i] != glyph.id {
            return None;
        }
    }
    Some(ids)
}

fn replace_glyphs(
    template: &ShapedLine,
    text: SharedString,
    fonts: &HashMap<FontId, Option<GlyphTable>>,
    blank_spaces: &[(FontId, GlyphId)],
) -> ShapedLine {
    let runs = template
        .runs
        .iter()
        .map(|run| {
            let ids = fonts.get(&run.font_id).and_then(Option::as_ref);
            let space = blank_spaces
                .iter()
                .find(|(font, _)| *font == run.font_id)
                .map(|(_, glyph)| *glyph);
            if ids.is_none() && space.is_none() {
                return run.clone();
            }
            // Keep the GPUI layout immutable, including when multiple widgets
            // share it. Absolute positions and decoration byte offsets survive
            // the omission of verified empty glyphs.
            let mut glyphs = ShapedGlyphs::with_capacity(run.glyphs.len());
            for g in &run.glyphs {
                let mut glyph = g.clone();
                if let Some(ids) = ids
                    && text.as_bytes()[g.index] != template.text.as_bytes()[g.index]
                {
                    glyph.id = ids[(text.as_bytes()[g.index] - FIRST) as usize];
                }
                if Some(glyph.id) == space
                    && !g.is_emoji
                    && text.as_bytes().get(g.index) == Some(&b' ')
                {
                    continue;
                }
                glyphs.push(glyph);
            }
            ShapedRun {
                font_id: run.font_id,
                glyphs,
            }
        })
        .collect();
    // Preserve GPUI's fractional forced positions, metrics and decoration run.
    // Replace the shared layout without mutating the original cached row.
    let mut line = template.clone();
    line.text = text;
    *line = Arc::new(LineLayout {
        font_size: template.font_size,
        width: template.width(),
        ascent: template.ascent,
        descent: template.descent,
        runs,
        len: template.len(),
    });
    line
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use gpui::{FontId, GlyphId, LineLayout, ShapedGlyph, ShapedLine, ShapedRun, point, px};

    use super::{COUNT, FIRST, LAST, ascii_glyphs, matches_template, replace_glyphs, run_key};
    use super::{numeric_pattern, same_numeric_pattern};
    use gpui::{TextRun, rgb};

    #[test]
    fn numeric_templates_require_identical_non_digit_bytes_and_digit_positions() {
        let old = "传输：文件 012，耗时 33ms";
        let new = "传输：文件 987，耗时 01ms";
        assert!(numeric_pattern(old).is_some());
        assert_eq!(numeric_pattern(old), numeric_pattern(new));
        assert!(same_numeric_pattern(old, new));
        for changed in [
            "传输：目录 987，耗时 01ms",
            "传输：文件 98，耗时 01ms",
            "传输：文件 98a，耗时 01ms",
            "传输：文件 987，耗时 01us",
        ] {
            assert!(!same_numeric_pattern(old, changed));
        }
        for complex in [
            "状态正常",
            "进度1👩‍💻",
            "进度2e\u{301}",
            "字\u{fe0f}3",
            "进度4\u{200d}",
            "5العربية",
        ] {
            assert_eq!(numeric_pattern(complex), None);
        }
    }

    #[test]
    fn numeric_updates_preserve_fallback_runs_and_multibyte_offsets() {
        let mut template = ShapedLine::default();
        template.text = "中 1".into();
        *template = Arc::new(LineLayout {
            len: 5,
            runs: [
                (FontId(9), vec![(0, 400)]),
                (FontId(1), vec![(3, 32), (4, 49)]),
            ]
            .into_iter()
            .map(|(font_id, data)| ShapedRun {
                font_id,
                glyphs: data
                    .into_iter()
                    .map(|(index, id)| ShapedGlyph {
                        id: GlyphId(id),
                        index,
                        position: point(px(index as f32 * 7.5), px(0.)),
                        is_emoji: false,
                    })
                    .collect(),
            })
            .collect(),
            ..Default::default()
        });
        let ids = ascii_glyphs(&probe(|_| {}), FontId(1)).unwrap();
        let fonts = [(FontId(1), Some(ids))].into();
        let mut key = super::RunKey::from_slice(&[(5, FontId(1), rgb(0xffffff).into())]);
        assert!(matches_template(&template, &key, &fonts));
        let replaced = replace_glyphs(&template, "中 8".into(), &fonts, &[]);
        assert_eq!(replaced.runs[0].font_id, FontId(9));
        assert_eq!(replaced.runs[0].glyphs[0].id, GlyphId(400));
        assert_eq!(replaced.runs[1].glyphs[1].id, GlyphId(56));
        assert_eq!(replaced.runs[1].glyphs[1].index, 4);
        assert_eq!(template.runs[1].glyphs[1].id, GlyphId(49));
        key[0].1 = FontId(9);
        assert!(!matches_template(&template, &key, &fonts));
    }

    #[test]
    fn same_length_rows_require_identical_colors_fonts_and_run_boundaries() {
        let runs = [
            TextRun {
                len: 2,
                color: rgb(0xff0000).into(),
                ..Default::default()
            },
            TextRun {
                len: 2,
                color: rgb(0x0000ff).into(),
                ..Default::default()
            },
        ];
        let key = |runs: &[TextRun]| run_key(runs, 4, |_| FontId(1)).unwrap();
        let original = key(&runs);
        let mut changed = runs.clone();
        changed[1].color = rgb(0x008800).into();
        assert_ne!(original, key(&changed));
        changed = runs.clone();
        changed[0].len = 1;
        changed[1].len = 3;
        assert_ne!(original, key(&changed));
        assert_ne!(original, run_key(&runs, 4, |_| FontId(2)).unwrap());
        assert!(run_key(&runs, 5, |_| FontId(1)).is_none());
        changed[0].background_color = Some(rgb(0x000000).into());
        assert!(run_key(&changed, 4, |_| FontId(1)).is_none());
    }

    #[test]
    fn mixed_font_rows_use_the_glyph_table_for_each_run() {
        let mut line = ShapedLine::default();
        line.text = "abcd".into();
        *line = Arc::new(LineLayout {
            len: 4,
            runs: [0usize, 2]
                .into_iter()
                .map(|start| ShapedRun {
                    font_id: FontId(start),
                    glyphs: (start..start + 2)
                        .map(|index| ShapedGlyph {
                            id: GlyphId(start as u32 + 1),
                            index,
                            position: point(px(8.0 * index as f32), px(0.)),
                            is_emoji: false,
                        })
                        .collect(),
                })
                .collect(),
            ..Default::default()
        });
        let mut first = [GlyphId(1); COUNT];
        let mut second = [GlyphId(3); COUNT];
        first[0] = GlyphId(10);
        second[0] = GlyphId(11);
        let fonts = [(FontId(0), Some(first)), (FontId(2), Some(second))].into();
        let mut key = super::RunKey::from_slice(&[
            (2, FontId(0), rgb(0xffffff).into()),
            (4, FontId(2), rgb(0xff0000).into()),
        ]);
        assert!(matches_template(&line, &key, &fonts));
        let replaced = replace_glyphs(&line, "    ".into(), &fonts, &[]);
        assert_eq!(replaced.runs[0].glyphs[0].id, GlyphId(10));
        assert_eq!(replaced.runs[1].glyphs[0].id, GlyphId(11));
        assert_eq!(replaced.runs[1].glyphs[0].index, 2);
        let filtered = replace_glyphs(
            &replaced,
            replaced.text.clone(),
            &Default::default(),
            &[(FontId(0), GlyphId(10)), (FontId(2), GlyphId(12))],
        );
        assert!(filtered.runs[0].glyphs.is_empty());
        assert_eq!(filtered.runs[1].glyphs.len(), 2);
        assert_eq!(replaced.runs[0].glyphs.len(), 2);
        // Only the first font has a verified zero-ink space. The second
        // retains its space and a following row may fill the skipped column.
        let sparse = replace_glyphs(&line, " a  ".into(), &fonts, &[(FontId(0), GlyphId(10))]);
        assert_eq!(sparse.runs[0].glyphs.len(), 1);
        assert_eq!(sparse.runs[0].glyphs[0].index, 1);
        assert_eq!(
            sparse.runs[0].glyphs[0].position,
            line.runs[0].glyphs[1].position
        );
        assert_eq!(sparse.runs[1].glyphs.len(), 2);
        assert_eq!(sparse.width(), line.width());
        let filled = replace_glyphs(&line, "ab  ".into(), &fonts, &[(FontId(0), GlyphId(10))]);
        assert_eq!(filled.runs[0].glyphs.len(), 2);
        key[0].0 = 3;
        assert!(!matches_template(&line, &key, &fonts));
    }

    fn probe(edit: impl FnOnce(&mut Vec<ShapedGlyph>)) -> ShapedLine {
        let mut glyphs = (FIRST..=LAST)
            .chain((FIRST..=LAST).rev())
            .enumerate()
            .map(|(index, b)| ShapedGlyph {
                id: GlyphId(b.into()),
                index,
                position: point(px(7.25 * index as f32), px(0.)),
                is_emoji: false,
            })
            .collect::<Vec<_>>();
        edit(&mut glyphs);
        let mut line = ShapedLine::default();
        *line = Arc::new(LineLayout {
            width: px((COUNT * 2) as f32 * 7.25),
            len: COUNT * 2,
            runs: vec![ShapedRun {
                font_id: FontId(1),
                glyphs: glyphs.into_iter().collect(),
            }],
            ..Default::default()
        });
        line
    }

    #[test]
    fn rejects_proportional_fallback_and_context_dependent_glyphs() {
        let font = FontId(1);
        assert!(ascii_glyphs(&probe(|_| {}), FontId(2)).is_none());
        assert!(ascii_glyphs(&probe(|g| g[7].position.x += px(0.5)), font).is_none());
        assert!(ascii_glyphs(&probe(|g| g[7].id = GlyphId(100)), font).is_none());
        assert!(ascii_glyphs(&probe(|g| g[7].index = 6), font).is_none());
        assert!(ascii_glyphs(&probe(|g| g[7].is_emoji = true), font).is_none());
        assert!(
            ascii_glyphs(
                &probe(|g| {
                    g.remove(7);
                }),
                font
            )
            .is_none()
        );
    }

    #[test]
    fn reused_layout_changes_only_text_and_glyph_ids() {
        let mut template = probe(|_| {});
        template.text = (FIRST..=LAST)
            .chain((FIRST..=LAST).rev())
            .map(char::from)
            .collect::<String>()
            .into();
        let ids = ascii_glyphs(&template, FontId(1)).unwrap();
        let text = "~ ".repeat(COUNT);
        let line = replace_glyphs(
            &template,
            text.clone().into(),
            &[(FontId(1), Some(ids))].into(),
            &[],
        );
        assert_eq!(line.text.as_str(), text);
        assert_eq!(line.width(), template.width());
        assert_eq!(line.runs[0].glyphs.len(), text.len());
        assert_eq!(template.runs[0].glyphs[0].id, GlyphId(FIRST.into()));
        for (i, glyph) in line.runs[0].glyphs.iter().enumerate() {
            assert_eq!(glyph.id, GlyphId(text.as_bytes()[i].into()));
            assert_eq!(glyph.position, template.runs[0].glyphs[i].position);
            assert_eq!(glyph.index, i);
        }
    }
}
