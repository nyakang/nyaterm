//! Field-aware quick switch matching. Names remain fuzzy, while network addresses
//! and ports are matched within their own fields rather than across display text.
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};

use crate::fuzzy_search_items;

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
    titles: Vec<(String, String)>,
}

struct SearchFields {
    active: bool,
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
        let titles = items
            .iter()
            .enumerate()
            .map(|(index, item)| (item.title.to_string(), index.to_string()))
            .collect();
        Self { fields, titles }
    }

    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    pub fn search(&self, query: &str) -> Vec<usize> {
        let items = &self.fields;
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return (0..items.len()).take(RESULT_LIMIT).collect();
        }

        // Whitespace-separated terms are ANDed. Split "host:port" into separate
        // address and port constraints, but do not mistake bare IPv6 for a port.
        let terms = parse_terms(&query);
        let title_refs = self
            .titles
            .iter()
            .map(|(title, id)| (title.as_str(), id.as_str()))
            .collect::<Vec<_>>();

        // Keep the existing fuzzy implementation for names only. Each token is
        // scored independently so a match cannot jump across unrelated fields.
        let fuzzy_scores = terms
            .iter()
            .map(|term| match term {
                SearchTerm::Text(text) => fuzzy_search_items(
                    &title_refs,
                    text,
                    "sessionQuickSwitcher",
                    items.len(),
                    None,
                    None,
                )
                .into_iter()
                .filter_map(|result| {
                    result
                        .command
                        .parse::<usize>()
                        .ok()
                        .map(|index| (index, result.score))
                })
                .collect::<HashMap<_, _>>(),
                _ => HashMap::new(),
            })
            .collect::<Vec<_>>();

        let mut matched = items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let mut score = 0_u32;
                for (term, fuzzy) in terms.iter().zip(&fuzzy_scores) {
                    let term_score =
                        score_term(&self.fields[index], term, fuzzy.get(&index).copied());
                    if term_score == 0 {
                        return None;
                    }
                    score = score.saturating_add(term_score);
                }
                Some((score, item.active, index))
            })
            .collect::<Vec<_>>();

        // Relevance precedes active status; original catalog order breaks ties.
        matched.sort_by(|left, right| {
            right
                .0
                .cmp(&left.0)
                .then(right.1.cmp(&left.1))
                .then(left.2.cmp(&right.2))
        });
        matched
            .into_iter()
            .take(RESULT_LIMIT)
            .map(|(_, _, index)| index)
            .collect()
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

fn score_term(fields: &SearchFields, term: &SearchTerm, fuzzy: Option<u32>) -> u32 {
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
            let subtitle_score = u32::from(fields.subtitle.contains(query)) * 180;
            let detail_score = u32::from(
                fields
                    .detail
                    .as_ref()
                    .is_some_and(|detail| detail.contains(query)),
            ) * 160;
            // A mixed name/number query must not fuzzy-match scattered digits.
            let fuzzy_score = if query.bytes().any(|ch| ch.is_ascii_digit()) {
                0
            } else {
                fuzzy.map(|score| 200 + score.min(180)).unwrap_or(0)
            };
            name_score
                .max(host_score)
                .max(subtitle_score)
                .max(detail_score)
                .max(fuzzy_score)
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
