//! App-owned Markdown source contracts; renderer nodes stay behind this boundary.

use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
    sync::Arc,
};

use gpui::{App, Bounds, Pixels, SharedString, Window};
use gpui_base::text::{MarkdownConstruct, MarkdownSourceSnapshot};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NyaMarkdownNodeType {
    Paragraph,
    Heading(u8),
    Bold,
    Italic,
    Strikethrough,
    InlineCode,
    CodeBlock,
    Blockquote,
    BulletItem,
    OrderedItem,
    TaskItem,
    Link,
    Image,
    Html,
    Table,
    TableRow,
    Rule,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NyaMarkdownNode {
    pub node_type: NyaMarkdownNodeType,
    pub source_range: Range<usize>,
    pub content_range: Range<usize>,
    pub marker_ranges: Vec<Range<usize>>,
    pub parent: Option<usize>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct NyaMarkdownHeading {
    pub level: u8,
    pub label: SharedString,
    pub slug: SharedString,
    pub source_range: Range<usize>,
}

#[derive(Clone)]
pub struct NyaMarkdownSyntax {
    pub token: u64,
    pub source: Arc<str>,
    pub nodes: Arc<[NyaMarkdownNode]>,
    pub headings: Arc<[NyaMarkdownHeading]>,
}

impl std::fmt::Debug for NyaMarkdownSyntax {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NyaMarkdownSyntax")
            .field("token", &self.token)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NyaMarkdownBlockBounds {
    pub source_range: Range<usize>,
    /// Window coordinates, including the current parent scroll offset.
    pub bounds: Bounds<Pixels>,
}

#[derive(Clone)]
pub struct NyaMarkdownLayout {
    pub token: u64,
    pub view_id: u64,
    pub source: Arc<str>,
    pub bounds: Bounds<Pixels>,
    pub blocks: Arc<[NyaMarkdownBlockBounds]>,
}

pub type NyaMarkdownLayoutHandler = Rc<dyn Fn(NyaMarkdownLayout, &mut Window, &mut App)>;
pub type NyaMarkdownFragmentHandler =
    Arc<dyn Fn(SharedString, &mut Window, &mut App) + Send + Sync>;

#[derive(Clone, Default)]
pub(crate) struct NavigationState {
    pub(crate) enabled: Rc<Cell<bool>>,
    cache: Rc<RefCell<Option<NyaMarkdownSyntax>>>,
}

impl NavigationState {
    pub(crate) fn syntax(&self, snapshot: &MarkdownSourceSnapshot) -> NyaMarkdownSyntax {
        if let Some(syntax) = self.cache.borrow().as_ref()
            && syntax.token == snapshot.token()
        {
            return syntax.clone();
        }
        let mut slugs = std::collections::HashSet::new();
        let headings = snapshot
            .headings()
            .iter()
            .map(|heading| {
                let base = heading_slug(heading.label());
                let mut slug = base.clone();
                let mut duplicate = 0;
                while !slugs.insert(slug.clone()) {
                    duplicate += 1;
                    slug = format!("{base}-{duplicate}");
                }
                NyaMarkdownHeading {
                    level: heading.level(),
                    label: heading.label().clone(),
                    slug: slug.into(),
                    source_range: heading.source_range(),
                }
            })
            .collect::<Vec<_>>();
        let nodes = snapshot
            .nodes()
            .iter()
            .map(|node| NyaMarkdownNode {
                node_type: match node.construct() {
                    MarkdownConstruct::Paragraph => NyaMarkdownNodeType::Paragraph,
                    MarkdownConstruct::Heading(level) => NyaMarkdownNodeType::Heading(level),
                    MarkdownConstruct::Bold => NyaMarkdownNodeType::Bold,
                    MarkdownConstruct::Italic => NyaMarkdownNodeType::Italic,
                    MarkdownConstruct::Strikethrough => NyaMarkdownNodeType::Strikethrough,
                    MarkdownConstruct::InlineCode => NyaMarkdownNodeType::InlineCode,
                    MarkdownConstruct::CodeBlock => NyaMarkdownNodeType::CodeBlock,
                    MarkdownConstruct::Blockquote => NyaMarkdownNodeType::Blockquote,
                    MarkdownConstruct::BulletItem => NyaMarkdownNodeType::BulletItem,
                    MarkdownConstruct::OrderedItem => NyaMarkdownNodeType::OrderedItem,
                    MarkdownConstruct::TaskItem => NyaMarkdownNodeType::TaskItem,
                    MarkdownConstruct::Link => NyaMarkdownNodeType::Link,
                    MarkdownConstruct::Image => NyaMarkdownNodeType::Image,
                    MarkdownConstruct::Html => NyaMarkdownNodeType::Html,
                    MarkdownConstruct::Table => NyaMarkdownNodeType::Table,
                    MarkdownConstruct::TableRow => NyaMarkdownNodeType::TableRow,
                    MarkdownConstruct::Rule => NyaMarkdownNodeType::Rule,
                    _ => NyaMarkdownNodeType::Other,
                },
                source_range: node.source_range(),
                content_range: node.content_range(),
                marker_ranges: node.marker_ranges().to_vec(),
                parent: node.parent(),
            })
            .collect::<Vec<_>>();
        let syntax = NyaMarkdownSyntax {
            token: snapshot.token(),
            source: Arc::from(snapshot.source()),
            nodes: nodes.into(),
            headings: headings.into(),
        };
        *self.cache.borrow_mut() = Some(syntax.clone());
        syntax
    }
}

/// Stable Unicode heading fragments; duplicate suffixes are assigned in document order.
pub fn heading_slug(label: &str) -> String {
    label
        .trim()
        .to_lowercase()
        .chars()
        .filter_map(|ch| {
            if ch.is_whitespace() {
                Some('-')
            } else if ch.is_alphanumeric() || ch == '-' || ch == '_' {
                Some(ch)
            } else {
                None
            }
        })
        .collect()
}

impl NyaMarkdownSyntax {
    pub fn heading_for_fragment(&self, fragment: &str) -> Option<&NyaMarkdownHeading> {
        let fragment = fragment.strip_prefix('#').unwrap_or(fragment);
        let decoded = percent_encoding::percent_decode_str(fragment)
            .decode_utf8()
            .ok()?;
        self.headings
            .iter()
            .find(|heading| heading.slug.as_ref() == decoded.as_ref())
    }
}
