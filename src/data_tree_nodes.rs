//! Single-output graph adapters for the data-tree API.
//! Multiple-output operations remain in the public API until graph wiring has port IDs.
mod tree_extract;
use crate::data_tree as dt;
use crate::engine::cancelled;
use crate::gh_nodes::list_ops;
use crate::model::*;
use std::borrow::{Borrow, Cow};

/// Numeric input inversion is persisted using the existing reserved parameter map.
pub const INVERT_PREFIX: &str = "__input_invert:";

pub fn supports_invert(kind: NodeKind, key: &str) -> bool {
    supports_transform(kind)
        && kind
            .spec()
            .inputs
            .iter()
            .any(|spec| spec.key == key && spec.kind == DataType::Number)
}

/// Validate the reserved, non-executable tree settings shared by native graphs
/// and the structured API. `false` means that this is an ordinary parameter.
pub fn validate_parameter(kind: NodeKind, key: &str, value: f64) -> Result<bool, String> {
    // The repetition count of a loop node is not a spec input; it is checked here.
    if kind == NodeKind::ClusterLoop && key == crate::cluster::LOOP_COUNT_KEY {
        crate::cluster::check_loop_count(value)?;
        return Ok(true);
    }
    if let Some(port) = key.strip_prefix(INVERT_PREFIX) {
        if !supports_invert(kind, port) || !matches!(value, 0. | 1.) {
            return Err("入力反転の設定が無効です。".into());
        }
        return Ok(true);
    }
    if key == dt::MATCH_PARAM {
        if !supports_matching(kind) {
            return Err("このノードはデータ照合を変更できません。".into());
        }
        dt::MatchMode::from_number(value)?;
        return Ok(true);
    }
    if let Some(port) = key.strip_prefix(dt::PORT_PREFIX) {
        if !supports_transform(kind) || !kind.spec().inputs.iter().any(|s| s.key == port) {
            return Err("データツリー変換のポートが無効です。".into());
        }
        dt::PortTransform::from_number(value)?;
        return Ok(true);
    }
    if let Some(port) = key.strip_prefix(dt::WIRE_PREFIX) {
        if !kind.spec().inputs.iter().any(|s| s.key == port) {
            return Err("ワイヤ表示のポートが無効です。".into());
        }
        if !matches!(value, 0. | 1. | 2.) {
            return Err("ワイヤ表示の値が無効です。".into());
        }
        return Ok(true);
    }
    Ok(false)
}

macro_rules! node {
    ($name:ident,$label:literal,$description:literal,$keywords:literal,$inputs:expr,$output:expr) => {
        static $name: NodeSpec = NodeSpec {
            label: $label,
            category: "データ",
            description: $description,
            keywords: $keywords,
            inputs: $inputs,
            output: $output,
        };
    };
}
const TREE: InputSpec = g("tree", "ツリー", DataType::Any);
const LIST: InputSpec = g("list", "リスト", DataType::Any);
const NUMBERS: InputSpec = g("list", "数値リスト", DataType::Number);
const A: InputSpec = g("a", "データ A", DataType::Any);
const B: InputSpec = g("b", "データ B", DataType::Any);
const LIMIT: f64 = MAX_ITEMS as f64;
node!(
    SIMPLIFY,
    "枝の簡略化",
    "共通のパス成分を取り除きます。",
    "simplify tree 共通 パス",
    &[TREE],
    DataType::Any
);
node!(
    TRIM,
    "枝の階層を縮める",
    "末尾の階層を削り、同じパスのデータを連結します。",
    "trim tree path 階層",
    &[TREE, i("levels", "階層数", 1., 0., 32.)],
    DataType::Any
);
node!(
    PRUNE,
    "枝の件数で選別",
    "枝ごとの要素数が最小〜最大（両端を含む）に入る枝だけを残します。最大件数 0 は上限なし、最小件数 0 は明示的な空枝も残します。存在しないパスは作らず、残す枝のパスと要素順を保ちます。",
    "prune tree empty 空枝 短い枝 長い枝 件数 フィルター",
    &[
        TREE,
        i("min", "最小件数", 1., 0., LIMIT),
        i("max", "最大件数 (0=上限なし)", 0., 0., LIMIT)
    ],
    DataType::Any
);
node!(
    MERGE,
    "データを結合",
    "同じパスの A と B を連結します。メッシュの結合とは別の処理です。",
    "merge tree data 結合",
    &[A, B],
    DataType::Any
);
node!(
    ENTWINE,
    "データを編み合わせる",
    "入力別の枝番号を先頭に付けます。フラット化は個別に指定できます。",
    "entwine tree prefix 枝",
    &[A, B],
    DataType::Any
);
node!(
    FLIP,
    "ツリーの転置",
    "同じ親を持つ長方形データの行と列を入れ替えます。",
    "flip matrix transpose tree 行列",
    &[TREE],
    DataType::Any
);
node!(
    UNFLATTEN,
    "枝構造を復元",
    "ガイドのパスと件数でデータを再分割します。件数が異なる場合はエラーです。",
    "unflatten tree guide 復元",
    &[A, g("guide", "ガイド", DataType::Any)],
    DataType::Any
);
node!(
    PATH_MAP,
    "パスマッパー",
    "A〜Z のパス変数、(i) の要素index、item_count/path_count/path_index と安全な算術・条件式でパスを再配置します。複数規則は | で区切ります。任意コードは実行しません。",
    "path mapper replace paths item_count path_count path_index index 式 パス 置換",
    &[TREE],
    DataType::Any
);
node!(
    PARTITION,
    "リスト分割",
    "各枝のリストを指定サイズで分割します。サイズ列は循環し、余りは最後の子枝に入ります。",
    "partition list chunks 分割",
    &[TREE, i("size", "サイズ", 2., 1., LIMIT)],
    DataType::Any
);
node!(
    BRANCH,
    "指定した枝",
    "パス入力の各枝を1つのパスとして扱い、指定された枝を抽出します。元のパスを保持します。",
    "tree branch path multiple sparse 枝 取得",
    &[TREE, g("path", "パスの整数リスト", DataType::Number)],
    DataType::Any
);
node!(
    ITEM,
    "ツリー項目",
    "複数のパスと番号から要素を取得します。折り返しを有効にすると、範囲外の番号を枝の長さで循環させます。",
    "tree item path index wrap multiple 要素",
    &[
        TREE,
        g("path", "パスの整数リスト", DataType::Number),
        i("index", "番号", 0., -LIMIT, LIMIT),
        i("wrap", "折り返す", 0., 0., 1.)
    ],
    DataType::Any
);
node!(
    STATS,
    "枝ごとの件数",
    "各パスにその枝の要素数を返します。パスと枝数は値ビューに表示されます。",
    "tree statistics count 枝 件数",
    &[TREE],
    DataType::Number
);
node!(
    CULL_NTH,
    "N番目ごとに間引く",
    "N 番目、2N 番目…の要素を取り除きます。",
    "cull nth 間引き",
    &[LIST, i("n", "間隔", 2., 1., LIMIT)],
    DataType::Any
);
node!(
    CULL_INDEX,
    "番号で間引く",
    "指定した複数の番号の要素を取り除きます。",
    "cull index remove 間引き",
    &[
        LIST,
        i("index", "番号", 0., -LIMIT, LIMIT),
        i("wrap", "折り返す", 1., 0., 1.)
    ],
    DataType::Any
);
node!(
    DUPLICATE,
    "データを複製",
    "リスト全体を指定回数連結します。",
    "duplicate data list 複製",
    &[LIST, i("count", "回数", 2., 0., LIMIT)],
    DataType::Any
);
node!(
    REPEAT,
    "データを繰り返す",
    "リストを繰り返し、指定した要素数で止めます。",
    "repeat data pattern 繰り返し",
    &[LIST, i("count", "全体の件数", 10., 0., LIMIT)],
    DataType::Any
);
node!(
    SUM,
    "合計",
    "各枝に総和を1個返します。空枝は0。GrasshopperのResult (R) に相当し、途中経過は「累積和」を使用します。",
    "mass addition result sum total 合計 総和",
    &[NUMBERS],
    DataType::Number
);
node!(
    PRODUCT,
    "総積",
    "各枝の数値を掛け合わせます。",
    "mass multiplication product 総積",
    &[NUMBERS],
    DataType::Number
);
node!(
    REPLACE,
    "要素を置換",
    "指定番号の要素を置き換えます。番号リストに値を繰り返して対応させます。",
    "replace items list 置換",
    &[
        LIST,
        i("index", "番号", 0., -LIMIT, LIMIT),
        g("value", "置換するデータ", DataType::Any),
        i("wrap", "折り返す", 0., 0., 1.)
    ],
    DataType::Any
);
node!(
    INSERT,
    "要素を挿入",
    "元リストの位置にデータを挿入します。同じ位置は入力順です。折り返す場合は末尾の挿入位置も含めて循環します。",
    "insert items list 挿入",
    &[
        LIST,
        i("index", "番号", 0., -LIMIT, LIMIT),
        g("value", "挿入するデータ", DataType::Any),
        i("wrap", "折り返す", 0., 0., 1.)
    ],
    DataType::Any
);
node!(
    MEMBER,
    "要素の出現位置",
    "値が完全一致する全番号を検索します。見つからない場合は番号を返しません。Grasshopper の Item Index のような参照同一性の検索ではなく、出現数の出力もありません。",
    "member index item index 検索",
    &[LIST, g("member", "探すデータ", DataType::Any)],
    DataType::Number
);
node!(
    REDUCE,
    "ランダムに間引く",
    "シードで選んだ要素を取り除き、残りの順序を維持します。",
    "random reduce seed 間引き",
    &[
        LIST,
        i("count", "除く件数", 1., 0., LIMIT),
        i("seed", "シード", 1., 0., 100000.)
    ],
    DataType::Any
);
node!(
    JITTER,
    "シャッフル",
    "決定的なシードと割合で順序を変えます。",
    "jitter shuffle seed 乱数",
    &[
        LIST,
        n("amount", "割合", 1., 0., 1., 0.01),
        i("seed", "シード", 1., 0., 100000.)
    ],
    DataType::Any
);

node!(
    NULL_VALUE,
    "Null",
    "Null（値がないこと）を 1 つ出します。データのない空の枝とは別物です。",
    "null empty nothing 空 ヌル 値なし",
    &[],
    DataType::Null
);
node!(
    CONSTRUCT_PATH,
    "パスを作る",
    "各枝の整数（0 以上）を順に並べ、1 つのパスにします。番号は 1 から 32 個までです。空の枝は空のままです。",
    "construct path make パス 作る 番号",
    &[TREE],
    DataType::Path
);
node!(
    PATH_COMPARE,
    "パスを比べる",
    "2 つのパスを同じ位置どうしで比べ、同じなら 1、違えば 0 を出します。枝の対応はデータ照合の規則に従います。",
    "path compare equal パス 比較 同じ",
    &[
        g("a", "パス A", DataType::Path),
        g("b", "パス B", DataType::Path)
    ],
    DataType::Number
);
node!(
    IS_NULL,
    "Null を判定",
    "各データが Null なら 1、そうでなければ 0 を出します。枝の形はそのまま残ります。",
    "is null empty 判定 Null 空",
    &[TREE],
    DataType::Number
);
node!(
    REPLACE_NULL,
    "Null を置換",
    "Null のデータを、置換用ツリーの同じ枝・同じ位置のデータに置き換えます。置換用の枝が足りない場合は最後の枝を使います。",
    "replace null empty 置換 Null",
    &[TREE, g("replacement", "置換するデータ", DataType::Any)],
    DataType::Any
);
node!(
    REPLACE_PATHS,
    "パスを置き換える",
    "各枝のパスを、置換用パスの同じ順番の枝の最初のパスに変えます。同じパスになった枝は順番どおりに連結します。",
    "replace paths path 置換 パス",
    &[TREE, g("paths", "置き換えるパス", DataType::Path)],
    DataType::Any
);

pub fn spec(kind: NodeKind) -> Option<&'static NodeSpec> {
    use NodeKind::*;
    Some(match kind {
        SimplifyTree => &SIMPLIFY,
        TrimTree => &TRIM,
        PruneTree => &PRUNE,
        MergeTree => &MERGE,
        EntwineTree => &ENTWINE,
        FlipMatrix => &FLIP,
        UnflattenTree => &UNFLATTEN,
        PathMapper => &PATH_MAP,
        PartitionList => &PARTITION,
        TreeBranch => &BRANCH,
        TreeItem => &ITEM,
        TreeStatistics => &STATS,
        CullNth => &CULL_NTH,
        CullIndex => &CULL_INDEX,
        DuplicateData => &DUPLICATE,
        RepeatData => &REPEAT,
        MassAddition => &SUM,
        MassMultiplication => &PRODUCT,
        ReplaceItems => &REPLACE,
        InsertItems => &INSERT,
        MemberIndex => &MEMBER,
        RandomReduce => &REDUCE,
        Jitter => &JITTER,
        NullValue => &NULL_VALUE,
        ConstructPath => &CONSTRUCT_PATH,
        PathCompare => &PATH_COMPARE,
        IsNull => &IS_NULL,
        ReplaceNull => &REPLACE_NULL,
        ReplacePaths => &REPLACE_PATHS,
        _ => return None,
    })
}

pub fn is_tree_kind(kind: NodeKind) -> bool {
    use NodeKind::*;
    matches!(
        kind,
        SimplifyTree
            | TrimTree
            | PruneTree
            | MergeTree
            | EntwineTree
            | FlipMatrix
            | UnflattenTree
            | PathMapper
            | PartitionList
            | TreeBranch
            | TreeItem
            | TreeStatistics
            | NullValue
            | ConstructPath
            | PathCompare
            | IsNull
            | ReplaceNull
            | ReplacePaths
    )
}
pub fn is_list_kind(kind: NodeKind) -> bool {
    spec(kind).is_some() && !is_tree_kind(kind)
}

/// The legacy Script/Cluster evaluator is separate. Tree and list nodes have
/// their own access rules; only ordinary item nodes expose item matching modes.
pub fn supports_transform(kind: NodeKind) -> bool {
    kind != NodeKind::Script
        && kind != NodeKind::DataDam
        && !crate::cluster::is_definition_node(kind)
}
pub fn supports_matching(kind: NodeKind) -> bool {
    crate::node_access::supports_item_matching(kind)
}

/// Shared inspector metadata; never infer list access from a data type.
pub fn access_label(kind: NodeKind, index: usize) -> &'static str {
    crate::node_access::for_input(kind, index).map_or("Unknown", |a| a.label())
}

// These adapters are public API entry points as well as evaluator helpers.
// Validate before integer casts or cloning, even when no Graph is involved.
fn validate_port(spec: &InputSpec, values: &[Value]) -> Result<(), String> {
    for value in values {
        if !spec.kind.accepts(value.kind()) {
            return Err(format!(
                "「{}」には {} が必要です。",
                spec.label,
                spec.kind.label()
            ));
        }
        if spec.default.is_some() {
            let number = value.number()?;
            if number < spec.min || number > spec.max {
                return Err(format!(
                    "「{}」は {} 〜 {} の範囲です。",
                    spec.label, spec.min, spec.max
                ));
            }
            if spec.integer && number.fract() != 0. {
                return Err(format!("「{}」は整数にしてください。", spec.label));
            }
        }
    }
    Ok(())
}

fn checked_list(
    values: Cow<'_, [Value]>,
    remaining: usize,
    weight: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    if values.len() > remaining.min(MAX_ITEMS) {
        return Err("生成データの件数が上限を超えました。".into());
    }
    let mut used = 0usize;
    for value in values.iter() {
        cancelled(cancel)?;
        used = used.saturating_add(value.weight());
        if used > weight.min(MAX_TOTAL_WEIGHT / 2) {
            return Err("生成データの容量が上限を超えました。".into());
        }
    }
    Ok(values.into_owned())
}

fn first<T: Borrow<Tree>>(inputs: &[T], index: usize) -> Result<f64, String> {
    inputs
        .get(index)
        .and_then(|t| t.borrow().branches.values().flatten().next())
        .ok_or("設定の値がありません。")?
        .number()
}
fn input_path<T: Borrow<Tree>>(inputs: &[T]) -> Result<dt::Path, String> {
    let mut path = Vec::new();
    for value in inputs[1].borrow().branches.values().flatten() {
        let n = value.number()?;
        if n.fract() != 0. || n < 0. || n > i32::MAX as f64 {
            return Err("パスの各番号は非負整数です。".into());
        }
        path.push(n as u32);
        if path.len() > dt::MAX_DEPTH {
            return Err("パスが深すぎます。".into());
        }
    }
    dt::validate_path(&path)?;
    Ok(path)
}

// Partition List uses a cyclic list of positive sizes, not a scalar setting.
// Keep the existing constant-size path (including its empty-child reservations).
fn partition_list(data: &Tree, sizes: &Tree, cancel: &dyn Fn() -> bool) -> Result<Tree, String> {
    let first_pattern = sizes
        .branches
        .values()
        .next()
        .ok_or("分割サイズがありません。")?;
    if sizes.branches.values().any(Vec::is_empty) {
        return Err("分割サイズの枝が空です。".into());
    }
    if sizes.branches.len() == 1 && first_pattern.len() == 1 {
        return dt::partition(data, first_pattern[0].number()? as usize);
    }
    if data.branches.is_empty() {
        return Ok(Tree::default());
    }

    // A single size branch broadcasts without changing the source paths.
    // Multiple size branches use the existing ordinal matching policy.
    let matched: Vec<_> = if sizes.branches.len() == 1 {
        data.branches
            .iter()
            .map(|(path, values)| dt::BranchMatch {
                path: path.clone(),
                lists: vec![values.as_slice(), first_pattern.as_slice()],
            })
            .collect()
    } else {
        dt::branch_matches(&[data, sizes])?.collect()
    };

    // Reserve explicit empty paths before planning chunks. Distinct nonempty
    // parent paths produce distinct child paths, so the only collisions here
    // are with those reservations. Preflight all output before cloning values.
    let mut plan = std::collections::BTreeMap::new();
    let mut count = 0usize;
    let mut weight = 0usize;
    for branch in &matched {
        cancelled(cancel)?;
        if branch.lists[0].is_empty() {
            weight += branch.path.len() + 1;
            plan.insert(branch.path.clone(), branch.lists[0]);
        }
    }
    for branch in matched {
        cancelled(cancel)?;
        let values = branch.lists[0];
        if values.is_empty() {
            continue;
        }
        let mut path = branch.path;
        let last = path.len();
        path.push(0);
        dt::validate_path(&path)?;
        let mut start = 0;
        // All sizes were validated by run_tree before this function is called.
        for size in branch.lists[1].iter().cycle() {
            if start == values.len() {
                break;
            }
            cancelled(cancel)?;
            while plan.contains_key(&path) {
                path[last] += 1;
            }
            let end = (start + size.number()? as usize).min(values.len());
            let chunk = &values[start..end];
            count += chunk.len();
            weight = weight.saturating_add(path.len() + 1);
            for value in chunk {
                weight = weight.saturating_add(value.weight());
            }
            if plan.len() >= MAX_ITEMS || count > MAX_ITEMS || weight > MAX_TOTAL_WEIGHT / 2 {
                return Err("データツリーが容量の上限を超えました。".into());
            }
            plan.insert(path.clone(), chunk);
            path[last] += 1;
            start = end;
        }
    }
    let mut out = Tree::default();
    for (path, chunk) in plan {
        cancelled(cancel)?;
        out.branches.insert(path, chunk.to_vec());
    }
    Ok(out)
}

pub fn run_tree(node: &Node, inputs: &[Tree], cancel: &dyn Fn() -> bool) -> Result<Tree, String> {
    run_tree_borrowed(node, inputs, cancel)
}

/// Read connected Cow trees in place; only the result owns its branch storage.
/// The public owned-slice adapter and the evaluator share all validation.
pub(crate) fn run_tree_borrowed<T: Borrow<Tree>>(
    node: &Node,
    inputs: &[T],
    cancel: &dyn Fn() -> bool,
) -> Result<Tree, String> {
    if matches!(node.kind, NodeKind::TreeBranch | NodeKind::TreeItem) {
        return tree_extract::run(node, inputs, cancel);
    }
    use NodeKind::*;
    cancelled(cancel)?;
    // Keep the former two-input public adapter contract for PruneTree.
    // The graph evaluator always supplies the new third input (default 0).
    let legacy_prune = node.kind == PruneTree && inputs.len() == 2;
    if inputs.len() != node.kind.spec().inputs.len() && !legacy_prune {
        return Err("入力数が一致しません。".into());
    }
    for (spec, input) in node.kind.spec().inputs.iter().zip(inputs) {
        let input = input.borrow();
        dt::validate_topology(input)?;
        for values in input.branches.values() {
            validate_port(spec, values)?;
        }
    }
    if node.kind == NullValue {
        return Ok(Tree::single(Value::Null));
    }
    let t = inputs.first().ok_or("ツリーがありません。")?.borrow();
    let result = match node.kind {
        SimplifyTree => dt::simplify(t),
        TrimTree => dt::trim(t, first(inputs, 1)? as usize),
        PruneTree => {
            let min = first(inputs, 1)? as usize;
            let max = if legacy_prune {
                0
            } else {
                first(inputs, 2)? as usize
            };
            if max != 0 && max < min {
                return Err("最大件数は最小件数以上にしてください。".into());
            }
            let mut out = Tree::default();
            for (path, values) in &t.branches {
                cancelled(cancel)?;
                if values.len() >= min && (max == 0 || values.len() <= max) {
                    out.branches.insert(path.clone(), values.clone());
                }
            }
            Ok(out)
        }
        MergeTree => dt::merge_iter(inputs.iter().map(Borrow::borrow)),
        EntwineTree => dt::entwine_iter(inputs.iter().map(Borrow::borrow)),
        FlipMatrix => dt::flip_matrix(t),
        UnflattenTree => dt::unflatten(t, inputs[1].borrow()),
        PathMapper => dt::path_mapper(t, &node.script),
        PartitionList => partition_list(t, inputs[1].borrow(), cancel),
        TreeBranch | TreeItem => {
            let p = input_path(inputs)?;
            let v = dt::branch(t, &p).ok_or("指定した枝がありません。")?;
            let items = if node.kind == TreeItem {
                vec![
                    v.get(first(inputs, 2)? as usize)
                        .ok_or("指定した要素がありません。")?
                        .clone(),
                ]
            } else {
                v.to_vec()
            };
            Ok(Tree {
                branches: [(p, items)].into(),
            })
        }
        TreeStatistics => Ok(Tree {
            branches: t
                .branches
                .iter()
                .map(|(p, values)| (p.clone(), vec![Value::Number(values.len() as f64)]))
                .collect(),
        }),
        ConstructPath => construct_paths(t, cancel),
        IsNull => null_flags(t, cancel),
        PathCompare => compare_paths(inputs, cancel),
        ReplaceNull => replace_nulls(inputs, cancel),
        ReplacePaths => replace_paths(
            t,
            inputs
                .get(1)
                .ok_or("置き換えるパスがありません。")?
                .borrow(),
            cancel,
        ),
        _ => Err("ツリーノードではありません。".into()),
    }?;
    cancelled(cancel)?;
    dt::validate_topology(&result)?;
    Ok(result)
}

/// One item as a path index: a whole number from 0 to `i32::MAX`.
fn path_index(value: &Value) -> Result<u32, String> {
    match value {
        Value::Number(v) if v.fract() == 0. && (0. ..=i32::MAX as f64).contains(v) => Ok(*v as u32),
        _ => Err("パスの番号は 0 以上の整数にしてください。".into()),
    }
}

fn path_of(value: &Value) -> Result<&[u32], String> {
    match value {
        Value::Path(p) => Ok(p.as_slice()),
        _ => Err("パスではないデータがあります。".into()),
    }
}

fn construct_paths(tree: &Tree, cancel: &dyn Fn() -> bool) -> Result<Tree, String> {
    let mut out = Tree::default();
    for (path, values) in &tree.branches {
        cancelled(cancel)?;
        if values.is_empty() {
            out.branches.insert(path.clone(), Vec::new());
            continue;
        }
        let indices = values
            .iter()
            .map(path_index)
            .collect::<Result<Vec<u32>, String>>()?;
        dt::validate_path(&indices)?;
        out.branches
            .insert(path.clone(), vec![Value::Path(indices)]);
    }
    Ok(out)
}

fn null_flags(tree: &Tree, cancel: &dyn Fn() -> bool) -> Result<Tree, String> {
    let mut out = Tree::default();
    for (path, values) in &tree.branches {
        cancelled(cancel)?;
        let flags: Vec<Value> = values
            .iter()
            .map(|v| Value::Number(if matches!(v, Value::Null) { 1. } else { 0. }))
            .collect();
        out.branches.insert(path.clone(), flags);
    }
    Ok(out)
}

/// Branch matching over borrowed (Cow or owned) input trees.
fn borrowed_matches<T: Borrow<Tree>>(inputs: &[T]) -> Result<Vec<dt::BranchMatch<'_>>, String> {
    if inputs.len() > 64 {
        return Err("入力数の上限を超えました。".into());
    }
    let refs: Vec<&Tree> = inputs.iter().map(Borrow::borrow).collect();
    Ok(dt::branch_matches(&refs)?.collect())
}

fn compare_paths<T: Borrow<Tree>>(inputs: &[T], cancel: &dyn Fn() -> bool) -> Result<Tree, String> {
    let mut out = Tree::default();
    for m in borrowed_matches(inputs)? {
        cancelled(cancel)?;
        let pairs = dt::ItemMatches::new(&m.lists, dt::MatchMode::Longest, MAX_ITEMS)?;
        let mut flags = Vec::new();
        for pair in pairs {
            cancelled(cancel)?;
            let (Some(a), Some(b)) = (pair.first().copied(), pair.get(1).copied()) else {
                return Err("比べるデータが揃っていません。".into());
            };
            let same = path_of(a)? == path_of(b)?;
            flags.push(Value::Number(if same { 1. } else { 0. }));
        }
        out.branches.insert(m.path, flags);
    }
    Ok(out)
}

fn replace_nulls<T: Borrow<Tree>>(inputs: &[T], cancel: &dyn Fn() -> bool) -> Result<Tree, String> {
    let mut out = Tree::default();
    for m in borrowed_matches(inputs)? {
        cancelled(cancel)?;
        let own = m.lists.first().copied().unwrap_or_default();
        let other = m.lists.get(1).copied().unwrap_or_default();
        let mut items = Vec::with_capacity(own.len());
        for (j, value) in own.iter().enumerate() {
            cancelled(cancel)?;
            if !matches!(value, Value::Null) {
                items.push(value.clone());
                continue;
            }
            let partner = other
                .get(j)
                .or_else(|| other.last())
                .ok_or("置き換えるデータがありません。")?;
            if matches!(partner, Value::Null) {
                return Err("置き換えるデータも Null です。".into());
            }
            items.push(partner.clone());
        }
        out.branches.insert(m.path, items);
    }
    Ok(out)
}

fn replace_paths(tree: &Tree, paths: &Tree, cancel: &dyn Fn() -> bool) -> Result<Tree, String> {
    let partners: Vec<&[Value]> = paths.branches.values().map(Vec::as_slice).collect();
    let last = partners.last().copied();
    let mut out = Tree::default();
    for (i, (_, values)) in tree.branches.iter().enumerate() {
        cancelled(cancel)?;
        let partner = partners
            .get(i)
            .copied()
            .or(last)
            .ok_or("置き換えるパスがありません。")?;
        let new_path = match partner.first() {
            Some(Value::Path(p)) => p.clone(),
            Some(_) => return Err("置き換えるデータはパスにしてください。".into()),
            None => return Err("置き換えるパスがありません。".into()),
        };
        dt::validate_path(&new_path)?;
        out.branches
            .entry(new_path)
            .or_default()
            .extend(values.iter().cloned());
    }
    Ok(out)
}

fn setting(lists: &[&[Value]], index: usize) -> Result<f64, String> {
    lists
        .get(index)
        .and_then(|v| v.first())
        .ok_or("設定がありません。")?
        .number()
}
/// Item index used by the node-local tree selectors; `wrap` cycles it.
fn index_of(n: f64, len: usize, wrap: bool) -> Result<usize, String> {
    if len == 0 {
        return Err("空のリストに番号はありません。".into());
    }
    if !n.is_finite() || n.fract() != 0. || n < -(MAX_ITEMS as f64) || n > MAX_ITEMS as f64 {
        return Err("番号は範囲内の整数にしてください。".into());
    }
    let n = n as i64;
    if wrap {
        Ok(n.rem_euclid(len as i64) as usize)
    } else if n >= 0 && n < len as i64 {
        Ok(n as usize)
    } else {
        Err(format!("番号 {n} は範囲外です。"))
    }
}
fn check_count(n: usize) -> Result<(), String> {
    if n > MAX_ITEMS {
        Err("リストの件数が上限を超えました。".into())
    } else {
        Ok(())
    }
}
fn repeat(
    list: &[Value],
    count: usize,
    remaining: usize,
    weight: usize,
) -> Result<Vec<Value>, String> {
    if list.is_empty() {
        return Ok(Vec::new());
    }
    check_count(count)?;
    if count > remaining {
        return Err("残りのデータ件数が不足しています。".into());
    }
    let cycle_weight = list
        .iter()
        .fold(0usize, |w, v| w.saturating_add(v.weight()));
    let estimate = cycle_weight
        .saturating_mul(count / list.len())
        .saturating_add(
            list[..count % list.len()]
                .iter()
                .fold(0usize, |w, v| w.saturating_add(v.weight())),
        );
    if estimate > weight {
        return Err("複製データの容量が上限を超えました。".into());
    }
    Ok(list.iter().cycle().take(count).cloned().collect())
}
pub fn run_list(
    kind: NodeKind,
    lists: &[&[Value]],
    remaining: usize,
    weight: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    use NodeKind::*;
    cancelled(cancel)?;
    // The original public adapter accepted three inputs for Insert Items.
    let legacy_insert = kind == InsertItems && lists.len() == 3;
    if lists.len() != kind.spec().inputs.len() && !legacy_insert {
        return Err("入力数が一致しません。".into());
    }
    for (spec, values) in kind.spec().inputs.iter().zip(lists) {
        if values.len() > MAX_ITEMS {
            return Err("入力リストが長すぎます。".into());
        }
        validate_port(spec, values)?;
    }
    let list = lists.first().copied().unwrap_or(&[]);
    let len = list.len();
    let output: Result<Vec<Value>, String> = match kind {
        MassAddition | MassMultiplication => {
            // Keep the legacy node IDs and branch/budget contracts, but share
            // cancellation-aware numerical aggregation with the math nodes.
            // A large intermediate is not necessarily a non-finite final sum
            // or product, and small terms must survive later cancellation.
            crate::math_nodes::run_list(
                if kind == MassAddition {
                    Summation
                } else {
                    Product
                },
                lists,
                cancel,
            )
        }
        _ if len == 0 && kind != InsertItems => Ok(Vec::new()),
        CullNth => {
            let n = setting(lists, 1)? as usize;
            if n == 0 {
                return Err("間隔は 1 以上です。".into());
            }
            Ok(list
                .iter()
                .enumerate()
                .filter(|(i, _)| (i + 1) % n != 0)
                .map(|(_, v)| v.clone())
                .collect())
        }
        CullIndex => {
            let wrap = setting(lists, 2)? != 0.;
            if lists[1].is_empty() {
                return checked_list(Cow::Borrowed(list), remaining, weight, cancel);
            }
            list_ops::cull_indices(list, lists[1], wrap, cancel)
        }
        DuplicateData => repeat(
            list,
            len.checked_mul(setting(lists, 1)? as usize)
                .ok_or("複製件数が大きすぎます。")?,
            remaining,
            weight,
        ),
        RepeatData => repeat(list, setting(lists, 1)? as usize, remaining, weight),
        ReplaceItems => {
            let wrap = setting(lists, 3)? != 0.;
            if lists[1].is_empty() {
                return checked_list(Cow::Borrowed(list), remaining, weight, cancel);
            }
            list_ops::replace_items(list, lists[1], lists[2], wrap, cancel)
        }
        InsertItems => {
            if lists[1].is_empty() {
                return checked_list(Cow::Borrowed(list), remaining, weight, cancel);
            }
            if lists[2].is_empty() {
                return Err("挿入データがありません。".into());
            }
            let count = len
                .checked_add(lists[1].len())
                .ok_or("挿入件数が多すぎます。")?;
            check_count(count)?;
            if count > remaining {
                return Err("挿入件数が上限を超えました。".into());
            }
            let wrap = !legacy_insert && setting(lists, 3)? != 0.;
            list_ops::insert_items(list, lists[1], lists[2], wrap, cancel)
        }
        MemberIndex => {
            crate::set_ops::member_indices(list, lists[1], remaining.min(MAX_ITEMS), cancel)
        }
        RandomReduce | Jitter => {
            let mut rng = crate::gh_nodes::Rng::new(setting(lists, 2)? as u64);
            let mut indices: Vec<_> = (0..len).collect();
            // Deterministic Fisher-Yates, no OS randomness.
            let swaps = if kind == Jitter {
                (setting(lists, 1)? * len as f64).round() as usize
            } else {
                len
            };
            for i in (0..len).rev().take(swaps) {
                cancelled(cancel)?;
                let j = ((rng.next_f64() * (i + 1) as f64) as usize).min(i);
                indices.swap(i, j);
            }
            if kind == RandomReduce {
                indices.truncate(len.saturating_sub(setting(lists, 1)? as usize));
                indices.sort_unstable();
            }
            Ok(indices.into_iter().map(|i| list[i].clone()).collect())
        }
        _ => Err("リストノードではありません。".into()),
    };
    checked_list(Cow::Owned(output?), remaining, weight, cancel)
}
