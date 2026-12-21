//! Path masks for the Split Tree node: a mask such as `{0;*;2}` picks branches by their path.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! Each `;`-separated part is either a branch index or `*` (any index). A mask matches only
//! paths with the same number of indices. The opt-in `GH1:` prefixes enable a path-only
//! subset with variable-depth `*` and single-index `?`. This is NODES' own reading of a path
//! mask (public descriptions only); it is not checked against Grasshopper output yet.
use crate::data_tree::{MAX_DEPTH, validate_path};
use crate::model::Tree;

/// Longest mask text accepted in UTF-8 bytes. Longer text is rejected before parsing.
const MAX_MASK_TEXT: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaskPart {
    Any,
    Index(u32),
}

/// Parse a mask such as `{0;*}` within the same depth and index bounds as tree paths.
/// Blank text, a missing brace or a non-index part is an error.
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
        if parts.len() >= MAX_DEPTH {
            return Err("マスクの段数が多すぎます。".into());
        }
        let raw = raw.trim();
        parts.push(if raw == "*" {
            MaskPart::Any
        } else {
            // Keep the existing unsigned-token syntax (including leading zeros
            // and +, but not -0). Validate the literal as a one-index path.
            let index = raw
                .parse::<u32>()
                .map_err(|_| "マスクには 0 以上の番号か * だけを使えます。")?;
            validate_path(&[index]).map_err(|err| format!("マスクの番号: {err}"))?;
            MaskPart::Index(index)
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExtendedPart {
    Depth,
    Index(MaskPart),
}

// The explicit prefix opts in to zero-or-more `*` and exactly-one `?`.
// This is the path-only subset, not Grasshopper item selectors or ranges.
fn parse_gh1(text: &str) -> Result<Vec<ExtendedPart>, String> {
    let inner = text
        .trim()
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .ok_or("マスクは GH1:{0;*;?} の形で書いてください。")?;
    let mut parts = Vec::new();
    for raw in inner.split(';') {
        if parts.len() >= MAX_DEPTH {
            return Err("マスクの段数が多すぎます。".into());
        }
        parts.push(match raw.trim() {
            "*" => ExtendedPart::Depth,
            "?" => ExtendedPart::Index(MaskPart::Any),
            raw => {
                let index = raw
                    .parse::<u32>()
                    .map_err(|_| "GH1 マスクには番号、*、? が使えます。")?;
                validate_path(&[index]).map_err(|err| format!("マスクの番号: {err}"))?;
                ExtendedPart::Index(MaskPart::Index(index))
            }
        });
    }
    Ok(parts)
}

// `reachable[i]` tracks whether the previous pattern parts consumed exactly i indices.
fn matches_gh1(mask: &[ExtendedPart], path: &[u32]) -> bool {
    if path.len() > MAX_DEPTH {
        return false;
    }
    let mut reachable = [false; MAX_DEPTH + 1];
    reachable[0] = true;
    for part in mask {
        match part {
            ExtendedPart::Depth => {
                for i in 1..=path.len() {
                    let previous = reachable[i - 1];
                    reachable[i] |= previous;
                }
            }
            ExtendedPart::Index(index) => {
                for i in (1..=path.len()).rev() {
                    reachable[i] = reachable[i - 1]
                        && match index {
                            MaskPart::Any => true,
                            MaskPart::Index(expected) => path[i - 1] == *expected,
                        };
                }
                reachable[0] = false;
            }
        }
    }
    reachable[path.len()]
}

/// Compiled GH1-style path-only mask for Path Compare and Replace Paths.
/// Unlike legacy Split Tree masks, `*` consumes zero or more indices and
/// `?` consumes exactly one. No item selectors or expression syntax.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathMask(Vec<ExtendedPart>);

impl PathMask {
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.len() > MAX_MASK_TEXT {
            return Err("パスのマスクが長すぎます。".into());
        }
        let text = text.trim();
        parse_gh1(text.strip_prefix("GH1:").unwrap_or(text)).map(Self)
    }

    pub fn matches(&self, path: &[u32]) -> Result<bool, String> {
        validate_path(path)?;
        Ok(matches_gh1(&self.0, path))
    }
}

/// Keep matching paths (`side` 0) or the complementary paths (`side` 1).
pub fn split_tree(tree: &Tree, mask_text: &str, side: usize) -> Result<Tree, String> {
    split_tree_cancellable(tree, mask_text, side, &|| false)
}

pub(crate) fn split_tree_cancellable(
    tree: &Tree,
    mask_text: &str,
    side: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Tree, String> {
    let [positive, negative] = partition_tree(tree, mask_text, Some(side == 0), cancel)?;
    Ok(if side == 0 { positive } else { negative })
}

/// Reuse the legacy mask parser and classify each path once.
pub(crate) fn split_tree_pair(
    tree: &Tree,
    mask_text: &str,
    cancel: &dyn Fn() -> bool,
) -> Result<[Tree; 2], String> {
    partition_tree(tree, mask_text, None, cancel)
}

fn partition_tree(
    tree: &Tree,
    mask_text: &str,
    selected: Option<bool>,
    cancel: &dyn Fn() -> bool,
) -> Result<[Tree; 2], String> {
    if mask_text.len() > MAX_MASK_TEXT {
        return Err("パスのマスクが長すぎます。".into());
    }
    let extended = mask_text.trim().strip_prefix("GH1:");
    let gh1 = extended.map(parse_gh1).transpose()?;
    let legacy = if gh1.is_none() {
        parse_mask(mask_text)?
    } else {
        Vec::new()
    };
    let mut out = [Tree::default(), Tree::default()];
    for (i, (path, values)) in tree.branches.iter().enumerate() {
        if i % 64 == 0 {
            crate::engine::cancelled(cancel)?;
        }
        let hit = match &gh1 {
            Some(mask) => matches_gh1(mask, path),
            None => matches(&legacy, path),
        };
        if selected.is_none_or(|want| hit == want) {
            out[usize::from(!hit)]
                .branches
                .insert(path.clone(), values.clone());
        }
    }
    Ok(out)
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
    fn gh1_depth_wildcard_is_opt_in_and_cancellable() {
        let mut branches = tree(&[&[0], &[0, 4], &[0, 4, 9], &[0, 4, 1, 9], &[1, 9]]);
        branches.branches.insert(vec![0, 9], vec![]);
        let gh1 = split_tree(&branches, "GH1:{0;*;9}", 0).unwrap();
        assert_eq!(
            gh1.branches.keys().cloned().collect::<Vec<_>>(),
            vec![vec![0, 4, 1, 9], vec![0, 4, 9], vec![0, 9]]
        );
        assert!(gh1.branches[&vec![0, 9]].is_empty());
        let one = split_tree(&branches, "GH1:{0;?;9}", 0).unwrap();
        assert_eq!(one, split_tree(&branches, "{0;*;9}", 0).unwrap());
        let other = split_tree(&branches, "GH1:{0;*;9}", 1).unwrap();
        assert_eq!(
            gh1.branches.len() + other.branches.len(),
            branches.branches.len()
        );
        assert!(split_tree(&branches, "{0;?;9}", 0).is_err());
        for invalid in ["GH1:{}", "GH1:{0;(1)}", "GH1:{0;1..3}", "GH1:{4294967295}"] {
            assert!(split_tree(&branches, invalid, 0).is_err(), "{invalid}");
        }

        let many = Tree {
            branches: (0..129)
                .map(|i| (vec![0, i, 9], vec![Value::Number(1.0)]))
                .collect(),
        };
        let polls = std::cell::Cell::new(0);
        let result = split_tree_cancellable(&many, "GH1:{*;9}", 0, &|| {
            polls.set(polls.get() + 1);
            polls.get() == 2
        });
        assert!(result.is_err());
        assert_eq!(polls.get(), 2);
    }

    #[test]
    fn gh1_split_preserves_paths_and_explicit_empty_branch_after_reopen() {
        use crate::{
            engine::Evaluator,
            model::{Graph, NodeKind},
            persistence::{Project, decode_project, encode_normal_copy},
        };

        let mut graph = Graph::default();
        let source = graph.add(NodeKind::Number, [0.0, 0.0]).unwrap();
        let input = Tree {
            branches: [
                (vec![0, 5, 2, 9], vec![Value::Number(1.0)]),
                (vec![0, 9], vec![]),
                (vec![1, 9], vec![Value::Number(2.0)]),
            ]
            .into(),
        };
        graph.bake_node(source, &input).unwrap();

        let extended = graph.add(NodeKind::SplitTree, [150.0, 0.0]).unwrap();
        let legacy = graph.add(NodeKind::SplitTree, [150.0, 120.0]).unwrap();
        let opposite = graph.add(NodeKind::SplitTree, [150.0, 240.0]).unwrap();
        for id in [extended, legacy, opposite] {
            graph.connect(source, id, "tree").unwrap();
        }
        graph.node_mut(extended).unwrap().script = "GH1:{0;*;9}".into();
        graph.node_mut(legacy).unwrap().script = "{0;*;9}".into();
        let out = graph.node_mut(opposite).unwrap();
        out.script = "GH1:{0;*;9}".into();
        out.params.insert("side".into(), 1.0);

        let project = Project::new("Path-only mask", graph);
        let before = Evaluator::default().evaluate(&project.graph, &|| false);
        assert_eq!(
            before.outputs[&extended].as_ref().unwrap().branches,
            [
                (vec![0, 5, 2, 9], vec![Value::Number(1.0)]),
                (vec![0, 9], vec![]),
            ]
            .into()
        );
        assert!(
            before.outputs[&legacy]
                .as_ref()
                .unwrap()
                .branches
                .is_empty()
        );
        assert_eq!(
            before.outputs[&opposite].as_ref().unwrap().branches,
            [(vec![1, 9], vec![Value::Number(2.0)])].into()
        );

        let saved = encode_normal_copy(&project).unwrap();
        let reopened = decode_project(&saved).unwrap();
        let after = Evaluator::default().evaluate(&reopened.graph, &|| false);
        assert_eq!(before.outputs, after.outputs);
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

    #[test]
    fn mask_bounds_match_tree_path_bounds_without_changing_valid_syntax() {
        let max = i32::MAX as u32;
        let valid = format!(" {{ +0 ; 002 ; * ; {max} }} ");
        assert_eq!(
            parse_mask(&valid),
            Ok(vec![
                MaskPart::Index(0),
                MaskPart::Index(2),
                MaskPart::Any,
                MaskPart::Index(max),
            ])
        );
        assert!(parse_mask("{-0}").is_err());
        assert!(parse_mask(&format!("{{{}}}", max + 1)).is_err());
        assert!(parse_mask("{4294967295}").is_err());

        let mask = |count| format!("{{{}}}", vec!["*"; count].join(";"));
        assert_eq!(parse_mask(&mask(MAX_DEPTH)).unwrap().len(), MAX_DEPTH);
        assert!(
            parse_mask(&mask(MAX_DEPTH + 1))
                .unwrap_err()
                .contains("段数")
        );
        assert!(parse_mask(&format!("{{{}1}}", "0".repeat(1021))).is_ok());
        assert!(parse_mask(&format!("{{{}1}}", "0".repeat(1022))).is_err());
    }

    #[test]
    fn boundary_mask_keeps_explicit_empty_branch_and_the_mixed_depth_complement() {
        let mut deep = vec![0; MAX_DEPTH];
        deep[MAX_DEPTH - 1] = i32::MAX as u32;
        let mut adjacent = deep.clone();
        adjacent[MAX_DEPTH - 1] -= 1;
        let input = Tree {
            branches: [
                (deep.clone(), vec![]),
                (adjacent, vec![Value::Number(2.)]),
                (vec![0], vec![]),
            ]
            .into(),
        };
        let mask = format!("{{{};{}}}", vec!["*"; MAX_DEPTH - 1].join(";"), i32::MAX);
        assert_eq!(
            split_tree(&input, &mask, 0).unwrap().branches,
            [(deep.clone(), vec![])].into()
        );
        let mut complement = input.clone();
        complement.branches.remove(&deep);
        assert_eq!(split_tree(&input, &mask, 1).unwrap(), complement);

        let impossible_mask = format!("{{{}}}", i32::MAX as u32 + 1);
        assert!(split_tree(&input, &impossible_mask, 0).is_err());
        assert!(split_tree(&input, &impossible_mask, 1).is_err());
    }
}
