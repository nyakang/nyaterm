use crate::semantic::{
    KeywordPaintRange, SemanticMatch, coalesce_painted_ranges, overlay_keyword_layers,
};

fn span(start: usize, end: usize, color: u32, background: Option<u32>) -> SemanticMatch {
    SemanticMatch {
        start,
        end,
        color,
        priority: 0,
        background,
        user: false,
        permissions: false,
    }
}

fn assert_matches_reference(layers: [Vec<SemanticMatch>; 3], len: usize) {
    // Independently paint each byte from low to high priority, without any
    // interval splitting or cursor logic shared with the production sweep.
    let mut expected = vec![None; len];
    for layer in layers.iter().rev() {
        for found in layer {
            expected[found.start..found.end].fill(Some((found.color, found.background)));
        }
    }
    let result = overlay_keyword_layers(layers);
    assert!(result.windows(2).all(|pair| pair[0].end <= pair[1].start));
    let mut actual = vec![None; len];
    for found in result {
        assert!(found.start < found.end);
        actual[found.start..found.end].fill(Some((found.color, found.background)));
    }
    assert_eq!(actual, expected);
}

fn mask_layer(mask: usize, color: u32, background: Option<u32>) -> Vec<SemanticMatch> {
    let mut out: Vec<SemanticMatch> = Vec::new();
    for index in 0..4 {
        if mask & (1 << index) == 0 {
            continue;
        }
        if let Some(last) = out.last_mut()
            && last.end == index
        {
            last.end += 1;
        } else {
            out.push(span(index, index + 1, color, background));
        }
    }
    out
}

#[test]
fn all_short_layer_coverages_match_byte_painting() {
    for session in 0..16 {
        for global in 0..16 {
            for system in 0..16 {
                assert_matches_reference(
                    [
                        mask_layer(session, 1, None),
                        mask_layer(global, 2, Some(3)),
                        mask_layer(system, 4, None),
                    ],
                    4,
                );
            }
        }
    }
}

#[test]
fn mixed_styles_and_gaps_match_byte_painting() {
    let mut seed = 1415u64;
    for _ in 0..512 {
        let layers = std::array::from_fn(|_| {
            let mut out = Vec::new();
            let mut cursor = 0;
            while cursor < 128 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let bits = seed >> 32;
                let end = (cursor + 1 + (bits as usize % 17)).min(128);
                if bits & 1 != 0 {
                    out.push(span(
                        cursor,
                        end,
                        ((bits >> 1) % 3) as u32,
                        (bits & 8 != 0).then_some(((bits >> 4) % 3) as u32),
                    ));
                }
                cursor = end;
            }
            out
        });
        assert_matches_reference(layers, 128);
    }
}

#[test]
fn transparent_higher_layer_replaces_lower_background_and_coalesces() {
    let result = overlay_keyword_layers([
        vec![span(0, 8, 1, None)],
        vec![span(1, 3, 2, Some(3)), span(5, 7, 2, Some(3))],
        vec![span(0, 10, 4, Some(5))],
    ]);
    let painted = coalesce_painted_ranges(result.into_iter().map(|s| KeywordPaintRange {
        start: s.start,
        end: s.end,
        color: s.color,
        background: s.background,
        user: s.user,
    }));
    assert_eq!(
        painted
            .into_iter()
            .map(|range| (range.start, range.end, range.color, range.background))
            .collect::<Vec<_>>(),
        vec![(0, 8, 1, None), (8, 10, 4, Some(5))]
    );
}

#[test]
fn dense_disjoint_layers_preserve_every_mark() {
    let count = 16_384;
    let result = overlay_keyword_layers([
        (0..count)
            .map(|i| span(i * 5, i * 5 + 1, 1, None))
            .collect(),
        Vec::new(),
        (0..count)
            .map(|i| span(i * 5 + 2, i * 5 + 4, 2, None))
            .collect(),
    ]);
    assert_eq!(result.len(), count * 2);
    for (index, pair) in result.as_chunks::<2>().0.iter().enumerate() {
        assert_eq!(
            (pair[0].start, pair[0].end, pair[0].color),
            (index * 5, index * 5 + 1, 1)
        );
        assert_eq!(
            (pair[1].start, pair[1].end, pair[1].color),
            (index * 5 + 2, index * 5 + 4, 2)
        );
    }
}
