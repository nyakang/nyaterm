//! Source-preserving Markdown edits. Parsing and document ownership stay with the caller.
use std::ops::Range;

use nyaterm_i18n::t;
use nyaterm_ui::document_editor::NyaDocumentEdit;
use nyaterm_ui::markdown::navigation::{NyaMarkdownNode, NyaMarkdownNodeType, NyaMarkdownSyntax};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkdownCommand {
    Paragraph,
    Heading(u8),
    Bold,
    Italic,
    Underline,
    Strikethrough,
    InlineCode,
    Quote,
    Bullet,
    Numbered,
    Task,
    Table,
    Rule,
    CodeBlock(&'static str),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FormatState {
    On,
    Off,
    Mixed,
    #[default]
    Unavailable,
}

#[derive(Clone, Debug, Default)]
pub struct FormattingState {
    states: [FormatState; 20],
    heading: Option<u8>,
}

impl FormattingState {
    pub fn state(&self, command: MarkdownCommand) -> FormatState {
        command_index(command).map_or(FormatState::Unavailable, |index| self.states[index])
    }
    pub fn heading(&self) -> Option<u8> {
        self.heading
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkdownEditError {
    StaleSyntax,
    InvalidSelection,
    UnsupportedSelection,
    InvalidHeading,
}

fn command_index(command: MarkdownCommand) -> Option<usize> {
    Some(match command {
        MarkdownCommand::Paragraph => 0,
        MarkdownCommand::Heading(level @ 1..=6) => usize::from(level),
        MarkdownCommand::Heading(_) => return None,
        MarkdownCommand::Bold => 7,
        MarkdownCommand::Italic => 8,
        MarkdownCommand::Underline => 9,
        MarkdownCommand::Strikethrough => 10,
        MarkdownCommand::InlineCode => 11,
        MarkdownCommand::Quote => 12,
        MarkdownCommand::Bullet => 13,
        MarkdownCommand::Numbered => 14,
        MarkdownCommand::Task => 15,
        MarkdownCommand::Table => 16,
        MarkdownCommand::Rule => 17,
        MarkdownCommand::CodeBlock(_) => 18,
    })
}

fn validate(
    content: &str,
    syntax: &NyaMarkdownSyntax,
    range: &Range<usize>,
) -> Result<(), MarkdownEditError> {
    if syntax.source.as_ref() != content {
        return Err(MarkdownEditError::StaleSyntax);
    }
    if range.start > range.end
        || range.end > content.len()
        || !content.is_char_boundary(range.start)
        || !content.is_char_boundary(range.end)
    {
        return Err(MarkdownEditError::InvalidSelection);
    }
    Ok(())
}

pub fn formatting_state(
    content: &str,
    syntax: &NyaMarkdownSyntax,
    range: Range<usize>,
) -> FormattingState {
    let mut result = FormattingState::default();
    if validate(content, syntax, &range).is_err() {
        return result;
    }
    let commands = [
        MarkdownCommand::Paragraph,
        MarkdownCommand::Heading(1),
        MarkdownCommand::Heading(2),
        MarkdownCommand::Heading(3),
        MarkdownCommand::Heading(4),
        MarkdownCommand::Heading(5),
        MarkdownCommand::Heading(6),
        MarkdownCommand::Bold,
        MarkdownCommand::Italic,
        MarkdownCommand::Underline,
        MarkdownCommand::Strikethrough,
        MarkdownCommand::InlineCode,
        MarkdownCommand::Quote,
        MarkdownCommand::Bullet,
        MarkdownCommand::Numbered,
        MarkdownCommand::Task,
        MarkdownCommand::Table,
        MarkdownCommand::Rule,
        MarkdownCommand::CodeBlock(""),
    ];
    let inline = inline_units(content, &range);
    let lines = line_ranges(content, &range);
    let whole_lines = lines.first().map_or(range.start, |line| line.start)
        ..lines.last().map_or(range.end, |line| line.end);
    for command in commands {
        let index = command_index(command).expect("known toolbar command");
        // Only inspect immutable syntax and the touched lines here. Planning and
        // allocating replacements happens on activation, not while painting.
        let protected = protected_selection(
            syntax,
            if is_inline(command) {
                &range
            } else {
                &whole_lines
            },
            command,
        ) || (is_inline(command)
            && inline
                .iter()
                .any(|unit| unsafe_inline_overlap(content, syntax, unit, command)));
        if protected {
            continue;
        }
        let units = if is_inline(command) { &inline } else { &lines };
        let active = units
            .iter()
            .filter(|unit| command_active(content, syntax, unit, command))
            .count();
        result.states[index] = if active == 0 {
            FormatState::Off
        } else if active == units.len() {
            FormatState::On
        } else {
            FormatState::Mixed
        };
    }
    let levels: Vec<Option<u8>> = lines
        .iter()
        .map(|line| {
            syntax.nodes.iter().find_map(|node| match node.node_type {
                NyaMarkdownNodeType::Heading(level) if touches(&node.source_range, line) => {
                    Some(level)
                }
                _ => None,
            })
        })
        .collect();
    if let Some(Some(level)) = levels.first().copied()
        && levels.iter().all(|other| *other == Some(level))
    {
        result.heading = Some(level);
    }
    result
}

pub fn markdown_edit(
    content: &str,
    syntax: &NyaMarkdownSyntax,
    range: Range<usize>,
    reversed: bool,
    command: MarkdownCommand,
) -> Result<NyaDocumentEdit, MarkdownEditError> {
    validate(content, syntax, &range)?;
    if let MarkdownCommand::Heading(level) = command
        && !(1..=6).contains(&level)
    {
        return Err(MarkdownEditError::InvalidHeading);
    }
    if is_inline(command) {
        return inline_edit(content, syntax, range, reversed, command);
    }
    if let MarkdownCommand::CodeBlock(language) = command {
        return code_block_edit(content, syntax, range, reversed, language);
    }
    let lines = line_ranges(content, &range);
    let whole = lines.first().map_or(range.start, |line| line.start)
        ..lines.last().map_or(range.end, |line| line.end);
    if protected_selection(syntax, &whole, command) {
        return Err(MarkdownEditError::UnsupportedSelection);
    }
    if matches!(command, MarkdownCommand::Table | MarkdownCommand::Rule) {
        let newline = newline_for(content);
        let template = if command == MarkdownCommand::Rule {
            "---".to_string()
        } else {
            let column = t!("notes.formatTableColumn");
            let value = t!("notes.formatTableValue");
            format!(
                "| {column} 1 | {column} 2 |{newline}| --- | --- |{newline}| {value} | {value} |"
            )
        };
        let at = whole.start;
        let before = if at == 0 || content[..at].ends_with(&format!("{newline}{newline}")) {
            ""
        } else {
            newline
        };
        let replacement = format!("{before}{template}{newline}{newline}");
        return Ok(NyaDocumentEdit {
            replace_range: at..at,
            selected_after: at + before.len()..at + before.len() + template.len(),
            replacement,
            reversed: false,
        });
    }
    let all_active = !lines.is_empty()
        && lines
            .iter()
            .all(|line| command_active(content, syntax, line, command));
    let mut changes = Vec::new();
    let mut handled_heading_end = 0;
    let mut placeholder_selection = None;
    for (ordinal, line) in lines.iter().enumerate() {
        if line.start < handled_heading_end {
            continue;
        }
        let raw = &content[line.clone()];
        if matches!(
            command,
            MarkdownCommand::Paragraph | MarkdownCommand::Heading(_)
        ) {
            if let Some(heading) = syntax.nodes.iter().find(|node| {
                matches!(node.node_type, NyaMarkdownNodeType::Heading(_))
                    && touches(&node.source_range, line)
            }) {
                handled_heading_end = heading.source_range.end;
                if let MarkdownCommand::Heading(level) = command
                    && heading.node_type == NyaMarkdownNodeType::Heading(level)
                {
                    continue;
                }
                if heading.marker_ranges.is_empty() {
                    return Err(MarkdownEditError::UnsupportedSelection);
                }
                let replacement = match command {
                    MarkdownCommand::Heading(level) => {
                        format!("{} ", "#".repeat(usize::from(level)))
                    }
                    _ => String::new(),
                };
                changes.push((
                    heading.source_range.start..heading.content_range.start,
                    replacement,
                ));
                let prefix = &content[heading.source_range.start..heading.content_range.start];
                if command == MarkdownCommand::Paragraph || !prefix.trim_start().starts_with('#') {
                    changes.push((
                        heading.content_range.end..heading.source_range.end,
                        String::new(),
                    ));
                }
                continue;
            }
            if let MarkdownCommand::Heading(level) = command {
                let prefix = container_prefix(raw);
                let at = line.start + prefix;
                let suffix = if raw[prefix..].is_empty() {
                    t!("notes.formatHeadingPlaceholder").to_string()
                } else {
                    String::new()
                };
                if lines.len() == 1 && range.is_empty() && !suffix.is_empty() {
                    let start = at + usize::from(level) + 1;
                    placeholder_selection = Some(start..start + suffix.len());
                }
                changes.push((
                    at..at,
                    format!("{} {suffix}", "#".repeat(usize::from(level))),
                ));
            }
            continue;
        }
        if command == MarkdownCommand::Quote {
            let indent = indentation(raw);
            let tail = &raw[indent..];
            if all_active {
                let width = if tail.starts_with("> ") { 2 } else { 1 };
                changes.push((
                    line.start + indent..line.start + indent + width,
                    String::new(),
                ));
            } else if !tail.starts_with('>') {
                changes.push((line.start + indent..line.start + indent, "> ".to_string()));
            }
            continue;
        }
        let prefix = container_prefix(raw);
        let tail = &raw[prefix..];
        let existing = list_marker(tail);
        let marker_len = existing.map_or(0, |(_, len)| len);
        let at = line.start + prefix;
        let same = command_active(content, syntax, line, command);
        if all_active {
            changes.push((at..at + marker_len, String::new()));
        } else if !same {
            let marker = match command {
                MarkdownCommand::Bullet => "- ".to_string(),
                MarkdownCommand::Numbered => format!("{}. ", ordinal + 1),
                MarkdownCommand::Task => "- [ ] ".to_string(),
                _ => return Err(MarkdownEditError::UnsupportedSelection),
            };
            let suffix = if tail.is_empty() {
                t!("notes.formatListPlaceholder").to_string()
            } else {
                String::new()
            };
            if lines.len() == 1 && range.is_empty() && !suffix.is_empty() {
                let start = at + marker.len();
                placeholder_selection = Some(start..start + suffix.len());
            }
            changes.push((at..at + marker_len, format!("{marker}{suffix}")));
        }
    }
    let mut edit = build_edit(content, changes, range, reversed)?;
    if let Some(selection) = placeholder_selection {
        edit.selected_after = selection;
        edit.reversed = false;
    }
    Ok(edit)
}

fn is_inline(command: MarkdownCommand) -> bool {
    matches!(
        command,
        MarkdownCommand::Bold
            | MarkdownCommand::Italic
            | MarkdownCommand::Underline
            | MarkdownCommand::Strikethrough
            | MarkdownCommand::InlineCode
    )
}

fn mark_type(command: MarkdownCommand) -> Option<NyaMarkdownNodeType> {
    Some(match command {
        MarkdownCommand::Bold => NyaMarkdownNodeType::Bold,
        MarkdownCommand::Italic => NyaMarkdownNodeType::Italic,
        MarkdownCommand::Strikethrough => NyaMarkdownNodeType::Strikethrough,
        MarkdownCommand::InlineCode => NyaMarkdownNodeType::InlineCode,
        _ => return None,
    })
}

fn touches(node: &Range<usize>, range: &Range<usize>) -> bool {
    if range.is_empty() {
        node.start <= range.start && range.start < node.end
    } else {
        node.start < range.end && range.start < node.end
    }
}

fn contains(outer: &Range<usize>, inner: &Range<usize>) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

fn matching_mark<'a>(
    syntax: &'a NyaMarkdownSyntax,
    range: &Range<usize>,
    command: MarkdownCommand,
) -> Option<&'a NyaMarkdownNode> {
    let wanted = mark_type(command)?;
    syntax
        .nodes
        .iter()
        .filter(|node| {
            node.node_type == wanted
                && !node.marker_ranges.is_empty()
                && (node.source_range == *range
                    || node.content_range == *range
                    || normalized_code_content(syntax, node) == *range
                    || (range.is_empty() && contains(&node.content_range, range)))
        })
        .min_by_key(|node| node.source_range.len())
}

fn normalized_code_content(syntax: &NyaMarkdownSyntax, node: &NyaMarkdownNode) -> Range<usize> {
    if node.node_type == NyaMarkdownNodeType::InlineCode {
        let body = &syntax.source[node.content_range.clone()];
        // CommonMark removes one protecting space on each side, but preserves
        // a code span made entirely of spaces. These are delimiters we inserted
        // when the selected code begins or ends with a backtick.
        if body.len() >= 2
            && body.starts_with(' ')
            && body.ends_with(' ')
            && body.bytes().any(|byte| byte != b' ')
        {
            return node.content_range.start + 1..node.content_range.end - 1;
        }
    }
    node.content_range.clone()
}

fn underline_mark(content: &str, range: &Range<usize>) -> Option<[Range<usize>; 2]> {
    if content
        .get(range.clone())
        .is_some_and(|text| text.starts_with("<u>") && text.ends_with("</u>") && text.len() >= 7)
    {
        return Some([range.start..range.start + 3, range.end - 4..range.end]);
    }
    if range.is_empty() {
        let open = content[..range.start].rfind("<u>")?;
        let close = range.start + content[range.start..].find("</u>")?;
        if !content[open + 3..range.start].contains("</u>")
            && !content[range.start..close].contains("<u>")
        {
            return Some([open..open + 3, close..close + 4]);
        }
        return None;
    }
    let start = range.start.checked_sub(3)?;
    (content.get(start..range.start) == Some("<u>")
        && content.get(range.end..range.end + 4) == Some("</u>"))
    .then_some([start..range.start, range.end..range.end + 4])
}

fn unsafe_inline_overlap(
    content: &str,
    syntax: &NyaMarkdownSyntax,
    range: &Range<usize>,
    command: MarkdownCommand,
) -> bool {
    if matching_mark(syntax, range, command).is_some()
        || (command == MarkdownCommand::Underline && underline_mark(content, range).is_some())
    {
        return false;
    }
    syntax.nodes.iter().any(|node| {
        if !touches(&node.source_range, range) {
            return false;
        }
        if node.node_type == NyaMarkdownNodeType::Html {
            return true;
        }
        if mark_type(command) == Some(node.node_type) && !contains(range, &node.source_range) {
            return true;
        }
        matches!(
            node.node_type,
            NyaMarkdownNodeType::Bold
                | NyaMarkdownNodeType::Italic
                | NyaMarkdownNodeType::Strikethrough
                | NyaMarkdownNodeType::InlineCode
                | NyaMarkdownNodeType::Link
        ) && !contains(range, &node.source_range)
            && !contains(&node.content_range, range)
    })
}

fn protected_selection(
    syntax: &NyaMarkdownSyntax,
    range: &Range<usize>,
    command: MarkdownCommand,
) -> bool {
    syntax.nodes.iter().any(|node| {
        if !touches(&node.source_range, range) {
            return false;
        }
        match node.node_type {
            NyaMarkdownNodeType::CodeBlock => !matches!(command, MarkdownCommand::CodeBlock(_)),
            NyaMarkdownNodeType::InlineCode => {
                is_inline(command) && command != MarkdownCommand::InlineCode
            }
            NyaMarkdownNodeType::Html => command != MarkdownCommand::Underline,
            NyaMarkdownNodeType::Image => true,
            NyaMarkdownNodeType::Link => {
                !contains(&node.content_range, range) && !contains(range, &node.source_range)
            }
            NyaMarkdownNodeType::Table | NyaMarkdownNodeType::TableRow => !is_inline(command),
            _ => false,
        }
    })
}

fn command_active(
    content: &str,
    syntax: &NyaMarkdownSyntax,
    range: &Range<usize>,
    command: MarkdownCommand,
) -> bool {
    if is_inline(command) {
        return matching_mark(syntax, range, command).is_some()
            || (command == MarkdownCommand::Underline && underline_mark(content, range).is_some());
    }
    match command {
        MarkdownCommand::Heading(level) => syntax.nodes.iter().any(|node| {
            node.node_type == NyaMarkdownNodeType::Heading(level)
                && touches(&node.source_range, range)
        }),
        MarkdownCommand::Paragraph => !syntax.nodes.iter().any(|node| {
            matches!(node.node_type, NyaMarkdownNodeType::Heading(_))
                && touches(&node.source_range, range)
        }),
        MarkdownCommand::Quote => content
            .get(range.clone())
            .is_some_and(|line| line.trim_start().starts_with('>')),
        MarkdownCommand::Bullet | MarkdownCommand::Numbered | MarkdownCommand::Task => content
            .get(range.clone())
            .and_then(|line| list_marker(&line[container_prefix(line)..]))
            .is_some_and(|(kind, _)| kind == command),
        MarkdownCommand::CodeBlock(_) => syntax.nodes.iter().any(|node| {
            node.node_type == NyaMarkdownNodeType::CodeBlock && touches(&node.source_range, range)
        }),
        _ => false,
    }
}

fn inline_edit(
    content: &str,
    syntax: &NyaMarkdownSyntax,
    range: Range<usize>,
    reversed: bool,
    command: MarkdownCommand,
) -> Result<NyaDocumentEdit, MarkdownEditError> {
    if protected_selection(syntax, &range, command) {
        return Err(MarkdownEditError::UnsupportedSelection);
    }
    let units = inline_units(content, &range);
    let all_active = units
        .iter()
        .all(|unit| command_active(content, syntax, unit, command));
    let mut changes = Vec::new();
    for unit in &units {
        let mark = matching_mark(syntax, unit, command);
        let underline = (command == MarkdownCommand::Underline)
            .then(|| underline_mark(content, unit))
            .flatten();
        if let Some(node) = mark {
            if all_active {
                changes.extend(
                    node.marker_ranges
                        .iter()
                        .cloned()
                        .map(|range| (range, String::new())),
                );
                let inner = normalized_code_content(syntax, node);
                if inner != node.content_range {
                    changes.push((node.content_range.start..inner.start, String::new()));
                    changes.push((inner.end..node.content_range.end, String::new()));
                }
            }
            continue;
        }
        if let Some(markers) = underline {
            if all_active {
                changes.extend(markers.into_iter().map(|range| (range, String::new())));
            }
            continue;
        }
        // A partial boundary cannot be safely rewritten without a structural
        // rich-text edit. Keep the source untouched rather than guess.
        if unsafe_inline_overlap(content, syntax, unit, command) {
            return Err(MarkdownEditError::UnsupportedSelection);
        }
        let selected = &content[unit.clone()];
        let (before, after) = inline_delimiters(selected, command);
        if unit.is_empty() {
            let placeholder = if command == MarkdownCommand::InlineCode {
                t!("notes.formatCodePlaceholder")
            } else {
                t!("notes.formatTextPlaceholder")
            };
            let replacement = format!("{before}{placeholder}{after}");
            return Ok(NyaDocumentEdit {
                replace_range: unit.clone(),
                selected_after: unit.start + before.len()
                    ..unit.start + before.len() + placeholder.len(),
                replacement,
                reversed: false,
            });
        }
        changes.push((unit.start..unit.start, before));
        changes.push((unit.end..unit.end, after));
    }
    build_edit(content, changes, range, reversed)
}

fn inline_delimiters(selected: &str, command: MarkdownCommand) -> (String, String) {
    let delimiter = match command {
        MarkdownCommand::Bold => "**",
        MarkdownCommand::Italic => "*",
        MarkdownCommand::Strikethrough => "~~",
        MarkdownCommand::Underline => return ("<u>".to_string(), "</u>".to_string()),
        MarkdownCommand::InlineCode => {
            let fence = "`".repeat(longest_run(selected, b'`') + 1);
            let pad = selected.starts_with('`')
                || selected.ends_with('`')
                || (selected.starts_with(' ')
                    && selected.ends_with(' ')
                    && !selected.trim().is_empty());
            return if pad {
                (format!("{fence} "), format!(" {fence}"))
            } else {
                (fence.clone(), fence)
            };
        }
        _ => unreachable!("inline command"),
    };
    (delimiter.to_string(), delimiter.to_string())
}

fn code_block_edit(
    content: &str,
    syntax: &NyaMarkdownSyntax,
    range: Range<usize>,
    reversed: bool,
    language: &'static str,
) -> Result<NyaDocumentEdit, MarkdownEditError> {
    if language.contains(['\n', '\r', '`', '~']) {
        return Err(MarkdownEditError::UnsupportedSelection);
    }
    if let Some(node) = syntax.nodes.iter().find(|node| {
        node.node_type == NyaMarkdownNodeType::CodeBlock && touches(&node.source_range, &range)
    }) {
        if !range.is_empty() && !contains(&node.source_range, &range) {
            return Err(MarkdownEditError::UnsupportedSelection);
        }
        let raw = &content[node.source_range.clone()];
        let opening_end = raw.find('\n').unwrap_or(raw.len());
        let opening = raw[..opening_end].trim_end_matches('\r');
        let marker = *opening
            .as_bytes()
            .first()
            .ok_or(MarkdownEditError::UnsupportedSelection)?;
        if !matches!(marker, b'`' | b'~') {
            return Err(MarkdownEditError::UnsupportedSelection);
        }
        let count = opening.bytes().take_while(|byte| *byte == marker).count();
        if count < 3 {
            return Err(MarkdownEditError::UnsupportedSelection);
        }
        let info = &opening[count..];
        let leading_space = info.len() - info.trim_start().len();
        let language_start = node.source_range.start + count + leading_space;
        let language_end = language_start
            + info[leading_space..]
                .find(char::is_whitespace)
                .unwrap_or(info.len() - leading_space);
        return build_edit(
            content,
            vec![(language_start..language_end, language.to_string())],
            range,
            reversed,
        );
    }
    let lines = line_ranges(content, &range);
    let expanded = lines.first().map_or(range.start, |line| line.start)
        ..lines.last().map_or(range.end, |line| line.end);
    if protected_selection(syntax, &expanded, MarkdownCommand::CodeBlock(language)) {
        return Err(MarkdownEditError::UnsupportedSelection);
    }
    let selected = &content[expanded.clone()];
    let inner = if selected.is_empty() {
        t!("notes.formatCodePlaceholder").to_string()
    } else {
        selected.to_string()
    };
    let fence = "`".repeat(3.max(longest_run(&inner, b'`') + 1));
    let newline = newline_for(content);
    let before = format!("{fence}{language}{newline}");
    let replacement = format!("{before}{inner}{newline}{fence}");
    Ok(NyaDocumentEdit {
        replace_range: expanded.clone(),
        selected_after: expanded.start + before.len()..expanded.start + before.len() + inner.len(),
        replacement,
        reversed,
    })
}

fn longest_run(content: &str, marker: u8) -> usize {
    let mut longest = 0;
    let mut run = 0;
    for byte in content.bytes() {
        if byte == marker {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    longest
}

fn newline_for(content: &str) -> &str {
    if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

fn indentation(line: &str) -> usize {
    line.bytes()
        .take_while(|byte| matches!(byte, b' ' | b'\t'))
        .count()
}

fn container_prefix(line: &str) -> usize {
    let mut offset = indentation(line);
    while line[offset..].starts_with('>') {
        offset += 1;
        if line[offset..].starts_with(' ') {
            offset += 1;
        }
        offset += indentation(&line[offset..]);
    }
    offset
}

fn list_marker(line: &str) -> Option<(MarkdownCommand, usize)> {
    let marker = if line.starts_with(['-', '*', '+'])
        && line.as_bytes().get(1).is_some_and(u8::is_ascii_whitespace)
    {
        2
    } else {
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0
            || digits > 9
            || !line
                .as_bytes()
                .get(digits)
                .is_some_and(|byte| matches!(byte, b'.' | b')'))
            || !line
                .as_bytes()
                .get(digits + 1)
                .is_some_and(u8::is_ascii_whitespace)
        {
            return None;
        }
        digits + 2
    };
    let padding = indentation(&line[marker..]);
    let end = marker + padding;
    let rest = &line[end..];
    if rest.starts_with("[ ] ") || rest.starts_with("[x] ") || rest.starts_with("[X] ") {
        Some((MarkdownCommand::Task, end + 4))
    } else {
        Some((
            if line.as_bytes()[0].is_ascii_digit() {
                MarkdownCommand::Numbered
            } else {
                MarkdownCommand::Bullet
            },
            end,
        ))
    }
}

fn line_ranges(content: &str, range: &Range<usize>) -> Vec<Range<usize>> {
    let start = content[..range.start]
        .rfind('\n')
        .map_or(0, |offset| offset + 1);
    let end_probe = if !range.is_empty() && content[..range.end].ends_with('\n') {
        range.end - 1
    } else {
        range.end
    };
    let end = content[end_probe..]
        .find('\n')
        .map_or(content.len(), |offset| end_probe + offset);
    let mut result = Vec::new();
    let mut at = start;
    for line in content[start..end].split('\n') {
        let len = line.trim_end_matches('\r').len();
        result.push(at..at + len);
        at += line.len() + 1;
    }
    result
}

fn inline_units(content: &str, range: &Range<usize>) -> Vec<Range<usize>> {
    if range.is_empty() {
        return vec![range.clone()];
    }
    let mut result = Vec::new();
    let mut at = range.start;
    for part in content[range.clone()].split_inclusive('\n') {
        let trimmed = part.trim();
        if !trimmed.is_empty() {
            let start = at + part.len() - part.trim_start().len();
            result.push(start..start + trimmed.len());
        }
        at += part.len();
    }
    result
}

fn build_edit(
    content: &str,
    mut changes: Vec<(Range<usize>, String)>,
    selected: Range<usize>,
    reversed: bool,
) -> Result<NyaDocumentEdit, MarkdownEditError> {
    changes.retain(|(range, replacement)| content.get(range.clone()) != Some(replacement.as_str()));
    changes.sort_by_key(|(range, _)| (range.start, range.end));
    if changes
        .windows(2)
        .any(|pair| pair[0].0.end > pair[1].0.start)
    {
        return Err(MarkdownEditError::UnsupportedSelection);
    }
    let Some((first, _)) = changes.first() else {
        return Ok(NyaDocumentEdit {
            replace_range: selected.clone(),
            replacement: content[selected.clone()].to_string(),
            selected_after: selected,
            reversed,
        });
    };
    let range = first.start..changes.last().expect("nonempty changes").0.end;
    let map = |offset: usize, after_insertion: bool| {
        let mut shift = 0isize;
        for (change, replacement) in &changes {
            if offset < change.start || (offset == change.start && !after_insertion) {
                break;
            }
            if offset < change.end {
                return (change.start as isize + shift) as usize;
            }
            shift += replacement.len() as isize - change.len() as isize;
        }
        (offset as isize + shift).max(0) as usize
    };
    let selected_after = if selected.is_empty() {
        let at = map(selected.start, true);
        at..at
    } else {
        map(selected.start, true)..map(selected.end, false)
    };
    let mut replacement = String::new();
    let mut at = range.start;
    for (change, text) in changes {
        replacement.push_str(&content[at..change.start]);
        replacement.push_str(&text);
        at = change.end;
    }
    replacement.push_str(&content[at..range.end]);
    Ok(NyaDocumentEdit {
        replace_range: range,
        replacement,
        selected_after,
        reversed,
    })
}

#[cfg(test)]
mod tests;
