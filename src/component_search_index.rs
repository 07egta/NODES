//! Lossless candidate selection for normalized component search fields.
//! The index is a read-only projection of the registry, never a registry itself.
//! Short tokens require a literal substring; longer tokens may be subsequences.
//! Postings are necessary conditions, not relevance scores.

use super::{MIN_FUZZY_CHARS, SearchEntry};
use std::collections::BTreeMap;

pub(super) struct SearchCatalog<K> {
    entries: Vec<(K, SearchEntry)>,
    positions: BTreeMap<K, usize>,
    characters: BTreeMap<char, Vec<usize>>,
    bigrams: BTreeMap<(char, char), Vec<usize>>,
}

fn insert_posting<T: Ord>(map: &mut BTreeMap<T, Vec<usize>>, key: T, id: usize) {
    let posting = map.entry(key).or_default();
    // Entries arrive in increasing ID order. Deduplicate across fields in O(1).
    if posting.last().copied() != Some(id) {
        posting.push(id);
    }
}

impl<K: Copy + Ord> SearchCatalog<K> {
    pub(super) fn new(entries: impl IntoIterator<Item = (K, SearchEntry)>) -> Self {
        let entries: Vec<_> = entries.into_iter().collect();
        let mut positions = BTreeMap::new();
        let mut characters = BTreeMap::new();
        let mut bigrams = BTreeMap::new();
        for (id, (key, entry)) in entries.iter().enumerate() {
            positions.insert(*key, id);
            for field in [
                &entry.label,
                &entry.keywords,
                &entry.category,
                &entry.gh,
                &entry.english,
                &entry.discovery,
            ] {
                let mut previous = None;
                for c in field.chars() {
                    insert_posting(&mut characters, c, id);
                    if let Some(p) = previous {
                        insert_posting(&mut bigrams, (p, c), id);
                    }
                    previous = Some(c);
                }
            }
        }
        Self {
            entries,
            positions,
            characters,
            bigrams,
        }
    }

    pub(super) fn get(&self, key: &K) -> Option<&SearchEntry> {
        self.positions.get(key).map(|&id| &self.entries[id].1)
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    /// Return all matching IDs and their exact legacy text scores.
    /// A fuzzy token must contain every query character somewhere in its
    /// matching field; intersecting field-union postings is conservative.
    /// Adjacent bigrams are required only when fuzzy matching is disabled.
    pub(super) fn matches(&self, tokens: &[String]) -> BTreeMap<K, i32> {
        let mut required: Vec<&[usize]> = Vec::new();
        for token in tokens {
            let count = token.chars().count();
            if count == 2 && count < MIN_FUZZY_CHARS {
                let mut chars = token.chars();
                let (Some(a), Some(b)) = (chars.next(), chars.next()) else {
                    continue;
                };
                let Some(ids) = self.bigrams.get(&(a, b)) else {
                    return BTreeMap::new();
                };
                required.push(ids);
            } else {
                for c in token.chars() {
                    let Some(ids) = self.characters.get(&c) else {
                        return BTreeMap::new();
                    };
                    required.push(ids);
                }
            }
        }
        // Iterate only the rarest posting, intersecting other sorted postings
        // without allocating intermediate candidate sets. No fuzzy false
        // negatives: order, repetition and field boundaries are checked below.
        required.sort_unstable_by_key(|ids| ids.len());
        let mut matches = BTreeMap::new();
        if let Some((first, rest)) = required.split_first() {
            for &id in *first {
                if rest.iter().all(|ids| ids.binary_search(&id).is_ok()) {
                    let (key, entry) = &self.entries[id];
                    if let Some(score) = entry.score_tokens(tokens) {
                        matches.insert(*key, score);
                    }
                }
            }
        } else {
            // Empty query (or empty token) imposes no character constraint.
            for (key, entry) in &self.entries {
                if let Some(score) = entry.score_tokens(tokens) {
                    matches.insert(*key, score);
                }
            }
        }
        matches
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_polish::{NodeKind, normalize};

    fn synthetic_catalog(size: usize) -> SearchCatalog<usize> {
        let kinds = NodeKind::all();
        SearchCatalog::new((0..size).map(|id| {
            let mut entry = SearchEntry::new(kinds[id % kinds.len()]);
            entry.english.push_str(&format!(" componentid{id:05}"));
            entry.keywords.push_str(&format!(" synthetic{id:05}"));
            (id, entry)
        }))
    }

    fn tokens(query: &str) -> Vec<String> {
        normalize(query)
            .split_whitespace()
            .map(str::to_owned)
            .collect()
    }

    fn scan(catalog: &SearchCatalog<usize>, tokens: &[String]) -> BTreeMap<usize, i32> {
        catalog
            .entries
            .iter()
            .filter_map(|(id, entry)| entry.score_tokens(tokens).map(|score| (*id, score)))
            .collect()
    }

    const QUERIES: &[&str] = &[
        "m",
        "me",
        "mesh",
        "mesh weld",
        "twst",
        "twwst",
        "円",
        "ボロノイ",
        "データ処理",
        "ＮＵＲＢＳ",
        "componentid11999",
        "synthetic00042 mesh",
        "zzzz",
        "不存在💫",
        "00",
        "111",
        "",
    ];

    #[test]
    fn synthetic_twelve_thousand_components_match_full_scan() {
        let catalog = synthetic_catalog(12_000);
        assert_eq!(catalog.len(), 12_000);
        for query in QUERIES {
            let tokens = tokens(query);
            assert_eq!(
                catalog.matches(&tokens),
                scan(&catalog, &tokens),
                "query: {query}"
            );
        }
    }

    #[test]
    fn fuzzy_repetition_and_cross_field_postings_are_only_candidates() {
        let entry = SearchEntry {
            label: "abc".into(),
            keywords: "def".into(),
            category: "ghi".into(),
            gh: "jkl".into(),
            english: "mno pqr".into(),
            discovery: "stu".into(),
        };
        let catalog = SearchCatalog::new([(0, entry)]);
        for (query, expected) in [
            ("ab", true),
            ("ac", false),
            ("abc", true),
            ("aaa", false),
            ("adg", false),
            ("nop", false),
            ("npq", false),
            ("no", true),
            ("pqr", true),
            ("stu", true),
            ("ab def", true),
        ] {
            assert_eq!(
                !catalog.matches(&tokens(query)).is_empty(),
                expected,
                "{query}"
            );
        }
    }

    #[test]
    #[ignore = "manual release-mode comparison; timing depends on machine"]
    fn component_index_12k_benchmark() {
        use std::hint::black_box;
        use std::time::Instant;

        let start = Instant::now();
        let catalog = synthetic_catalog(12_000);
        eprintln!("catalog=12000 build_us={}", start.elapsed().as_micros());
        let queries: Vec<_> = QUERIES.iter().map(|q| tokens(q)).collect();
        let mut full = Vec::new();
        let mut indexed = Vec::new();

        for (i, query) in queries.iter().enumerate() {
            assert_eq!(catalog.matches(query), scan(&catalog, query));
            let mut before = Vec::new();
            let mut after = Vec::new();
            for repeat in 0..30 {
                // Alternate order to reduce systematic cache-warming bias.
                let measure = |use_index: bool| {
                    let start = Instant::now();
                    let result = if use_index {
                        catalog.matches(black_box(query))
                    } else {
                        scan(&catalog, black_box(query))
                    };
                    black_box(result);
                    start.elapsed().as_micros()
                };
                let (old, new) = if repeat % 2 == 0 {
                    (measure(false), measure(true))
                } else {
                    let new = measure(true);
                    (measure(false), new)
                };
                before.push(old);
                after.push(new);
            }
            before.sort_unstable();
            after.sort_unstable();
            eprintln!(
                "query={:?} scan_p95_us={} indexed_p95_us={} indexed_max_us={}",
                QUERIES[i], before[28], after[28], after[29]
            );
            full.extend(before);
            indexed.extend(after);
        }
        for (name, mut samples) in [("scan", full), ("indexed", indexed)] {
            samples.sort_unstable();
            eprintln!(
                "{name} samples={} p50_us={} p95_us={} max_us={}",
                samples.len(),
                samples[samples.len() / 2],
                samples[samples.len() * 95 / 100],
                samples.last().copied().unwrap_or_default()
            );
        }
    }
}
