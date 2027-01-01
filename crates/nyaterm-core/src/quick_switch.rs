//! Field-aware quick switch matching. Names remain fuzzy, while network addresses
//! and ports are matched within their own fields rather than across display text.
use std::net::{IpAddr, Ipv4Addr};

use crate::completion::matching::TextMatcher;

pub struct QuickSwitchSearchRecord<'a> {
    pub title: &'a str,
    pub subtitle: &'a str,
    pub detail: Option<&'a str>,
    pub endpoint: Option<(&'a str, u16)>,
    pub active: bool,
}

const RESULT_LIMIT: usize = 50;

#[derive(Debug)]
enum SearchTerm {
    Text(String),
    Numeric(String),
    DottedAddress(String),
    Port(u16),
}

#[derive(Default)]
pub struct QuickSwitchSearchIndex {
    fields: Vec<SearchFields>,
}

struct SearchFields {
    active: bool,
    original_title: String,
    title: String,
    subtitle: String,
    detail: Option<String>,
    endpoint: Option<(String, u16)>,
    ipv4_digits: Option<String>,
    address: Option<IpAddr>,
}

impl QuickSwitchSearchIndex {
    pub fn new(items: &[QuickSwitchSearchRecord<'_>]) -> Self {
        let fields = items
            .iter()
            .map(|item| {
                let endpoint = item.endpoint;
                SearchFields {
                    active: item.active,
                    original_title: item.title.to_owned(),
                    title: item.title.to_lowercase(),
                    subtitle: item.subtitle.to_lowercase(),
                    detail: item.detail.map(str::to_lowercase),
                    endpoint: endpoint.map(|(host, port)| (host.to_lowercase(), port)),
                    ipv4_digits: endpoint.and_then(|(host, _)| {
                        host.parse::<Ipv4Addr>()
                            .ok()
                            .map(|_| host.chars().filter(char::is_ascii_digit).collect())
                    }),
                    address: endpoint.and_then(|(host, _)| {
                        host.trim_start_matches('[')
                            .trim_end_matches(']')
                            .parse()
                            .ok()
                    }),
                }
            })
            .collect();
        Self { fields }
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    pub fn search(&self, query: &str) -> Vec<usize> {
        self.search_with_saved(&Self::default(), query)
    }

    /// Rank live sessions and saved connections together. Positions refer to
    /// their concatenation, so replacing either index preserves global ties.
    pub fn search_with_saved(&self, saved: &Self, query: &str) -> Vec<usize> {
        let items = self.fields.iter().chain(&saved.fields);
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return (0..self.fields.len() + saved.fields.len())
                .take(RESULT_LIMIT)
                .collect();
        }

        // Whitespace-separated terms are ANDed. Split "host:port" into separate
        // address and port constraints, but do not mistake bare IPv6 for a port.
        let terms = parse_terms(&query);
        let mut matched = items
            .enumerate()
            .map(|(index, item)| (0_u32, item, index))
            .collect::<Vec<_>>();
        let mut matcher = None;
        for term in &terms {
            // Terms are ANDed. Only surviving positions need a score for
            // subsequent terms. No display strings or highlights are needed.
            let mut fuzzy = match term {
                SearchTerm::Text(text) if !text.bytes().any(|ch| ch.is_ascii_digit()) => {
                    let matcher = matcher.get_or_insert_with(TextMatcher::default);
                    matcher.set_query(text);
                    Some(matcher)
                }
                _ => None,
            };
            matched.retain_mut(|(score, item, _)| {
                let term_score = score_term(item, term, fuzzy.as_deref_mut());
                *score = score.saturating_add(term_score);
                term_score != 0
            });
            if matched.is_empty() {
                break;
            }
        }

        // Catalog positions give a total order, including ties at the cutoff.
        let rank = |left: &(u32, &SearchFields, usize), right: &(u32, &SearchFields, usize)| {
            right
                .0
                .cmp(&left.0)
                .then(right.1.active.cmp(&left.1.active))
                .then(left.2.cmp(&right.2))
        };
        if matched.len() > RESULT_LIMIT {
            matched.select_nth_unstable_by(RESULT_LIMIT, rank);
            matched.truncate(RESULT_LIMIT);
        }
        matched.sort_unstable_by(rank);
        matched.into_iter().map(|(_, _, index)| index).collect()
    }
}
fn parse_terms(query: &str) -> Vec<SearchTerm> {
    let mut terms = Vec::new();
    for word in query.split_whitespace() {
        if let Some((host, port_text)) = word.rsplit_once(':') {
            let host = host.trim_start_matches('[').trim_end_matches(']');
            if !host.is_empty()
                && (host.contains('.') || word.starts_with('['))
                && let Ok(port) = port_text.parse::<u16>()
            {
                terms.push(classify_term(host));
                terms.push(SearchTerm::Port(port));
                continue;
            }
        }
        terms.push(classify_term(word));
    }
    terms
}

fn classify_term(word: &str) -> SearchTerm {
    if let Some(port) = word
        .strip_prefix(':')
        .and_then(|text| text.parse::<u16>().ok())
    {
        return SearchTerm::Port(port);
    }
    if word.bytes().all(|ch| ch.is_ascii_digit()) {
        return SearchTerm::Numeric(word.to_owned());
    }
    if word.contains('.') && word.bytes().all(|ch| ch.is_ascii_digit() || ch == b'.') {
        return SearchTerm::DottedAddress(word.to_owned());
    }
    SearchTerm::Text(word.to_owned())
}

fn score_term(fields: &SearchFields, term: &SearchTerm, fuzzy: Option<&mut TextMatcher>) -> u32 {
    let title = &fields.title;
    let endpoint = fields
        .endpoint
        .as_ref()
        .map(|(host, port)| (host.as_str(), *port));
    match term {
        SearchTerm::Port(port) => u32::from(endpoint.is_some_and(|(_, p)| p == *port)) * 900,
        SearchTerm::DottedAddress(query) => {
            let address_score = endpoint
                .map(|(host, _)| match_string(host, query, 950, 800, 650))
                .unwrap_or(0);
            address_score.max(match_string(title, query, 600, 550, 500))
        }
        SearchTerm::Numeric(query) => {
            let name_score = match_string(title, query, 1000, 850, 700);
            let endpoint_score = endpoint
                .map(|(host, port)| {
                    let host_score = match &fields.ipv4_digits {
                        Some(digits) => u32::from(digits.contains(query)) * 650,
                        None => u32::from(host.contains(query)) * 550,
                    };
                    host_score.max(u32::from(query.parse::<u16>().ok() == Some(port)) * 720)
                })
                .unwrap_or(0);
            name_score.max(endpoint_score)
        }
        SearchTerm::Text(query) => {
            let name_score = match_string(title, query, 1000, 850, 700);
            let host_score = endpoint
                .map(|(host, _)| {
                    let parsed_query = query.parse::<IpAddr>().ok();
                    let canonical_score =
                        if parsed_query.is_some() && parsed_query == fields.address {
                            950
                        } else {
                            0
                        };
                    canonical_score.max(match_string(host, query, 950, 800, 650))
                })
                .unwrap_or(0);
            // A literal name or host match always beats the capped fuzzy score.
            if name_score > 0 || host_score > 0 {
                return name_score.max(host_score);
            }
            let subtitle_score = u32::from(fields.subtitle.contains(query)) * 180;
            let detail_score = u32::from(
                fields
                    .detail
                    .as_ref()
                    .is_some_and(|detail| detail.contains(query)),
            ) * 160;
            let fuzzy_score = fuzzy
                .and_then(|matcher| matcher.score(&fields.original_title))
                .map(|score| 200 + score.min(180))
                .unwrap_or(0);
            subtitle_score.max(detail_score).max(fuzzy_score)
        }
    }
}

fn match_string(text: &str, query: &str, exact: u32, prefix: u32, substring: u32) -> u32 {
    if text == query {
        exact
    } else if text.starts_with(query) {
        prefix
    } else if text.contains(query) {
        substring
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::{QuickSwitchSearchIndex, QuickSwitchSearchRecord};

    #[test]
    fn independent_catalogs_apply_one_limit_and_one_relevance_order() {
        let mut records = (0..105)
            .map(|i| QuickSwitchSearchRecord {
                title: "Production",
                subtitle: "Remote",
                detail: None,
                endpoint: Some(("203.0.113.1", 22)),
                active: i == 73,
            })
            .collect::<Vec<_>>();
        records[104].title = "Prod";
        let combined = QuickSwitchSearchIndex::new(&records);
        for split in [0, 1, 48, 50, 97, records.len()] {
            let sessions = QuickSwitchSearchIndex::new(&records[..split]);
            let saved = QuickSwitchSearchIndex::new(&records[split..]);
            for query in ["", "prod", "prd remote", "203.0.113.1:22", ":80"] {
                assert_eq!(
                    sessions.search_with_saved(&saved, query),
                    combined.search(query)
                );
            }
        }
        assert_eq!(&combined.search("prod")[..2], &[104, 73]);
    }

    #[test]
    fn cutoff_preserves_ties_and_a_late_active_candidate() {
        let rows = (0..10_000)
            .map(|i| QuickSwitchSearchRecord {
                title: "Development Server",
                subtitle: "Team",
                detail: None,
                endpoint: None,
                active: i == 9_999,
            })
            .collect::<Vec<_>>();
        let index = QuickSwitchSearchIndex::new(&rows);
        let expected = std::iter::once(9_999).chain(0..49).collect::<Vec<_>>();
        assert_eq!(index.search("dvsr team"), expected);
        assert_eq!(index.search("server"), expected);
        assert_eq!(index.search(""), (0..50).collect::<Vec<_>>());
    }

    #[test]
    fn fuzzy_scores_preserve_original_case_unicode_and_mixed_digit_rules() {
        let rows = ["Dépôt Central 15", "dptc15", "部署节点", "other"].map(|title| {
            QuickSwitchSearchRecord {
                title,
                subtitle: "",
                detail: Some("team"),
                endpoint: None,
                active: false,
            }
        });
        let index = QuickSwitchSearchIndex::new(&rows);
        assert_eq!(index.search("dptc team"), [1, 0]);
        assert_eq!(index.search("dptc15"), [1]);
        assert_eq!(index.search("部点"), [2]);
        assert_eq!(index.search("team dptc"), [1, 0]);
    }

    #[test]
    fn search_returns_original_positions_and_breaks_ties_by_activity() {
        let records = [false, true, false].map(|active| QuickSwitchSearchRecord {
            title: "server",
            subtitle: "",
            detail: None,
            endpoint: Some(("10.0.0.1", 22)),
            active,
        });
        let index = QuickSwitchSearchIndex::new(&records);
        assert_eq!(index.search("server 10.0.0.1:22"), [1, 0, 2]);
        assert_eq!(index.search(""), [0, 1, 2]);
        assert!(index.search("port:23").is_empty());
    }
}
