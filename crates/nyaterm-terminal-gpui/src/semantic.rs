//! Bounded logical-line semantics. This is deliberately not a shell grammar or document lexer.

use std::collections::{HashMap, HashSet};
use std::net::Ipv6Addr;
use std::ops::Range;

use aho_corasick::{AhoCorasick, AhoCorasickBuilder, MatchKind};
use nyaterm_core::keyword_highlight_presets::{
    BuiltinKeywordMatcher, KeywordHighlightScope, ResolvedKeywordHighlightRule,
    builtin_keyword_matcher, builtin_keyword_rule_ansi,
};
use nyaterm_terminal::terminal_is_zero_width_mark;

use crate::semantic_roles::{self, LineRole};

use crate::keywords::{TerminalKeywordHighlightConfig, is_whole_word_match, parse_hex_rgb};

#[derive(Default)]
pub(super) struct SemanticContext {
    pub input: Vec<Range<usize>>,
    pub prompt: Vec<Range<usize>>,
    pub integrated: bool,
    /// Explicit shell output and alternate screens must not become prompt input by shape.
    pub output: bool,
    /// A degraded fragment of an oversized logical line cannot establish a role.
    pub suppress_line_roles: bool,
    /// Shell integration is active but never published the command start, so the
    /// prompt fallback still has to describe the input region.
    pub input_anchor_missing: bool,
    pub continuation: bool,
}

pub(super) fn extend_region(regions: &mut Vec<Range<usize>>, start: usize, end: usize) {
    if let Some(last) = regions.last_mut()
        && last.end == start
    {
        last.end = end;
    } else {
        regions.push(start..end);
    }
}

#[derive(Clone, Copy)]
pub(super) struct SemanticMatch {
    pub start: usize,
    pub end: usize,
    pub color: u32,
    // Priority breaks ties only when two whole matches have identical bounds.
    pub priority: u16,
    /// The background of the rule that matched. A user rule keeps its own
    /// background; a built-in role range stays transparent.
    pub background: Option<u32>,
    /// A session or global rule rather than a built-in role.
    ///
    /// The paint uses this to let an explicit user rule repaint text the
    /// program coloured itself, while a built-in role leaves that colour alone.
    pub user: bool,
    pub(super) permissions: bool,
}

/// One painted range: the text span and the rule that won it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct KeywordPaintRange {
    pub start: usize,
    pub end: usize,
    pub color: u32,
    pub background: Option<u32>,
    /// The range came from a user rule. See [`SemanticMatch::user`].
    pub user: bool,
}

impl From<SemanticMatch> for KeywordPaintRange {
    fn from(found: SemanticMatch) -> Self {
        Self {
            start: found.start,
            end: found.end,
            color: found.color,
            background: found.background,
            user: found.user,
        }
    }
}

/// The spans of a user layer, in the order the layer matched them.
fn user_layer_spans(matches: &[(usize, usize, u32, Option<u32>)]) -> Vec<SemanticMatch> {
    matches
        .iter()
        .map(|&(start, end, color, background)| SemanticMatch {
            start,
            end,
            color,
            priority: 0,
            background,
            user: true,
            permissions: false,
        })
        .collect()
}

/// Overlay session, global and built-in matches in descending priority.
///
/// Each layer is already sorted and internally disjoint. Sweep its boundaries
/// with a forward-only cursor, choosing the highest active layer between two
/// boundaries. Even disjoint dense layers take O(input + output) work; scanning
/// all earlier high-priority spans for each lower one would be quadratic.
fn overlay_keyword_layers(layers: [Vec<SemanticMatch>; 3]) -> Vec<SemanticMatch> {
    debug_assert!(layers.iter().all(|layer| {
        layer.iter().all(|span| span.start < span.end)
            && layer.windows(2).all(|pair| pair[0].end <= pair[1].start)
    }));
    if layers.iter().filter(|layer| !layer.is_empty()).count() <= 1 {
        return layers
            .into_iter()
            .find(|layer| !layer.is_empty())
            .unwrap_or_default();
    }

    let mut indices = [0; 3];
    let mut cursor = layers
        .iter()
        .filter_map(|layer| layer.first().map(|span| span.start))
        .min()
        .unwrap_or(0);
    let mut out = Vec::new();
    loop {
        let mut next_boundary: Option<usize> = None;
        let mut active: Option<SemanticMatch> = None;
        for (layer, index) in layers.iter().zip(&mut indices) {
            while layer.get(*index).is_some_and(|span| span.end <= cursor) {
                *index += 1;
            }
            let Some(span) = layer.get(*index) else {
                continue;
            };
            let boundary = if span.start > cursor {
                span.start
            } else {
                // Layers are visited in priority order; lower ones only supply
                // boundaries and never replace an already active higher layer.
                active.get_or_insert(*span);
                span.end
            };
            next_boundary = Some(next_boundary.map_or(boundary, |next| next.min(boundary)));
        }
        let Some(end) = next_boundary else { break };
        if let Some(span) = active {
            out.push(SemanticMatch {
                start: cursor,
                end,
                ..span
            });
        }
        cursor = end;
    }
    out
}

/// Merge neighbouring ranges that paint the same colour and background, so the
/// paint walks as few ranges as possible.
///
/// Ranges of different layers never merge even when they share a colour: the
/// paint has to keep telling a user rule from a built-in role.
fn coalesce_painted_ranges(
    ranges: impl Iterator<Item = KeywordPaintRange>,
) -> Vec<KeywordPaintRange> {
    let mut out: Vec<KeywordPaintRange> = Vec::new();
    for range in ranges {
        if let Some(last) = out.last_mut()
            && last.end == range.start
            && last.color == range.color
            && last.background == range.background
            && last.user == range.user
        {
            last.end = range.end;
        } else {
            out.push(range);
        }
    }
    out
}

struct MatchSource<'a> {
    head: SemanticMatch,
    tail: Box<dyn Iterator<Item = SemanticMatch> + 'a>,
}

/// Most built-in rules have no hit on a given line. Only allocate an iterator
/// for a source that contributes, and retire it as soon as it is exhausted.
#[derive(Default)]
struct MatchSources<'a>(smallvec::SmallVec<[MatchSource<'a>; 4]>);

impl<'a> MatchSources<'a> {
    fn push(&mut self, mut source: impl Iterator<Item = SemanticMatch> + 'a) {
        if let Some(head) = source.next() {
            self.0.push(MatchSource {
                head,
                tail: Box::new(source),
            });
        }
    }

    fn resolve(mut self) -> Vec<SemanticMatch> {
        let mut result = Vec::new();
        // min_by_key keeps insertion order on an exact tie. Retain the same
        // order when advancing past the winning span, including overlaps.
        while let Some(best) = self
            .0
            .iter()
            .map(|s| s.head)
            .min_by_key(|m| (m.start, std::cmp::Reverse(m.end), m.priority))
        {
            result.push(best);
            self.0.retain_mut(|source| {
                while source.head.start < best.end {
                    let Some(next) = source.tail.next() else {
                        return false;
                    };
                    source.head = next;
                }
                true
            });
        }
        result
    }
}

struct RegexRule {
    regex: regex::Regex,
    color: u32,
    priority: u16,
    whole_word: bool,
    output_only: bool,
    shell_lexed: bool,
    option: bool,
    operator: bool,
    numeric: bool,
    /// The rule is a user rule that shadows a built-in one. See
    /// [`SemanticMatch::user`].
    user: bool,
}

struct LiteralRule {
    color: u32,
    output_only: bool,
    whole_word: bool,
    /// The rule is a user rule that shadows a built-in one. See
    /// [`SemanticMatch::user`].
    user: bool,
}

struct ChildColors {
    read: u32,
    write: u32,
    execute: u32,
    file_type: u32,
    punctuation: u32,
}

pub(super) struct SemanticHighlighter {
    colors: HashMap<String, u32>,
    /// Built-in ids whose colour and text a user rule owns. Their ranges have
    /// to keep the user origin so the paint lets them replace program colours.
    user_rules: HashSet<String>,
    regex: Vec<RegexRule>,
    words: Vec<LiteralRule>,
    automaton: Option<AhoCorasick>,
    ipv6_candidate: regex::Regex,
    children: ChildColors,
    line_roles: bool,
}

impl SemanticHighlighter {
    pub fn is_empty(&self) -> bool {
        self.colors.is_empty()
    }

    pub fn compile(
        rules: &[ResolvedKeywordHighlightRule],
        config: TerminalKeywordHighlightConfig,
    ) -> Self {
        let mut colors = HashMap::new();
        let mut regex = Vec::new();
        let mut words = Vec::new();
        let mut patterns = Vec::new();
        // A user rule may carry the id of a built-in one (an imported or
        // migrated rule set does). It then owns that rule: its colour replaces
        // the built-in colour and the built-in entry must not be compiled a
        // second time on top of it.
        let shadowed: HashSet<&str> = rules
            .iter()
            .filter(|rule| rule.enabled && rule.scope != KeywordHighlightScope::System)
            .map(|rule| rule.id.as_str())
            .filter(|id| builtin_keyword_matcher(id).is_some())
            .collect();
        for rule in rules.iter().filter(|r| r.enabled) {
            let Some(matcher) = builtin_keyword_matcher(&rule.id) else {
                continue;
            };
            if rule.scope == KeywordHighlightScope::System && shadowed.contains(rule.id.as_str()) {
                continue;
            }
            let color = parse_hex_rgb(&rule.color)
                .unwrap_or(config.ansi[usize::from(builtin_keyword_rule_ansi(&rule.id))]);
            let user = shadowed.contains(rule.id.as_str());
            colors.insert(rule.id.clone(), color);
            match matcher {
                BuiltinKeywordMatcher::LiteralWords => {
                    for pattern in &rule.patterns {
                        patterns.push(pattern.clone());
                        words.push(LiteralRule {
                            color,
                            output_only: rule.id != "builtin-constant",
                            whole_word: true,
                            user,
                        });
                    }
                }
                BuiltinKeywordMatcher::Regex => {
                    let priority = match rule.id.as_str() {
                        "builtin-url" => 25,
                        "builtin-version" => 35,
                        "builtin-number" => 80,
                        "builtin-operator" => 90,
                        "builtin-option" => 40,
                        "builtin-string" => 20,
                        _ => 30,
                    };
                    for pattern in &rule.patterns {
                        if let Ok(compiled) = regex::RegexBuilder::new(pattern)
                            .case_insensitive(true)
                            .build()
                        {
                            regex.push(RegexRule {
                                regex: compiled,
                                color,
                                priority,
                                whole_word: rule.id == "builtin-option",
                                output_only: false,
                                shell_lexed: matches!(
                                    rule.id.as_str(),
                                    "builtin-option" | "builtin-string"
                                ),
                                option: rule.id == "builtin-option",
                                operator: rule.id == "builtin-operator",
                                numeric: matches!(
                                    rule.id.as_str(),
                                    "builtin-number" | "builtin-duration"
                                ),
                                user,
                            });
                        }
                    }
                }
                BuiltinKeywordMatcher::Structured => {}
            }
        }
        let automaton = (!patterns.is_empty()).then(|| {
            AhoCorasickBuilder::new()
                .ascii_case_insensitive(true)
                .match_kind(MatchKind::LeftmostLongest)
                .build(patterns)
                .expect("built-in literal matcher")
        });
        let swatch = |id| config.ansi[usize::from(builtin_keyword_rule_ansi(id))];
        Self {
            colors,
            user_rules: shadowed.into_iter().map(str::to_string).collect(),
            regex,
            words,
            automaton,
            line_roles: config.line_roles,
            children: ChildColors {
                read: swatch("builtin-info"),
                write: swatch("builtin-warn"),
                execute: swatch("builtin-error"),
                file_type: swatch("builtin-debug"),
                punctuation: swatch("builtin-operator"),
            },
            ipv6_candidate: regex::Regex::new(r"[0-9A-Fa-f:.]*:[0-9A-Fa-f:.]+")
                .expect("IPv6 candidate"),
        }
    }

    fn color(&self, id: &str) -> Option<u32> {
        self.colors.get(id).copied()
    }

    /// Whether a user rule owns this built-in id. See [`SemanticMatch::user`].
    fn user_rule(&self, id: &str) -> bool {
        self.user_rules.contains(id)
    }

    /// The colour for a sub-match of a rule.
    ///
    /// Prefers the rule's own colour, which already came from the palette the rest
    /// of the highlighting uses, so nested values match their parent. The
    /// current ANSI palette supplies child colours when that rule is disabled.
    fn child_color(&self, id: &str) -> u32 {
        if let Some(color) = self.color(id) {
            return color;
        }
        match id {
            "builtin-info" => self.children.read,
            "builtin-warn" => self.children.write,
            "builtin-error" => self.children.execute,
            "builtin-debug" => self.children.file_type,
            _ => self.children.punctuation,
        }
    }

    fn add(&self, matches: &mut Vec<SemanticMatch>, range: Range<usize>, id: &str, priority: u16) {
        if let Some(color) = self.color(id)
            && range.start < range.end
        {
            matches.push(SemanticMatch {
                start: range.start,
                end: range.end,
                color,
                priority,
                background: None,
                user: self.user_rule(id),
                permissions: false,
            });
        }
    }

    #[cfg(test)]
    pub fn matches(&self, line: &str, context: &SemanticContext) -> Vec<SemanticMatch> {
        self.whole_matches(line, context, &[], &[])
    }

    #[cfg(test)]
    pub fn ranges(
        &self,
        line: &str,
        context: &SemanticContext,
        user_matches: &[(usize, usize, u32)],
    ) -> Vec<(usize, usize, u32)> {
        // The three part view has no room for a background, so a user match
        // keeps a transparent one here. The paint uses
        // `ranges_with_background`, which carries the real background. The
        // matches go in as the global layer: these tests exercise how user
        // ranges merge with the built-in ones, not the session/global split.
        let global: Vec<(usize, usize, u32, Option<u32>)> = user_matches
            .iter()
            .map(|&(start, end, color)| (start, end, color, None))
            .collect();
        self.ranges_with_background(line, context, &[], &global)
            .into_iter()
            .map(|found| (found.start, found.end, found.color))
            .collect()
    }

    /// The ranges with the background of the rule that produced them.
    ///
    /// A user rule keeps its own background and a built-in role range stays
    /// transparent, so the paint never has to guess a background from a colour.
    /// The session layer is laid over the global layer and both are laid over
    /// the built-in layer, so a byte belongs to the highest layer that covers
    /// it.
    pub fn ranges_with_background(
        &self,
        line: &str,
        context: &SemanticContext,
        session_matches: &[(usize, usize, u32, Option<u32>)],
        global_matches: &[(usize, usize, u32, Option<u32>)],
    ) -> Vec<KeywordPaintRange> {
        // Only the global layer carries rules in the common case, so the
        // overlay has nothing to resolve and the layout of the ranges cannot
        // change. The ranges are still coalesced, so the paint sees the same
        // shape it would after a real overlay.
        if self.is_empty() && session_matches.is_empty() {
            return coalesce_painted_ranges(global_matches.iter().map(
                |&(start, end, color, background)| KeywordPaintRange {
                    start,
                    end,
                    color,
                    background,
                    user: true,
                },
            ));
        }
        coalesce_painted_ranges(
            self.whole_matches(line, context, session_matches, global_matches)
                .into_iter()
                .map(KeywordPaintRange::from),
        )
    }

    /// The matches of every layer, laid over each other.
    ///
    /// The layers are painted from the highest to the lowest one and a range of
    /// a lower layer only keeps the parts that no higher layer covers. Every
    /// byte of the line therefore belongs to the highest layer that reaches
    /// it: a session rule outranks a global rule and a global rule outranks a
    /// built-in one.
    fn whole_matches(
        &self,
        line: &str,
        context: &SemanticContext,
        session_matches: &[(usize, usize, u32, Option<u32>)],
        global_matches: &[(usize, usize, u32, Option<u32>)],
    ) -> Vec<SemanticMatch> {
        let session = user_layer_spans(session_matches);
        let global = user_layer_spans(global_matches);
        let system = self.system_matches(line, context);
        overlay_keyword_layers([session, global, system])
    }

    /// The matches of the built-in rules. They form the lowest layer.
    fn system_matches(&self, line: &str, context: &SemanticContext) -> Vec<SemanticMatch> {
        if self.is_empty() {
            return Vec::new();
        }
        // The prompt prefix is the eye's anchor for where input starts, so it is
        // derived from the line shape as well as from the shell anchors. Anchors
        // only describe the live input line: once the row scrolls back, or the
        // cursor leaves it, they disappear and the very same prompt would flip to
        // plain output.
        let fallback = (!context.continuation && !context.output)
            .then(|| fallback_prompt(line))
            .flatten();
        // Without usable anchors the prompt also has to describe the input
        // region, otherwise the command typed after it stays uncoloured.
        let fallback_input = fallback
            .filter(|_| !context.integrated || context.input_anchor_missing)
            .map(|(_, start)| start..line.len());
        let input: &[Range<usize>] = if let Some(ref range) = fallback_input {
            std::slice::from_ref(range)
        } else {
            &context.input
        };
        let in_input =
            |start: usize, end: usize| input.iter().any(|r| start < r.end && end > r.start);
        let in_prompt = |start: usize, end: usize| {
            context
                .prompt
                .iter()
                .any(|r| start < r.end && end > r.start)
                || fallback.is_some_and(|(_, input)| start < input && end > 0)
        };
        // Each source advances in text order. Keep one pending match per source,
        // choose the leftmost/longest whole token, then skip its interior.
        let mut sources = MatchSources::default();
        // Recognised command output is parsed field by field before the generic
        // rules run, so an `ip addr` address is an address rather than whatever
        // the number rule happens to grab first (issue: highlight precision).
        let role = if self.line_roles && !context.suppress_line_roles {
            semantic_roles::detect(line)
        } else {
            LineRole::Unknown
        };
        if role.is_known() {
            let in_input = &in_input;
            let in_prompt = &in_prompt;
            let role_matches = semantic_roles::fields(role, line)
                .into_iter()
                .filter(move |field| {
                    !in_prompt(field.range.start, field.range.end)
                        && !in_input(field.range.start, field.range.end)
                })
                .filter_map(move |field| {
                    self.color(field.rule).map(|color| SemanticMatch {
                        start: field.range.start,
                        end: field.range.end,
                        color,
                        priority: field.priority,
                        background: None,
                        user: self.user_rule(field.rule),
                        permissions: field.rule == "builtin-permissions",
                    })
                });
            sources.push(role_matches);
        }
        if let Some(color) = self.color("builtin-number") {
            let in_input = &in_input;
            let in_prompt = &in_prompt;
            let user = self.user_rule("builtin-number");
            // Ping sequences are counters even below ten. Keep this exception
            // in output context so ordinary single digits retain their noise filter.
            sources.push(line.match_indices("icmp_seq=").filter_map(
                move |(field_start, field)| {
                    let start = field_start + field.len();
                    let end = start + line[start..].bytes().take_while(u8::is_ascii_digit).count();
                    (start < end
                        && semantic_word_boundary(line, field_start, end)
                        && numeric_boundary(line, start, end)
                        && !in_input(field_start, end)
                        && !in_prompt(field_start, end))
                    .then_some(SemanticMatch {
                        start,
                        end,
                        color,
                        priority: 80,
                        background: None,
                        user,
                        permissions: false,
                    })
                },
            ));
        }
        for rule in &self.regex {
            let in_input = &in_input;
            let in_prompt = &in_prompt;
            sources.push(
                rule.regex
                    .find_iter(line)
                    .filter(move |found| {
                        !found.is_empty()
                            && (!rule.numeric || numeric_boundary(line, found.start(), found.end()))
                            && (!rule.option || option_start_boundary(line, found.start()))
                            && (!rule.whole_word
                                || semantic_word_boundary(line, found.start(), found.end()))
                            && !in_prompt(found.start(), found.end())
                            && (!(rule.output_only || rule.shell_lexed)
                                || !in_input(found.start(), found.end()))
                    })
                    .flat_map(move |found| {
                        let mut cursor = found.start();
                        std::iter::from_fn(move || {
                            let mut start = cursor;
                            while cursor < found.end() {
                                if !rule.operator {
                                    cursor = found.end();
                                    break;
                                }
                                if line.as_bytes()[cursor] != b'-' {
                                    // Keep punctuation separate from a following signed
                                    // number: at the sign, the longer numeric token wins.
                                    cursor += 1;
                                    break;
                                }
                                let hyphen = cursor;
                                while cursor < found.end() && line.as_bytes()[cursor] == b'-' {
                                    cursor += 1;
                                }
                                if embedded_name_hyphens(line, hyphen, cursor) {
                                    if start < hyphen {
                                        return Some(SemanticMatch {
                                            start,
                                            end: hyphen,
                                            color: rule.color,
                                            priority: rule.priority,
                                            background: None,
                                            user: rule.user,
                                            permissions: false,
                                        });
                                    }
                                    start = cursor;
                                } else {
                                    break;
                                }
                            }
                            (start < cursor).then_some(SemanticMatch {
                                start,
                                end: cursor,
                                color: rule.color,
                                priority: rule.priority,
                                background: None,
                                user: rule.user,
                                permissions: false,
                            })
                        })
                    }),
            );
        }
        if let Some(automaton) = &self.automaton {
            sources.push(automaton.find_iter(line).filter_map(|found| {
                let rule = &self.words[found.pattern().as_usize()];
                if (rule.whole_word && !semantic_word_boundary(line, found.start(), found.end()))
                    || in_prompt(found.start(), found.end())
                    || (rule.output_only && in_input(found.start(), found.end()))
                {
                    return None;
                }
                Some(SemanticMatch {
                    start: found.start(),
                    end: found.end(),
                    color: rule.color,
                    priority: 60,
                    background: None,
                    user: rule.user,
                    permissions: false,
                })
            }));
        }
        if let Some(color) = self.color("builtin-address") {
            let in_prompt = &in_prompt;
            let user = self.user_rule("builtin-address");
            sources.push(
                self.ipv6_candidate
                    .find_iter(line)
                    .filter_map(move |candidate| {
                        (semantic_word_boundary(line, candidate.start(), candidate.end())
                            && candidate.as_str().parse::<Ipv6Addr>().is_ok()
                            && !in_prompt(candidate.start(), candidate.end()))
                        .then_some(SemanticMatch {
                            start: candidate.start(),
                            end: candidate.end(),
                            color,
                            priority: 30,
                            background: None,
                            user,
                            permissions: false,
                        })
                    }),
            );
        }
        if let Some(color) = self.color("builtin-permissions") {
            let mut offset = 0;
            let in_input = &in_input;
            let in_prompt = &in_prompt;
            let user = self.user_rule("builtin-permissions");
            sources.push(
                line.split_inclusive(char::is_whitespace)
                    .filter_map(move |word| {
                        let start = offset;
                        offset += word.len();
                        let token = word.trim_end();
                        let end = start + token.len();
                        (valid_permissions(token)
                            && !in_input(start, end)
                            && !in_prompt(start, end))
                        .then_some(SemanticMatch {
                            start,
                            end,
                            color,
                            priority: 20,
                            background: None,
                            user,
                            permissions: true,
                        })
                    }),
            );
        }
        let mut prompts = Vec::new();
        for prompt in &context.prompt {
            self.prompt_sign(line, prompt.clone(), &mut prompts);
        }
        if let Some((sign, _)) = fallback {
            // The prompt span is inferred from the line shape, so the prompt is
            // punctuated the same way whether this is the live input row or
            // history.
            self.prompt_sign(line, 0..sign + 1, &mut prompts);
        }
        sources.push(prompts.into_iter());
        let mut shell = Vec::new();
        for region in input {
            self.shell(line, region.clone(), &mut shell, context.continuation);
        }
        sources.push(shell.into_iter());

        let result = sources.resolve();
        self.expand_permission_spans(line, result)
    }

    /// Permissions are one validated token that is coloured byte by byte.
    ///
    /// The expansion happens before the layers are laid over each other, so a
    /// user rule that covers part of the token takes exactly those bytes while
    /// the rest of the token keeps its permission colour.
    fn expand_permission_spans(&self, line: &str, spans: Vec<SemanticMatch>) -> Vec<SemanticMatch> {
        if !spans.iter().any(|span| span.permissions) {
            return spans;
        }
        let mut out = Vec::with_capacity(spans.len());
        for span in spans {
            if !span.permissions {
                out.push(span);
                continue;
            }
            for (index, byte) in line[span.start..span.end].bytes().enumerate() {
                let id = match byte {
                    b'-' | b'.' | b'+' => "builtin-operator",
                    _ if index == 0 => "builtin-debug",
                    b'r' => "builtin-info",
                    b'w' => "builtin-warn",
                    _ => "builtin-error",
                };
                out.push(SemanticMatch {
                    start: span.start + index,
                    end: span.start + index + 1,
                    color: self.child_color(id),
                    priority: span.priority,
                    background: span.background,
                    // The token as a whole may be owned by a user rule, or the
                    // user may have taken over the child rule that colours
                    // this byte.
                    user: span.user || self.user_rule(id),
                    permissions: false,
                });
            }
        }
        out
    }

    fn prompt_sign(&self, line: &str, region: Range<usize>, out: &mut Vec<SemanticMatch>) {
        // Only the prompt's punctuation is coloured. A `[user@host dir]#` prompt
        // gets its brackets, a bare `user@host:dir#` gets its sign: the words
        // between them stay in the normal foreground so the prompt never competes
        // with the command typed after it.
        let text = &line[region.clone()];
        let Some((sign_offset, sign)) = text
            .char_indices()
            .rev()
            .find(|(_, ch)| !ch.is_whitespace())
        else {
            return;
        };
        if !matches!(sign, '$' | '#' | '>' | '%' | '❯') {
            return;
        }
        let bracketed = text
            .strip_prefix('[')
            .and_then(|rest| rest.get(..sign_offset.saturating_sub(1)))
            .is_some_and(|body| body.ends_with(']'));
        if bracketed {
            let open = region.start;
            let close = region.start + text[..sign_offset].rfind(']').unwrap_or(0);
            self.add(out, open..open + 1, "builtin-prompt", 20);
            self.add(out, close..close + 1, "builtin-prompt", 20);
        } else {
            let start = region.start + sign_offset;
            self.add(out, start..start + sign.len_utf8(), "builtin-prompt", 20);
        }
    }

    fn shell(
        &self,
        line: &str,
        region: Range<usize>,
        out: &mut Vec<SemanticMatch>,
        continuation: bool,
    ) {
        let bytes = line.as_bytes();
        let mut cursor = region.start;
        let mut command = !continuation;
        while cursor < region.end {
            if bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
                continue;
            }
            if matches!(bytes[cursor], b';' | b'|' | b'&') {
                let start = cursor;
                cursor += 1;
                if cursor < region.end && bytes[cursor] == bytes[start] {
                    cursor += 1;
                }
                self.add(out, start..cursor, "builtin-operator", 40);
                command = true;
                continue;
            }
            if matches!(bytes[cursor], b'<' | b'>') {
                // Skip a simple redirection's target without promoting it to a command.
                let start = cursor;
                cursor += 1;
                while cursor < region.end && matches!(bytes[cursor], b'<' | b'>' | b'&') {
                    cursor += 1;
                }
                self.add(out, start..cursor, "builtin-operator", 40);
                while cursor < region.end && bytes[cursor].is_ascii_whitespace() {
                    cursor += 1;
                }
                let end = shell_word_end(line, cursor, region.end);
                self.shell_word(line, cursor..end, false, out);
                cursor = end;
                continue;
            }
            if bytes[cursor] == b'#' {
                break;
            }
            let start = cursor;
            cursor = shell_word_end(line, start, region.end);
            let word = &line[start..cursor];
            let assignment = word
                .split_once('=')
                .is_some_and(|(name, _)| valid_assignment_name(name));
            self.shell_word(line, start..cursor, command && !assignment, out);
            if !assignment {
                command = false;
            }
        }
    }

    fn shell_word(
        &self,
        line: &str,
        range: Range<usize>,
        command: bool,
        out: &mut Vec<SemanticMatch>,
    ) {
        let word = &line[range.clone()];
        if command {
            self.add(out, range.clone(), "builtin-command", 22);
        }
        // `$VAR` / `${VAR}` / `$1` — shell parameter expansion. The hand-written
        // lexer already covers commands, options, paths and quoted strings; this
        // closes the gap that a tree-sitter parse would otherwise fill.
        {
            let bytes = word.as_bytes();
            let mut cursor = 0;
            while cursor < bytes.len() {
                if bytes[cursor] != b'$' {
                    cursor += 1;
                    continue;
                }
                let start = cursor;
                cursor += 1;
                if bytes.get(cursor) == Some(&b'{') {
                    cursor = word[cursor..]
                        .find('}')
                        .map(|offset| cursor + offset + 1)
                        .unwrap_or(bytes.len());
                } else if bytes.get(cursor) == Some(&b'(') {
                    // `$(command)` — treat the whole substitution as a variable.
                    let mut depth = 0usize;
                    while cursor < bytes.len() {
                        match bytes[cursor] {
                            b'(' => depth += 1,
                            b')' => {
                                depth = depth.saturating_sub(1);
                                if depth == 0 {
                                    cursor += 1;
                                    break;
                                }
                            }
                            _ => {}
                        }
                        cursor += 1;
                    }
                } else {
                    while cursor < bytes.len()
                        && (bytes[cursor].is_ascii_alphanumeric() || bytes[cursor] == b'_')
                    {
                        cursor += 1;
                    }
                }
                if cursor > start + 1 {
                    self.add(
                        out,
                        range.start + start..range.start + cursor,
                        "builtin-variable",
                        // Below `builtin-command` (22): a `$CMD` head is a
                        // variable first and a command second.
                        20,
                    );
                }
            }
        }
        if !command
            && (word.starts_with('/')
                || word.starts_with("./")
                || word.starts_with("../")
                || word.starts_with("~/"))
        {
            self.add(out, range.clone(), "builtin-path", 28);
        }
        if word.starts_with('-')
            && word
                .trim_start_matches('-')
                .starts_with(|ch: char| ch.is_ascii_alphabetic())
        {
            let flag_end = word.find('=').unwrap_or(word.len());
            self.add(
                out,
                range.start..range.start + flag_end,
                "builtin-option",
                40,
            );
            if flag_end < word.len() && self.color("builtin-option").is_some() {
                self.add(
                    out,
                    range.start + flag_end..range.start + flag_end + 1,
                    "builtin-operator",
                    40,
                );
                if flag_end + 1 < word.len() {
                    out.push(SemanticMatch {
                        start: range.start + flag_end + 1,
                        end: range.end,
                        color: self.child_color("builtin-info"),
                        priority: 50,
                        background: None,
                        user: self.user_rule("builtin-info"),
                        permissions: false,
                    });
                }
            }
        }
        if command && self.color("builtin-command").is_some()
            || self.color("builtin-path").is_some()
                && (word.starts_with('/')
                    || word.starts_with("./")
                    || word.starts_with("../")
                    || word.starts_with("~/"))
            || self.color("builtin-option").is_some() && word.starts_with('-')
        {
            return;
        }
        let mut cursor = range.start;
        let bytes = line.as_bytes();
        while cursor < range.end {
            if bytes[cursor] == b'\\' {
                cursor = escaped_end(line, cursor, range.end);
                continue;
            }
            if !matches!(bytes[cursor], b'\'' | b'"') {
                cursor += line[cursor..]
                    .chars()
                    .next()
                    .expect("word character")
                    .len_utf8();
                continue;
            }
            let quote = bytes[cursor];
            let start = cursor;
            cursor += 1;
            while cursor < range.end {
                if bytes[cursor] == quote {
                    cursor += 1;
                    break;
                }
                if bytes[cursor] == b'\\' && quote == b'"' {
                    let end = escaped_end(line, cursor, range.end);
                    cursor = end;
                } else {
                    cursor += line[cursor..]
                        .chars()
                        .next()
                        .expect("string character")
                        .len_utf8();
                }
            }
            self.add(out, start..cursor, "builtin-string", 20);
        }
    }
}

fn semantic_word_boundary(line: &str, start: usize, end: usize) -> bool {
    let word_char = |ch: char| ch.is_alphanumeric() || ch == '-' || terminal_is_zero_width_mark(ch);
    is_whole_word_match(line, start, end)
        && !line[..start].chars().next_back().is_some_and(word_char)
        && !line[end..].chars().next().is_some_and(word_char)
}

fn numeric_boundary(line: &str, start: usize, end: usize) -> bool {
    // Do not recover numeric fragments inside names, dotted tokens or malformed
    // literals (e.g. worker-123, 0x12GG, 12e+ or 12e--34). Consuming candidates
    // before checking their neighbours also prevents retrying without their sign.
    let continuation = |ch: char| {
        ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.') || terminal_is_zero_width_mark(ch)
    };
    !line[..start]
        .chars()
        .next_back()
        .is_some_and(|ch| continuation(ch) || ch == '+')
        && !line[end..].chars().next().is_some_and(continuation)
}

fn option_start_boundary(line: &str, start: usize) -> bool {
    line[..start]
        .chars()
        .next_back()
        .is_none_or(|ch| ch.is_whitespace() || matches!(ch, '[' | '|'))
}

fn embedded_name_hyphens(line: &str, start: usize, end: usize) -> bool {
    let name_char = |ch: char| ch.is_alphanumeric() || ch == '_' || terminal_is_zero_width_mark(ch);
    line[..start].chars().next_back().is_some_and(name_char)
        && line[end..].chars().next().is_some_and(name_char)
}

fn valid_permissions(word: &str) -> bool {
    let bytes = word.as_bytes();
    if !(bytes.len() == 10 || (bytes.len() == 11 && matches!(bytes[10], b'.' | b'+')))
        || !matches!(
            bytes[0],
            b'b' | b'c'
                | b'C'
                | b'd'
                | b'D'
                | b'l'
                | b'M'
                | b'n'
                | b'p'
                | b'P'
                | b's'
                | b'?'
                | b'-'
        )
    {
        return false;
    }
    (0..3).all(|group| {
        let start = 1 + group * 3;
        matches!(bytes[start], b'r' | b'-')
            && matches!(bytes[start + 1], b'w' | b'-')
            && matches!(bytes[start + 2], b'x' | b's' | b'S' | b't' | b'T' | b'-')
    })
}

fn valid_assignment_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn escaped_end(line: &str, start: usize, end: usize) -> usize {
    let next = start + 1;
    if next >= end {
        return end;
    }
    let byte = line.as_bytes()[next];
    let digits = match byte {
        b'x' => 2,
        b'u' => 4,
        b'U' => 8,
        _ => 0,
    };
    if digits > 0
        && next + 1 + digits <= end
        && line.as_bytes()[next + 1..next + 1 + digits]
            .iter()
            .all(u8::is_ascii_hexdigit)
    {
        next + 1 + digits
    } else {
        next + line[next..]
            .chars()
            .next()
            .expect("escaped character")
            .len_utf8()
    }
}

fn shell_word_end(line: &str, start: usize, end: usize) -> usize {
    let mut cursor = start;
    let mut quote = None;
    let bytes = line.as_bytes();
    while cursor < end {
        let byte = bytes[cursor];
        if byte == b'\\' && quote != Some(b'\'') {
            cursor = escaped_end(line, cursor, end);
            continue;
        }
        if Some(byte) == quote {
            quote = None;
        } else if quote.is_none() {
            if byte.is_ascii_whitespace() || matches!(byte, b';' | b'|' | b'&' | b'<' | b'>') {
                break;
            }
            if matches!(byte, b'\'' | b'"') {
                quote = Some(byte);
            }
        }
        cursor += line[cursor..]
            .chars()
            .next()
            .expect("shell character")
            .len_utf8();
    }
    cursor
}

pub(super) fn fallback_prompt(line: &str) -> Option<(usize, usize)> {
    // Bare signs, user@host:path, or the conventional [user@host directory] sign.
    // Avoid interpreting arbitrary log text containing '$', '#' or '>' as input.
    let trimmed = line.trim_start();
    let prefix = line.len() - trimmed.len();
    let first = if let Some(bracketed) = trimmed.strip_prefix('[') {
        let (prefix, _) = bracketed.split_once(']')?;
        let host = prefix.split_whitespace().next()?;
        let (user, host) = host.split_once('@')?;
        if user.is_empty() || host.is_empty() {
            return None;
        }
        trimmed.get(..prefix.len() + 3)?
    } else {
        trimmed.split_whitespace().next()?
    };
    let sign = first.as_bytes().last().copied()?;
    if !matches!(sign, b'$' | b'#' | b'>' | b'%') || !(first.len() == 1 || first.contains('@')) {
        return None;
    }
    let end = prefix + first.len();
    if !line[end..].starts_with(char::is_whitespace) {
        return None;
    }
    Some((end - 1, end))
}

#[cfg(test)]
mod overlay_tests;

#[cfg(test)]
mod tests;
