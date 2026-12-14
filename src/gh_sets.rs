//! Sets (list operations) and Trees (data-tree path operations) that were still missing.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! The graph has one output per node, so parts that give several outputs in Grasshopper
//! are split: a `side` / `output` number picks which one comes out, or there is one node
//! per output. There is no native Null value, so null-based parts are not included.
//! Sets compare numbers and points only (exact equality), like the other set nodes.
use crate::data_tree as dt;
use crate::engine::cancelled;
use crate::model::{DataType, MAX_ITEMS, Node, NodeKind as K, NodeSpec, Tree, Value, g, i};
use std::collections::BTreeMap;

pub mod sift;

const LIMIT: f64 = MAX_ITEMS as f64;
/// Largest number of (target, candidate) distance checks in one closest-member search.
const MAX_SEARCH: usize = 4_000_000;

const LIST_KINDS: &[K] = &[
    K::SetWeave,
    K::SetDispatch,
    K::SetSift,
    K::SetDeleteConsecutive,
    K::SetClosestMember,
    K::SetClosestIndex,
    K::SetReplaceMembers,
    K::SetCrossA,
    K::SetCrossB,
    K::SetMatchLength,
    K::SetMajority,
];

const TREE_KINDS: &[K] = &[
    K::StreamFilter,
    K::StreamGate,
    K::TreeClean,
    K::TreeReverseBranches,
    K::TreePathIndex,
    K::TreePathLength,
    K::TreeExplodeIndex,
    K::TreeMergeMany,
    K::SplitTree,
    K::ShiftPaths,
];

/// Nodes that read a whole list per matched branch.
pub fn is_list_kind(kind: K) -> bool {
    LIST_KINDS.contains(&kind)
}

/// Nodes that read and write whole trees.
pub fn is_tree_kind(kind: K) -> bool {
    TREE_KINDS.contains(&kind)
}

pub fn is_kind(kind: K) -> bool {
    is_list_kind(kind) || is_tree_kind(kind)
}

macro_rules! node_spec {
    ($label:literal, $description:literal, $keywords:literal, $out:expr, [$($input:expr),* $(,)?]) => {{
        static SPEC: NodeSpec = NodeSpec {
            label: $label,
            category: "データ",
            description: $description,
            keywords: $keywords,
            inputs: &[$($input),*],
            output: $out,
        };
        Some(&SPEC)
    }};
}

pub fn spec(kind: K) -> Option<&'static NodeSpec> {
    match kind {
        K::SetMajority => node_spec!(
            "3集合の多数決",
            "A・B・C のうち 2 集合以上に含まれる数値または点を重複なく返します。各集合内の重複は 1 票として数え、A・B・C の初出順を保ちます。比較は厳密一致（+0 と -0 は同じ）です。",
            "set majority three sets membership vote majority 3集合 多数決 共通 重複",
            DataType::Any,
            [
                g("a", "集合 A", DataType::Any),
                g("b", "集合 B", DataType::Any),
                g("c", "集合 C", DataType::Any)
            ]
        ),
        K::SetWeave => node_spec!(
            "パターンで織り込む",
            "パターン（0 なら A、1 なら B）の順に、A と B から 1 つずつ取って 1 本のリストに並べます。パターンは繰り返し使い、片方が尽きたらもう片方だけを続けます。3 つ以上のリストは未対応です。",
            "weave pattern interleave merge lists 織り込む 交互 パターン",
            DataType::Any,
            [
                g("pattern", "パターン（0 か 1）", DataType::Number),
                g("a", "リスト A", DataType::Any),
                g("b", "リスト B", DataType::Any)
            ]
        ),
        K::SetDispatch => node_spec!(
            "パターンで二つに振り分ける",
            "リストの各要素を、真偽のパターン（0 以外が真）で A 側と B 側に分けます。「取り出す側」で 0 なら真の要素、1 なら偽の要素を出します。パターンは繰り返し使います。",
            "dispatch split pattern boolean true false 振り分け 分岐 パターン",
            DataType::Any,
            [
                g("list", "リスト", DataType::Any),
                g("pattern", "パターン（真偽）", DataType::Number),
                i("side", "取り出す側 (0:真 1:偽)", 0., 0., 1.)
            ]
        ),
        K::SetSift => node_spec!(
            "パターンで番号ごとに分ける",
            "リストの各要素に、パターンの番号（整数）を順に割り当て、「出力番号」と同じ番号の要素だけを出します（旧単一出力版。Null の位置保持は未対応）。パターンは繰り返し使います。",
            "sift pattern split lists filter number 仕分け 番号 パターン",
            DataType::Any,
            [
                g("list", "リスト", DataType::Any),
                g("pattern", "パターン（整数）", DataType::Number),
                i("output", "出力番号", 0., 0., 1000.)
            ]
        ),
        K::SetDeleteConsecutive => node_spec!(
            "連続する同じ値を除く",
            "隣り合って同じ値（数値か点）が続くとき、1 つだけ残します。「つなげる」を 1 にすると、最後と最初も隣として扱います。",
            "delete consecutive duplicate neighbour wrap 連続 重複 除く",
            DataType::Any,
            [
                g("list", "リスト", DataType::Any),
                i("wrap", "最後と最初をつなげる", 0., 0., 1.)
            ]
        ),
        K::SetClosestMember => node_spec!(
            "いちばん近い要素",
            "探す値ごとに、リストの中でいちばん近い要素を返します。数値は差、点は距離で比べ、同じ近さなら先の要素です。数値どうし、点どうしだけ比べられます。",
            "find similar member closest nearest 近い 類似 要素",
            DataType::Any,
            [
                g("list", "リスト", DataType::Any),
                g("targets", "探す値", DataType::Any)
            ]
        ),
        K::SetClosestIndex => node_spec!(
            "いちばん近い要素の番号",
            "探す値ごとに、リストの中でいちばん近い要素の番号（0 から）を返します。比べ方は「いちばん近い要素」と同じです。",
            "find similar member index closest nearest 近い 番号 インデックス",
            DataType::Number,
            [
                g("list", "リスト", DataType::Any),
                g("targets", "探す値", DataType::Any)
            ]
        ),
        K::SetReplaceMembers => node_spec!(
            "値を置き換える",
            "リストの中で「探す値」と同じ要素を、同じ番号の「置き換える値」に変えます。探す値と置き換える値は同じ個数にします。数値と点のみ。",
            "replace members find substitute 置き換え 差し替え 値",
            DataType::Any,
            [
                g("list", "リスト", DataType::Any),
                g("find", "探す値", DataType::Any),
                g("replace", "置き換える値", DataType::Any)
            ]
        ),
        K::SetCrossA => node_spec!(
            "総当たり（A 側）",
            "A と B のすべての組み合わせを作ったときの、A 側の並び。A の各要素が B の個数ぶん続きます。「総当たり（B 側）」と組み合わせて使います。",
            "cross reference combinations all pairs a 総当たり 組み合わせ",
            DataType::Any,
            [
                g("a", "リスト A", DataType::Any),
                g("b", "リスト B", DataType::Any)
            ]
        ),
        K::SetCrossB => node_spec!(
            "総当たり（B 側）",
            "A と B のすべての組み合わせを作ったときの、B 側の並び。B 全体が A の個数ぶん繰り返されます。「総当たり（A 側）」と組み合わせて使います。",
            "cross reference combinations all pairs b 総当たり 組み合わせ",
            DataType::Any,
            [
                g("a", "リスト A", DataType::Any),
                g("b", "リスト B", DataType::Any)
            ]
        ),
        K::SetMatchLength => node_spec!(
            "リストの長さをそろえる",
            "リストを、もう一方のリストと同じ長さにそろえます。「長い方」は最後の要素を繰り返して足し、「短い方」は余りを切ります。0 なら長い方、1 なら短い方にそろえます。",
            "longest shortest list match length pad trim 長さ そろえる",
            DataType::Any,
            [
                g("list", "リスト", DataType::Any),
                g("other", "比べるリスト", DataType::Any),
                i("mode", "そろえ方 (0:長い方 1:短い方)", 0., 0., 1.)
            ]
        ),
        K::StreamFilter => node_spec!(
            "ストリームの切り替え",
            "ゲートの番号（0 か 1）で、A と B のどちらのデータ（ツリー）を通すか選びます。選ばれなかった側の接続は不要です。接続済みの上流ノードは通常どおり計算します。",
            "stream filter switch select gate 切り替え 選択 ゲート",
            DataType::Any,
            [
                i("gate", "ゲート (0:A 1:B)", 0., 0., 1.),
                g("a", "データ A", DataType::Any),
                g("b", "データ B", DataType::Any)
            ]
        ),
        K::StreamGate => node_spec!(
            "ストリームゲート",
            "ゲートの番号が「出力番号」と同じときだけデータをそのまま通し、違うときは空にします。複数のゲートを並べて、データの行き先を切り替えます。",
            "stream gate route open close ゲート 通す 行き先",
            DataType::Any,
            [
                i("gate", "ゲート", 0., 0., 1000.),
                g("data", "データ", DataType::Any),
                i("output", "出力番号", 0., 0., 1000.)
            ]
        ),
        K::SplitTree => node_spec!(
            "ツリーを分割",
            "各枝のパスが「マスク」（script欄、例 {0;*}）に合うかで枝を分けます。出力は「出力番号」で選びます（0 は合う枝、1 は合わない枝）。通常の {0;*} は段数が同じ枝だけ。GH1:{0;*;9} では * が0段以上、? が1段に一致します。",
            "split tree path mask divide filter パス マスク 分割 振り分け 枝",
            DataType::Any,
            [
                g("tree", "ツリー", DataType::Any),
                i("side", "出力番号 (0:合う 1:合わない)", 0., 0., 1.)
            ]
        ),
        K::TreeClean => node_spec!(
            "ツリーを掃除",
            "明示的に存在する要素数 0 の枝だけを取り除きます。「空の枝を除く」を 0 にすると変更しません。値 0 を含む枝は残します。空ツリーや存在しないパスは作らず、Null/無効項目の削除は未対応です。",
            "clean tree remove empty branches 掃除 空 枝",
            DataType::Any,
            [
                g("tree", "ツリー", DataType::Any),
                i("empty", "空の枝を除く", 1., 0., 1.)
            ]
        ),
        K::TreeReverseBranches => node_spec!(
            "枝の順番を逆にする",
            "枝そのものの並びを逆にします。パスは同じ並びのままで、いちばん小さいパスに最後の枝のデータが入ります。枝の中の順番は変わりません。",
            "reverse tree branches order 逆順 枝 順番",
            DataType::Any,
            [g("tree", "ツリー", DataType::Any)]
        ),
        K::TreePathIndex => node_spec!(
            "パスの番号を取り出す",
            "各枝のパス {a;b;c} から、指定した階層の番号を 1 つずつ数値で出します。「後ろから数える」を 1 にすると、階層 0 がパスの最後の番号です。階層がパスより深いとエラーです。",
            "deconstruct path index level 分解 パス 番号 階層",
            DataType::Number,
            [
                g("tree", "ツリー", DataType::Any),
                i("level", "階層（0 から）", 0., 0., 31.),
                i("from_end", "後ろから数える", 0., 0., 1.)
            ]
        ),
        K::TreePathLength => node_spec!(
            "パスの長さ",
            "各枝のパスにいくつ番号が並んでいるか（階層の深さ）を数値で出します。{0;1;2} なら 3 です。",
            "path length depth count 長さ 深さ パス 階層",
            DataType::Number,
            [g("tree", "ツリー", DataType::Any)]
        ),
        K::TreeExplodeIndex => node_spec!(
            "枝を順番で取り出す",
            "パスではなく「何番目の枝か」（0 から）で、1 本の枝をそのパスのまま取り出します。「折り返す」を 1 にすると、枝の数を超えた番号は最初に戻ります。",
            "explode tree branch ordinal index pick 枝 取り出す 順番",
            DataType::Any,
            [
                g("tree", "ツリー", DataType::Any),
                i("index", "枝の順番", 0., 0., LIMIT),
                i("wrap", "折り返す", 0., 0., 1.)
            ]
        ),
        K::TreeMergeMany => node_spec!(
            "データを 4 つ結合",
            "同じパスの A・B・C・D を順に連結します。「データを結合」の 4 入力版です。",
            "merge tree four inputs combine 結合 マージ 4つ",
            DataType::Any,
            [
                g("a", "データ A", DataType::Any),
                g("b", "データ B", DataType::Any),
                g("c", "データ C", DataType::Any),
                g("d", "データ D", DataType::Any)
            ]
        ),
        K::ShiftPaths => node_spec!(
            "パスをシフト",
            "正の整数はパスの先頭、負の整数は末尾から階層を削除します。0 は変更なし。同じパスの枝は元の順番で連結し、空枝も保持します。枝の深さ以上を削除するとエラーです。オフセットは先頭の値を使います。",
            "shift paths pshift tree signed offset パス シフト 階層",
            DataType::Any,
            [
                g("tree", "ツリー", DataType::Any),
                i(
                    "offset",
                    "オフセット",
                    -1.,
                    i32::MIN as f64,
                    i32::MAX as f64
                )
            ]
        ),
        _ => None,
    }
}

// ---------------------------------------------------------------- helpers

fn too_many(len: usize) -> Result<(), String> {
    if len > MAX_ITEMS {
        Err("リストが長すぎます。要素の数を減らしてください。".into())
    } else {
        Ok(())
    }
}

fn setting(lists: &[&[Value]], index: usize) -> Result<f64, String> {
    lists
        .get(index)
        .and_then(|l| l.first())
        .ok_or("設定の値がありません。")?
        .number()
}

/// Exact-equality key for numbers and points (the only values sets compare).
fn set_key(v: &Value) -> Result<[u64; 4], String> {
    let bits = |x: f64| if x == 0. { 0 } else { x.to_bits() };
    match v {
        Value::Number(x) if x.is_finite() => Ok([0, bits(*x), 0, 0]),
        Value::Point(p) if p.iter().all(|c| c.is_finite()) => {
            Ok([1, bits(p[0]), bits(p[1]), bits(p[2])])
        }
        _ => Err("集合の比較は数値と点のみ対応します。".into()),
    }
}

/// Pattern entries rounded to whole numbers; the list must not be empty.
fn pattern_numbers(pattern: &[Value]) -> Result<Vec<i64>, String> {
    if pattern.is_empty() {
        return Err("パターンが空です。".into());
    }
    pattern
        .iter()
        .map(|v| {
            let x = v.number()?.round();
            if x.abs() > 1e9 {
                Err("パターンの値が大きすぎます。".to_string())
            } else {
                Ok(x as i64)
            }
        })
        .collect()
}

fn pattern_at(pattern: &[i64], index: usize) -> i64 {
    pattern
        .get(index % pattern.len().max(1))
        .copied()
        .unwrap_or(0)
}

// ---------------------------------------------------------------- list nodes

fn weave(
    pattern: &[Value],
    a: &[Value],
    b: &[Value],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    let mut order = Vec::with_capacity(pattern.len());
    let mut selected = [false; 2];
    for (index, v) in pattern.iter().enumerate() {
        if index.is_multiple_of(256) {
            cancelled(stop)?;
        }
        let x = v.number()?;
        let side = if x == 0. {
            0usize
        } else if x == 1. {
            1usize
        } else {
            return Err("パターンは 0（A）か 1（B）にしてください。".into());
        };
        order.push(side);
        selected[side] = true;
    }
    if order.is_empty() {
        return Err("パターンが空です。".into());
    }
    too_many(a.len().saturating_add(b.len()))?;
    let (mut taken_a, mut taken_b) = (0usize, 0usize);
    let mut out = Vec::with_capacity(a.len().saturating_add(b.len()));
    let mut step = 0usize;
    while taken_a < a.len() && taken_b < b.len() {
        if step.is_multiple_of(256) {
            cancelled(stop)?;
        }
        let side = order[step % order.len()];
        step += 1;
        if side == 0 {
            out.push(a[taken_a].clone());
            taken_a += 1;
        } else {
            out.push(b[taken_b].clone());
            taken_b += 1;
        }
    }

    // Once one stream is exhausted, skipping its selectors cannot change the
    // order of the surviving stream. Do not repeatedly scan a sparse pattern.
    // A stream never named by the pattern must still remain unconsumed.
    for (is_selected, rest) in [(selected[0], &a[taken_a..]), (selected[1], &b[taken_b..])] {
        if is_selected {
            for (index, value) in rest.iter().enumerate() {
                if index.is_multiple_of(256) {
                    cancelled(stop)?;
                }
                out.push(value.clone());
            }
        }
    }
    Ok(out)
}

fn scalar_candidate(v: &Value) -> Result<f64, String> {
    match v {
        Value::Number(x) if x.is_finite() => Ok(*x),
        _ => Err("数値どうし、または点どうしで比べてください。".into()),
    }
}

fn tied_scalar_is_closer(target: f64, candidate: f64, previous: f64) -> bool {
    if candidate <= target && previous <= target {
        return candidate > previous;
    }
    if candidate >= target && previous >= target {
        return candidate < previous;
    }
    // The exact midpoint of opposite symmetric values is zero. A zero
    // query is a true tie and keeps the previously selected member.
    if candidate == -previous {
        return target != 0. && candidate.is_sign_negative() == target.is_sign_negative();
    }
    crate::robust_geometry::compare_squared_distances(
        [target, 0., 0.],
        [candidate, 0., 0.],
        [previous, 0., 0.],
    ) == Some(std::cmp::Ordering::Less)
}

/// A normal rounded squared distance is a cheap approximation. Subtractions,
/// squaring and two additions contribute only a few ulps, including underflow
/// of negligible addends. Non-normal sums always fall back to the exact test.
fn approximate_point_distance_squared(a: [f64; 3], p: [f64; 3]) -> Option<f64> {
    let [x, y, z] = crate::engine::sub(a, p);
    let squared = x * x + y * y + z * z;
    squared.is_normal().then_some(squared)
}

fn point_candidate(v: &Value) -> Result<[f64; 3], String> {
    match v {
        Value::Point(p) if p.iter().all(|x| x.is_finite()) => Ok(*p),
        _ => Err("数値どうし、または点どうしで比べてください。".into()),
    }
}

fn point_is_closer(
    target: [f64; 3],
    (candidate, candidate_squared): ([f64; 3], Option<f64>),
    (best, best_squared): ([f64; 3], Option<f64>),
) -> bool {
    if let (Some(a), Some(b)) = (candidate_squared, best_squared) {
        let gap = a - b;
        // A deliberately loose bound covers the two approximations' roundoff
        // and the final subtraction. This is a filter, never a tie tolerance.
        if gap.abs() > (32. * f64::EPSILON) * a.max(b) {
            return gap < 0.;
        }
    }
    crate::robust_geometry::compare_squared_distances(target, candidate, best)
        == Some(std::cmp::Ordering::Less)
}

fn closest_point_index(
    first: &Value,
    remaining: &[Value],
    target: [f64; 3],
    stop: &dyn Fn() -> bool,
) -> Result<usize, String> {
    let p = point_candidate(first)?;
    let mut best = (p, approximate_point_distance_squared(p, target));
    let mut chosen = 0;
    for (index, value) in remaining.iter().enumerate() {
        if index.is_multiple_of(256) {
            cancelled(stop)?;
        }
        let candidate = point_candidate(value)?;
        let candidate = (
            candidate,
            approximate_point_distance_squared(candidate, target),
        );
        if point_is_closer(target, candidate, best) {
            best = candidate;
            chosen = index + 1;
        }
    }
    Ok(chosen)
}

fn closest_indices(
    set: &[Value],
    targets: &[Value],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<usize>, String> {
    if targets.is_empty() {
        return Ok(Vec::new());
    }
    let Some((first, remaining)) = set.split_first() else {
        return Err("リストが空です。近い要素を探せません。".into());
    };
    if set.len().saturating_mul(targets.len()) > MAX_SEARCH {
        return Err("比べる組み合わせが多すぎます。リストを短くしてください。".into());
    }
    let mut out = Vec::with_capacity(targets.len());
    for target in targets {
        cancelled(stop)?;
        if matches!(target, Value::Point(_)) {
            out.push(closest_point_index(
                first,
                remaining,
                point_candidate(target)?,
                stop,
            )?);
            continue;
        }
        let target = scalar_candidate(target)?;
        let first = scalar_candidate(first)?;
        let mut best = (0, first, (first - target).abs());
        for (index, candidate) in remaining.iter().enumerate() {
            if index.is_multiple_of(256) {
                cancelled(stop)?;
            }
            let x = scalar_candidate(candidate)?;
            let d = (x - target).abs();
            // Correct rounding preserves order unless the rounded gaps tie.
            if d < best.2 || (d == best.2 && tied_scalar_is_closer(target, x, best.1)) {
                best = (index + 1, x, d);
            }
        }
        out.push(best.0);
    }
    Ok(out)
}

/// Evaluates one branch of a list node. `lists[k]` is the branch of input `k`.
pub fn run_list(
    kind: K,
    lists: &[&[Value]],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    let first: &[Value] = lists.first().copied().unwrap_or(&[]);
    let second: &[Value] = lists.get(1).copied().unwrap_or(&[]);
    let third: &[Value] = lists.get(2).copied().unwrap_or(&[]);
    match kind {
        K::SetMajority => {
            // Each source contributes at most one vote per distinct item.
            // Preserve first-seen order, not BTreeMap's key order.
            let mut votes: BTreeMap<[u64; 4], u8> = BTreeMap::new();
            let mut first_seen = Vec::new();
            for (source, items) in [first, second, third].into_iter().enumerate() {
                for (index, item) in items.iter().enumerate() {
                    if index.is_multiple_of(1024) {
                        cancelled(stop)?;
                    }
                    let key = set_key(item)?;
                    let vote = 1_u8 << source;
                    match votes.entry(key) {
                        std::collections::btree_map::Entry::Vacant(entry) => {
                            too_many(first_seen.len().saturating_add(1))?;
                            entry.insert(vote);
                            first_seen.push((key, item.clone()));
                        }
                        std::collections::btree_map::Entry::Occupied(mut entry) => {
                            *entry.get_mut() |= vote;
                        }
                    }
                }
            }
            Ok(first_seen
                .into_iter()
                .filter_map(|(key, value)| {
                    (votes.get(&key).copied().unwrap_or(0).count_ones() >= 2).then_some(value)
                })
                .collect())
        }
        K::SetWeave => weave(first, second, third, stop),
        K::SetDispatch => {
            if second.is_empty() {
                return if first.is_empty() {
                    Ok(Vec::new())
                } else {
                    Err("パターンが空です。".into())
                };
            }
            // Dispatch is a boolean mask, not an integer group assignment.
            let pattern = second
                .iter()
                .map(|value| value.number().map(|number| number != 0.))
                .collect::<Result<Vec<_>, _>>()?;
            let want_true = setting(lists, 2)? == 0.;
            let mut out = Vec::new();
            for (index, item) in first.iter().enumerate() {
                if index.is_multiple_of(1024) {
                    cancelled(stop)?;
                }
                if pattern[index % pattern.len()] == want_true {
                    out.push(item.clone());
                }
            }
            Ok(out)
        }
        K::SetSift => {
            if first.is_empty() {
                return Ok(Vec::new());
            }
            for (index, entry) in second.iter().enumerate() {
                cancelled(stop)?;
                if entry.number()?.fract() != 0. {
                    return Err(format!(
                        "パターンの {} 番目には整数を指定してください。",
                        index + 1
                    ));
                }
            }
            let pattern = pattern_numbers(second)?;
            let output = setting(lists, 2)?.round() as i64;
            let mut out = Vec::new();
            for (index, item) in first.iter().enumerate() {
                if index.is_multiple_of(1024) {
                    cancelled(stop)?;
                }
                if pattern_at(&pattern, index) == output {
                    out.push(item.clone());
                }
            }
            Ok(out)
        }
        K::SetDeleteConsecutive => {
            let wrap = setting(lists, 1)? != 0.;
            let mut out: Vec<Value> = Vec::new();
            let mut last = None;
            for (index, item) in first.iter().enumerate() {
                if index.is_multiple_of(1024) {
                    cancelled(stop)?;
                }
                let key = set_key(item)?;
                if last != Some(key) {
                    out.push(item.clone());
                    last = Some(key);
                }
            }
            if wrap && out.len() > 1 {
                let same = match (out.first(), out.last()) {
                    (Some(f), Some(l)) => set_key(f)? == set_key(l)?,
                    _ => false,
                };
                if same {
                    out.pop();
                }
            }
            Ok(out)
        }
        K::SetClosestMember => {
            let found = closest_indices(first, second, stop)?;
            Ok(found
                .into_iter()
                .filter_map(|k| first.get(k).cloned())
                .collect())
        }
        K::SetClosestIndex => {
            let found = closest_indices(first, second, stop)?;
            Ok(found.into_iter().map(|k| Value::Number(k as f64)).collect())
        }
        K::SetReplaceMembers => {
            if second.len() != third.len() {
                return Err("探す値と置き換える値は同じ個数にしてください。".into());
            }
            let mut table: BTreeMap<[u64; 4], usize> = BTreeMap::new();
            for (index, v) in second.iter().enumerate() {
                table.entry(set_key(v)?).or_insert(index);
            }
            let mut out = Vec::with_capacity(first.len());
            for (index, item) in first.iter().enumerate() {
                if index.is_multiple_of(1024) {
                    cancelled(stop)?;
                }
                let replacement = table
                    .get(&set_key(item)?)
                    .and_then(|&k| third.get(k))
                    .unwrap_or(item);
                out.push(replacement.clone());
            }
            Ok(out)
        }
        K::SetCrossA | K::SetCrossB => {
            let total = first
                .len()
                .checked_mul(second.len())
                .filter(|t| *t <= MAX_ITEMS)
                .ok_or("組み合わせが多すぎます。リストを短くしてください。")?;
            let mut out = Vec::with_capacity(total);
            if kind == K::SetCrossA {
                for (index, item) in first.iter().enumerate() {
                    if index.is_multiple_of(64) {
                        cancelled(stop)?;
                    }
                    for _ in second {
                        out.push(item.clone());
                    }
                }
            } else {
                for (index, _) in first.iter().enumerate() {
                    if index.is_multiple_of(64) {
                        cancelled(stop)?;
                    }
                    out.extend(second.iter().cloned());
                }
            }
            Ok(out)
        }
        K::SetMatchLength => {
            let longest = setting(lists, 2)? == 0.;
            let target = if longest {
                first.len().max(second.len())
            } else {
                first.len().min(second.len())
            };
            too_many(target)?;
            if first.is_empty() {
                return Ok(Vec::new());
            }
            let mut out: Vec<Value> = if longest && target > first.len() {
                // The padded result is already bounded. Allocate its final storage
                // before copying the prefix; do not grow a short temporary vector.
                let mut padded = Vec::with_capacity(target);
                padded.extend_from_slice(first);
                padded
            } else {
                first.iter().take(target).cloned().collect()
            };
            if let Some(last) = first.last() {
                while out.len() < target {
                    out.push(last.clone());
                }
            }
            Ok(out)
        }
        _ => Err("このノードは未対応です。".into()),
    }
}

// ---------------------------------------------------------------- tree nodes

fn first_number(tree: &Tree) -> Result<f64, String> {
    tree.branches
        .values()
        .flatten()
        .next()
        .ok_or("設定の値がありません。")?
        .number()
}

/// A setting that must be a whole number from 0 to `max`.
fn whole_setting(inputs: &[Tree], index: usize, max: usize) -> Result<usize, String> {
    let x = first_number(inputs.get(index).ok_or("入力がありません。")?)?;
    if x.fract() != 0. || x < 0. || x > max as f64 {
        return Err("設定は 0 以上の整数で、範囲内にしてください。".into());
    }
    Ok(x as usize)
}

pub(crate) fn stream_filter_input(gate: &Tree) -> Result<usize, String> {
    Ok(1 + whole_setting(std::slice::from_ref(gate), 0, 1)?)
}

fn number_branches(tree: &Tree, f: impl Fn(&[u32]) -> Result<f64, String>) -> Result<Tree, String> {
    let mut out = Tree::default();
    for path in tree.branches.keys() {
        out.branches
            .insert(path.clone(), vec![Value::Number(f(path)?)]);
    }
    Ok(out)
}

/// Evaluates a whole-tree node. `inputs[k]` is the tree of input `k`.
pub fn run_tree(node: &Node, inputs: &[Tree], cancel: &dyn Fn() -> bool) -> Result<Tree, String> {
    cancelled(cancel)?;
    if inputs.len() != node.kind.spec().inputs.len() {
        return Err("入力数が一致しません。".into());
    }
    for tree in inputs {
        dt::validate_topology(tree)?;
    }
    let tree = inputs.first().ok_or("ツリーがありません。")?;
    let result = match node.kind {
        K::StreamFilter => inputs
            .get(stream_filter_input(tree)?)
            .cloned()
            .ok_or("選んだ入力がありません。")?,
        K::StreamGate => {
            if whole_setting(inputs, 0, 1000)? == whole_setting(inputs, 2, 1000)? {
                inputs.get(1).cloned().ok_or("データがありません。")?
            } else {
                Tree::default()
            }
        }
        K::SplitTree => {
            let side = whole_setting(inputs, 1, 1)?;
            crate::gh_tree_mask::split_tree_cancellable(tree, &node.script, side, cancel)?
        }
        K::TreeClean => {
            if whole_setting(inputs, 1, 1)? == 1 {
                dt::prune_empty(tree)?
            } else {
                tree.clone()
            }
        }
        K::TreeReverseBranches => {
            let mut out = Tree::default();
            for (path, values) in tree.branches.keys().zip(tree.branches.values().rev()) {
                out.branches.insert(path.clone(), values.clone());
            }
            out
        }
        K::TreePathIndex => {
            let level = whole_setting(inputs, 1, 31)?;
            let from_end = whole_setting(inputs, 2, 1)? == 1;
            number_branches(tree, |path| {
                let at = if from_end {
                    path.len().checked_sub(level + 1)
                } else {
                    Some(level)
                };
                at.and_then(|k| path.get(k))
                    .map(|&v| f64::from(v))
                    .ok_or_else(|| "指定した階層がパスの深さを超えています。".to_string())
            })?
        }
        K::TreePathLength => number_branches(tree, |path| Ok(path.len() as f64))?,
        K::TreeExplodeIndex => {
            let index = whole_setting(inputs, 1, MAX_ITEMS)?;
            let wrap = whole_setting(inputs, 2, 1)? == 1;
            let count = tree.branches.len();
            let mut out = Tree::default();
            if count > 0 {
                let at = if wrap { index % count } else { index };
                let (path, values) = tree
                    .branches
                    .iter()
                    .nth(at)
                    .ok_or("指定した順番の枝がありません。")?;
                out.branches.insert(path.clone(), values.clone());
            }
            out
        }
        K::ShiftPaths => {
            let offset = first_number(&inputs[1])?;
            let range = f64::from(i32::MIN)..=f64::from(i32::MAX);
            if offset.fract() != 0. || !range.contains(&offset) {
                return Err("オフセットは符号付き32ビット整数にしてください。".into());
            }
            dt::shift_paths(tree, offset as i32)?
        }
        K::TreeMergeMany => dt::merge(inputs)?,
        _ => return Err("このノードは未対応です。".into()),
    };
    cancelled(cancel)?;
    dt::validate_topology(&result)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Graph;

    fn nums(values: &[f64]) -> Vec<Value> {
        values.iter().map(|v| Value::Number(*v)).collect()
    }
    fn pts(values: &[[f64; 3]]) -> Vec<Value> {
        values.iter().map(|p| Value::Point(*p)).collect()
    }
    fn list(kind: K, lists: &[&[Value]]) -> Result<Vec<Value>, String> {
        run_list(kind, lists, &|| false)
    }
    fn tree(branches: &[(&[u32], &[f64])]) -> Tree {
        Tree {
            branches: branches
                .iter()
                .map(|(path, values)| (path.to_vec(), nums(values)))
                .collect(),
        }
    }
    fn node(kind: K) -> Node {
        let mut graph = Graph::default();
        let id = graph.add(kind, [0., 0.]).unwrap();
        graph.node(id).unwrap().clone()
    }
    fn run(kind: K, inputs: &[Tree]) -> Result<Tree, String> {
        run_tree(&node(kind), inputs, &|| false)
    }
    fn setting_tree(v: f64) -> Tree {
        Tree::single(Value::Number(v))
    }

    #[test]
    fn every_kind_has_a_spec_and_nothing_else_does() {
        for kind in K::all() {
            assert_eq!(is_kind(*kind), spec(*kind).is_some(), "{kind:?}");
            assert!(!(is_list_kind(*kind) && is_tree_kind(*kind)), "{kind:?}");
        }
        assert_eq!(LIST_KINDS.len() + TREE_KINDS.len(), 21);
        for kind in LIST_KINDS.iter().chain(TREE_KINDS) {
            assert!(K::all().contains(kind), "{kind:?} missing from all()");
        }
    }

    #[test]
    fn weave_follows_the_pattern_and_continues_with_the_longer_list() {
        let a = nums(&[1., 2., 3.]);
        let b = nums(&[10., 20., 30., 40.]);
        assert_eq!(
            list(K::SetWeave, &[&nums(&[0., 1.]), &a, &b]),
            Ok(nums(&[1., 10., 2., 20., 3., 30., 40.]))
        );
        assert_eq!(
            list(K::SetWeave, &[&nums(&[0., 0., 1.]), &a, &b]),
            Ok(nums(&[1., 2., 10., 3., 20., 30., 40.]))
        );
        // A pattern that only names an exhausted list stops instead of looping.
        assert_eq!(
            list(K::SetWeave, &[&nums(&[0.]), &a, &b]),
            Ok(nums(&[1., 2., 3.]))
        );
        assert!(list(K::SetWeave, &[&nums(&[2.]), &a, &b]).is_err());
        assert!(list(K::SetWeave, &[&[], &a, &b]).is_err());
    }

    #[test]
    fn dispatch_and_sift_use_a_repeating_pattern() {
        let items = nums(&[1., 2., 3., 4., 5.]);
        let pattern = nums(&[1., 0.]);
        assert_eq!(
            list(K::SetDispatch, &[&items, &pattern, &nums(&[0.])]),
            Ok(nums(&[1., 3., 5.]))
        );
        assert_eq!(
            list(K::SetDispatch, &[&items, &pattern, &nums(&[1.])]),
            Ok(nums(&[2., 4.]))
        );
        assert!(list(K::SetDispatch, &[&items, &[], &nums(&[0.])]).is_err());
        assert_eq!(
            list(K::SetDispatch, &[&[], &[], &nums(&[0.])]),
            Ok(Vec::new())
        );
        let groups = nums(&[0., 1., 2.]);
        assert_eq!(
            list(K::SetSift, &[&items, &groups, &nums(&[0.])]),
            Ok(nums(&[1., 4.]))
        );
        assert_eq!(
            list(K::SetSift, &[&items, &groups, &nums(&[2.])]),
            Ok(nums(&[3.]))
        );
        assert_eq!(
            list(K::SetSift, &[&items, &groups, &nums(&[9.])]),
            Ok(Vec::new())
        );
        // Negative labels are non-matching slots, not malformed input.
        assert_eq!(
            list(K::SetSift, &[&items, &nums(&[0., -1.]), &nums(&[0.])]),
            Ok(nums(&[1., 3., 5.]))
        );
        // An all-negative pattern labels no item for output 0.
        assert_eq!(
            list(K::SetSift, &[&items, &nums(&[-1.]), &nums(&[0.])]),
            Ok(Vec::new())
        );
        // Fractional and out-of-range labels remain rejected.
        assert!(list(K::SetSift, &[&items, &nums(&[0.5]), &nums(&[0.])]).is_err());
        assert!(list(K::SetSift, &[&items, &nums(&[1e10]), &nums(&[0.])]).is_err());
    }

    #[test]
    fn delete_consecutive_handles_wrap() {
        let values = nums(&[1., 1., 2., 2., 2., 3., 1., 1.]);
        assert_eq!(
            list(K::SetDeleteConsecutive, &[&values, &nums(&[0.])]),
            Ok(nums(&[1., 2., 3., 1.]))
        );
        assert_eq!(
            list(K::SetDeleteConsecutive, &[&values, &nums(&[1.])]),
            Ok(nums(&[1., 2., 3.]))
        );
        assert_eq!(
            list(K::SetDeleteConsecutive, &[&nums(&[5.]), &nums(&[1.])]),
            Ok(nums(&[5.]))
        );
        let points = pts(&[[0., 0., 0.], [0., 0., 0.], [1., 0., 0.]]);
        assert_eq!(
            list(K::SetDeleteConsecutive, &[&points, &nums(&[0.])]),
            Ok(pts(&[[0., 0., 0.], [1., 0., 0.]]))
        );
    }

    #[test]
    fn closest_member_and_index() {
        let set = nums(&[0., 10., 20.]);
        let targets = nums(&[4., 6., 5., 100., -3.]);
        assert_eq!(
            list(K::SetClosestIndex, &[&set, &targets]),
            Ok(nums(&[0., 1., 0., 2., 0.]))
        );
        assert_eq!(
            list(K::SetClosestMember, &[&set, &targets]),
            Ok(nums(&[0., 10., 0., 20., 0.]))
        );
        let points = pts(&[[0., 0., 0.], [5., 0., 0.]]);
        assert_eq!(
            list(K::SetClosestIndex, &[&points, &pts(&[[4., 1., 0.]])]),
            Ok(nums(&[1.]))
        );
        assert!(list(K::SetClosestIndex, &[&[], &targets]).is_err());
        assert!(list(K::SetClosestIndex, &[&set, &pts(&[[0., 0., 0.]])]).is_err());
        assert_eq!(list(K::SetClosestIndex, &[&set, &[]]), Ok(Vec::new()));
    }

    #[test]
    fn replace_members_cross_and_match_length() {
        let values = nums(&[1., 2., 3., 2.]);
        assert_eq!(
            list(
                K::SetReplaceMembers,
                &[&values, &nums(&[2., 3.]), &nums(&[20., 30.])]
            ),
            Ok(nums(&[1., 20., 30., 20.]))
        );
        assert!(list(K::SetReplaceMembers, &[&values, &nums(&[2.]), &[]]).is_err());
        let a = nums(&[1., 2.]);
        let b = nums(&[7., 8., 9.]);
        assert_eq!(
            list(K::SetCrossA, &[&a, &b]),
            Ok(nums(&[1., 1., 1., 2., 2., 2.]))
        );
        assert_eq!(
            list(K::SetCrossB, &[&a, &b]),
            Ok(nums(&[7., 8., 9., 7., 8., 9.]))
        );
        let big = nums(&vec![0.; 200]);
        assert!(list(K::SetCrossA, &[&big, &big]).is_err());
        assert_eq!(
            list(K::SetMatchLength, &[&a, &b, &nums(&[0.])]),
            Ok(nums(&[1., 2., 2.]))
        );
        assert_eq!(
            list(K::SetMatchLength, &[&b, &a, &nums(&[1.])]),
            Ok(nums(&[7., 8.]))
        );
        assert_eq!(
            list(K::SetMatchLength, &[&[], &a, &nums(&[0.])]),
            Ok(Vec::new())
        );
    }

    #[test]
    fn set_majority_deduplicates_votes_and_preserves_first_occurrence() {
        let a = nums(&[3., 1., 1., 2.]);
        let b = nums(&[2., 4., 3., 3.]);
        let c = nums(&[5., 4., 1.]);
        assert_eq!(
            list(K::SetMajority, &[&a, &b, &c]),
            Ok(nums(&[3., 1., 2., 4.]))
        );
        // Repetitions within a single source are never counted as two votes.
        assert_eq!(
            list(K::SetMajority, &[&nums(&[7., 7.]), &[], &[]]),
            Ok(Vec::new())
        );
        assert_eq!(
            list(K::SetMajority, &[&[], &nums(&[2.]), &nums(&[2.])]),
            Ok(nums(&[2.]))
        );
        assert_eq!(
            list(K::SetMajority, &[&nums(&[-0.]), &nums(&[0.]), &[]]),
            Ok(nums(&[-0.]))
        );
    }

    #[test]
    fn set_majority_handles_points_mixed_types_and_invalid_values() {
        let point = pts(&[[1., 2., 3.]]);
        let a = [nums(&[1.]), point.clone()].concat();
        let b = [point.clone(), nums(&[9.])].concat();
        let c = nums(&[1., 8.]);
        assert_eq!(list(K::SetMajority, &[&a, &b, &c]), Ok(a));
        assert!(list(K::SetMajority, &[&nums(&[f64::NAN]), &[], &[]]).is_err());
    }

    #[test]
    fn set_cross_honours_cancellation() {
        let values = nums(&[1., 2.]);
        for kind in [K::SetCrossA, K::SetCrossB] {
            assert!(run_list(kind, &[&values, &values], &|| true).is_err());
            assert_eq!(list(kind, &[&[], &values]), Ok(Vec::new()));
        }
    }

    #[test]
    fn stream_filter_and_gate_route_whole_trees() {
        let a = tree(&[(&[0], &[1.]), (&[1], &[2.])]);
        let b = tree(&[(&[5], &[9.])]);
        assert_eq!(
            run(K::StreamFilter, &[setting_tree(0.), a.clone(), b.clone()]),
            Ok(a.clone())
        );
        assert_eq!(
            run(K::StreamFilter, &[setting_tree(1.), a.clone(), b.clone()]),
            Ok(b)
        );
        assert!(run(K::StreamFilter, &[setting_tree(2.), a.clone(), a.clone()]).is_err());
        assert_eq!(
            run(
                K::StreamGate,
                &[setting_tree(2.), a.clone(), setting_tree(2.)]
            ),
            Ok(a.clone())
        );
        assert_eq!(
            run(K::StreamGate, &[setting_tree(1.), a, setting_tree(2.)]),
            Ok(Tree::default())
        );
    }

    #[test]
    fn tree_clean_reverse_and_explode() {
        let t = tree(&[(&[0], &[1.]), (&[1], &[]), (&[2], &[3., 4.])]);
        assert_eq!(
            run(K::TreeClean, &[t.clone(), setting_tree(1.)]),
            Ok(tree(&[(&[0], &[1.]), (&[2], &[3., 4.])]))
        );
        assert_eq!(
            run(K::TreeClean, &[t.clone(), setting_tree(0.)]),
            Ok(t.clone())
        );
        assert_eq!(
            run(K::TreeReverseBranches, std::slice::from_ref(&t)),
            Ok(tree(&[(&[0], &[3., 4.]), (&[1], &[]), (&[2], &[1.])]))
        );
        assert_eq!(
            run(
                K::TreeExplodeIndex,
                &[t.clone(), setting_tree(2.), setting_tree(0.)]
            ),
            Ok(tree(&[(&[2], &[3., 4.])]))
        );
        assert_eq!(
            run(
                K::TreeExplodeIndex,
                &[t.clone(), setting_tree(4.), setting_tree(1.)]
            ),
            Ok(tree(&[(&[1], &[])]))
        );
        assert!(
            run(
                K::TreeExplodeIndex,
                &[t, setting_tree(3.), setting_tree(0.)]
            )
            .is_err()
        );
        assert_eq!(
            run(
                K::TreeExplodeIndex,
                &[Tree::default(), setting_tree(0.), setting_tree(0.)]
            ),
            Ok(Tree::default())
        );
    }

    #[test]
    fn path_index_length_and_merge() {
        let t = tree(&[(&[3, 7], &[1.]), (&[4, 8, 2], &[2.])]);
        let level0 = run(
            K::TreePathIndex,
            &[t.clone(), setting_tree(0.), setting_tree(0.)],
        );
        assert_eq!(level0, Ok(tree(&[(&[3, 7], &[3.]), (&[4, 8, 2], &[4.])])));
        let last = run(
            K::TreePathIndex,
            &[t.clone(), setting_tree(0.), setting_tree(1.)],
        );
        assert_eq!(last, Ok(tree(&[(&[3, 7], &[7.]), (&[4, 8, 2], &[2.])])));
        assert!(
            run(
                K::TreePathIndex,
                &[t.clone(), setting_tree(2.), setting_tree(0.)]
            )
            .is_err()
        );
        assert_eq!(
            run(K::TreePathLength, &[t]),
            Ok(tree(&[(&[3, 7], &[2.]), (&[4, 8, 2], &[3.])]))
        );
        let a = tree(&[(&[0], &[1.])]);
        let b = tree(&[(&[0], &[2.]), (&[1], &[3.])]);
        let c = tree(&[(&[1], &[4.])]);
        let d = tree(&[(&[2], &[5.])]);
        assert_eq!(
            run(K::TreeMergeMany, &[a, b, c, d]),
            Ok(tree(&[(&[0], &[1., 2.]), (&[1], &[3., 4.]), (&[2], &[5.])]))
        );
    }
}
