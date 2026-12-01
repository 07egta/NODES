//! Path masks for the Split Tree node: a mask such as `{0;*;2}` picks branches by their path.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! Each `;`-separated part is either a branch index or `*` (any index). A mask matches only
//! paths with the same number of indices. This is NODES' own reading of the idea of a path
//! mask (public descriptions only); it is not checked against Grasshopper output yet.
use crate::model::Tree;

/// Longest mask text accepted (characters). Longer text is rejected before parsing.
const MAX_MASK_TEXT: usize = 1024;
/// Most parts in one mask, so a hostile mask cannot allocate without limit.
const MAX_MASK_PARTS: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaskPart {
    Any,
    Index(u32),
}

/// Parse a mask such as `{0;*}`. Blank text, a missing brace or a non-index part is an error.
pub fn parse_mask(text: &str) -> Result<Vec<MaskPart>, String> {
    if text.len() > MAX_MASK_TEXT {
        return Err("パスのマスクが長すぎます。".into());
    }
    let inner = text
        .trim()
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .ok_or("マスクは {0;1} や {0;*} の形で書いてください。")?;
    let mut parts = Vec::new();
    for raw in inner.split(';') {
        if parts.len() >= MAX_MASK_PARTS {
            return Err("マスクの段数が多すぎます。".into());
        }
        let raw = raw.trim();
        parts.push(if raw == "*" {
            MaskPart::Any
        } else {
            MaskPart::Index(
                raw.parse::<u32>()
                    .map_err(|_| "マスクには 0 以上の番号か * だけを使えます。")?,
            )
        });
    }
    if parts.is_empty() {
        return Err("マスクが空です。".into());
    }
    Ok(parts)
}

/// True when the path has the mask's length and every index agrees (or the mask has `*`).
pub fn matches(mask: &[MaskPart], path: &[u32]) -> bool {
    mask.len() == path.len()
        && mask.iter().zip(path).all(|(part, index)| match part {
            MaskPart::Any => true,
            MaskPart::Index(want) => want == index,
        })
}

/// Keep the branches whose path matches (`side` 0) or does not match (`side` 1).
/// Paths and the order of the branches are kept as they are.
pub fn split_tree(tree: &Tree, mask_text: &str, side: usize) -> Result<Tree, String> {
    let mask = parse_mask(mask_text)?;
    let want_match = side == 0;
    let branches = tree
        .branches
        .iter()
        .filter(|(path, _)| matches(&mask, path) == want_match)
        .map(|(path, values)| (path.clone(), values.clone()))
        .collect();
    Ok(Tree { branches })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Value;

    fn tree(paths: &[&[u32]]) -> Tree {
        Tree {
            branches: paths
                .iter()
                .map(|p| (p.to_vec(), vec![Value::Number(p.len() as f64)]))
                .collect(),
        }
    }

    #[test]
    fn parses_indices_and_wildcards() {
        assert_eq!(
            parse_mask("{0; *;2}"),
            Ok(vec![MaskPart::Index(0), MaskPart::Any, MaskPart::Index(2)])
        );
        assert!(parse_mask("0;1").is_err());
        assert!(parse_mask("{}").is_err());
        assert!(parse_mask("{-1}").is_err());
        assert!(parse_mask("{a}").is_err());
        assert!(parse_mask(&format!("{{{}}}", vec!["0"; 65].join(";"))).is_err());
    }

    #[test]
    fn match_needs_equal_depth() {
        let m = parse_mask("{0;*}").unwrap();
        assert!(matches(&m, &[0, 5]));
        assert!(!matches(&m, &[1, 5]));
        assert!(!matches(&m, &[0]));
        assert!(!matches(&m, &[0, 5, 1]));
    }

    #[test]
    fn split_keeps_paths_and_splits_both_ways() {
        let t = tree(&[&[0, 0], &[0, 1], &[1, 0], &[2]]);
        let hit = split_tree(&t, "{0;*}", 0).unwrap();
        assert_eq!(
            hit.branches.keys().cloned().collect::<Vec<_>>(),
            vec![vec![0, 0], vec![0, 1]]
        );
        let rest = split_tree(&t, "{0;*}", 1).unwrap();
        assert_eq!(
            rest.branches.keys().cloned().collect::<Vec<_>>(),
            vec![vec![1, 0], vec![2]]
        );
        assert_eq!(hit.branches.len() + rest.branches.len(), t.branches.len());
    }

    #[test]
    fn bad_mask_is_an_error_not_an_empty_result() {
        assert!(split_tree(&tree(&[&[0]]), "", 0).is_err());
    }
}
