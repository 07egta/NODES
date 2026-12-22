//! Pure helpers for the node search popup, the recently used list, grid snapping,
//! the saved theme choice and the shortcut cheat-sheet. No egui drawing happens here,
//! so the ranking and persistence rules can be unit tested on their own.

use crate::theme;
use nodes::model::{DataType, Graph, Node, NodeId, NodeKind};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;

#[path = "component_search_index.rs"]
mod component_search_index;
use component_search_index::SearchCatalog;

/// How many recently added nodes are remembered (newest first).
pub const RECENT_LIMIT: usize = 8;
/// Bonus per position in the recent list: the newest node gets `RECENT_LIMIT * RECENT_STEP`.
const RECENT_STEP: i32 = 4;
/// Typo tolerance (subsequence match) is only used for tokens at least this long.
const MIN_FUZZY_CHARS: usize = 3;

/// Give a field the keyboard and keep `pending` until it really holds it.
///
/// A window's first frame only measures its size: a focus request made there is
/// dropped, and everything typed right after opening the window was lost.
pub fn focus_until_held(response: &eframe::egui::Response, pending: &mut bool) {
    if !*pending {
        return;
    }
    // Losing focus means it was held: Enter on the first frame after opening must submit,
    // not be undone by taking the focus back.
    if response.has_focus() || response.lost_focus() {
        *pending = false;
    } else {
        response.request_focus();
        response.ctx.request_repaint();
    }
}

/// True once when Escape should close this window: it is the front window, and nothing
/// above it (a question, a menu, a list) wants the key first.
pub fn escape_closes(ctx: &eframe::egui::Context, window: Option<&eframe::egui::Response>) -> bool {
    use eframe::egui::{Key, Modifiers, Order, Popup};
    let Some(window) = window else {
        return false;
    };
    // Closed windows stay in egui's stacking order, so only visible ones count.
    let front = ctx.memory(|m| {
        m.top_modal_layer().is_none()
            && m.layer_ids()
                .filter(|l| l.order == Order::Middle && m.areas().is_visible(l))
                .last()
                == Some(window.layer_id)
    });
    front
        && !Popup::is_any_open(ctx)
        && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
}

/// Lower-cases ASCII, turns full-width spaces into spaces and katakana into hiragana,
/// so that「マル」「まる」「Maru」-style input can be compared on one footing.
pub fn normalize(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\u{3000}' => ' ',
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0)
                .unwrap_or(c)
                .to_ascii_lowercase(),
            'ァ'..='ヶ' => char::from_u32(c as u32 - 0x60).unwrap_or(c),
            _ => c.to_ascii_lowercase(),
        })
        .collect()
}

/// Expand half-width Japanese kana only for node discovery. Keep the shared
/// command-palette normalization unchanged and retain its existing ASCII,
/// whitespace and katakana-to-hiragana rules for node search.
fn normalize_node_search(text: &str) -> String {
    if !text.chars().any(|c| ('\u{ff61}'..='\u{ff9d}').contains(&c)) {
        return normalize(text);
    }
    // U+FF61 through U+FF9D, in code point order. Standalone marks are
    // preserved; only valid adjacent voiced/semi-voiced pairs are composed.
    const WIDE: &str = "。「」、・ヲァィゥェォャュョッーアイウエオカキクケコサシスセソタチツテトナニヌネノハヒフヘホマミムメモヤユヨラリルレロワン";
    let mut chars = text.chars().peekable();
    let mut expanded = String::with_capacity(text.len());
    while let Some(c) = chars.next() {
        if !('\u{ff61}'..='\u{ff9d}').contains(&c) {
            expanded.push(c);
            continue;
        }
        let wide = WIDE.chars().nth((c as u32 - 0xff61) as usize).unwrap_or(c);
        let voiced = match (wide, chars.peek().copied()) {
            ('ウ', Some('ﾞ')) => Some('ヴ'),
            ('ワ', Some('ﾞ')) => Some('ヷ'),
            ('ヲ', Some('ﾞ')) => Some('ヺ'),
            (kana, Some('ﾞ')) if "カキクケコサシスセソタチツテトハヒフヘホ".contains(kana) => {
                char::from_u32(kana as u32 + 1)
            }
            (kana, Some('ﾟ')) if "ハヒフヘホ".contains(kana) => {
                char::from_u32(kana as u32 + 2)
            }
            _ => None,
        };
        if let Some(voiced) = voiced {
            let _ = chars.next();
            expanded.push(voiced);
        } else {
            expanded.push(wide);
        }
    }
    normalize(&expanded)
}

/// Short words people type for a node whose label is different.
fn alias(token: &str) -> &str {
    match token {
        "まる" | "えん" => "円",
        "はこ" => "箱",
        "いどう" => "移動",
        "しゅつりょく" => "出力",
        "しかく" => "長方形",
        "はなびん" | "かびん" => "花器",
        "ならべる" => "並べる",
        "おしだし" => "押し出し",
        "立体" => "ソリッド",
        "ぼろのい" => "voronoi",
        "どろねー" => "delaunay",
        "ぬるぶす" | "なーぶす" => "nurbs",
        _ => token,
    }
}

/// A small, explicit intent dictionary. These are suggestions for supported operations,
/// not a claim that the editor implements every Grasshopper component or understands
/// arbitrary Japanese sentences. No labels or aliases become persistent node IDs.
fn intent(query: &str) -> Option<&'static [NodeKind]> {
    use NodeKind::*;
    match query {
        "円を作りたい"
        | "円をつくりたい"
        | "まるを作りたい"
        | "まるをつくりたい"
        | "円を作る"
        | "円をつくる"
        | "まるを作る"
        | "まるをつくる" => Some(&[Circle]),
        "花瓶を作りたい"
        | "花瓶をつくりたい"
        | "花器を作りたい"
        | "かびんをつくりたい"
        | "花瓶を作る"
        | "花瓶をつくる"
        | "花器を作る"
        | "かびんをつくる"
        | "はなびんをつくる"
        | "vase" => Some(&[Vase]),
        "点を作りたい"
        | "点をつくりたい"
        | "点を置きたい"
        | "点を作る"
        | "点をつくる"
        | "点を置く"
        | "constructpoint" => Some(&[Point]),
        "点を並べたい" | "点をならべたい" | "点を並べる" | "点をならべる" | "点の配列" => {
            Some(&[LinearArray, RadialArray, Populate])
        }
        "面を作りたい" | "面をつくりたい" | "面を作る" | "面をつくる" => {
            Some(&[Plane, Loft])
        }
        "曲面を作りたい" | "曲面をつくりたい" | "曲面を作る" | "曲面をつくる" => {
            Some(&[Loft, Revolve])
        }
        "花瓶をねじりたい"
        | "花器をねじりたい"
        | "かびんをねじりたい"
        | "花瓶を捻りたい"
        | "ねじりたい"
        | "捻りたい"
        | "ねじる"
        | "捻る" => Some(&[Twist]),
        "箱を作りたい" | "箱をつくりたい" | "箱を作る" | "箱をつくる" | "はこをつくる" => {
            Some(&[Box])
        }
        "移動したい" | "いどうしたい" | "形を動かしたい" | "形をずらしたい" => {
            Some(&[Move])
        }
        "出力したい" | "stlに書き出したい" | "stlにしたい" => Some(&[Output]),
        "押し出したい" | "押出したい" | "おしだしたい" | "押し出す" | "押出す" | "おしだす" => {
            Some(&[Extrude])
        }
        "直線配列" | "lineararray" => Some(&[LinearArray]),
        "円形配列" | "polararray" | "radialarray" => Some(&[RadialArray]),
        "numberslider" => Some(&[Number]),
        "deconstructpoint" => Some(&[PointComponent]),
        "listlength" => Some(&[ListLength]),
        "listitem" => Some(&[ListItem]),
        "remapnumbers" => Some(&[Remap]),
        _ => None,
    }
}

/// True when every character of `needle` appears in `hay`, in order.
pub fn is_subsequence(needle: &str, hay: &str) -> bool {
    let mut rest = hay.chars();
    needle.chars().all(|n| rest.any(|h| h == n))
}

/// Score of one query token against the label, keywords and category of a node.
/// Exact substring hits outrank typo-tolerant hits. Zero means no match.
fn token_score(
    token: &str,
    label: &str,
    keywords: &str,
    category: &str,
    gh: &str,
    fuzzy: bool,
) -> i32 {
    if label == token {
        return 160;
    }
    if label.contains(token) {
        return 100;
    }
    if keywords.contains(token) {
        return 80;
    }
    if !gh.is_empty() && gh.contains(token) {
        return 85;
    }
    if category.contains(token) {
        return 25;
    }
    if fuzzy {
        if is_subsequence(token, label) {
            return 60;
        }
        if is_subsequence(token, keywords) {
            return 30;
        }
    }
    0
}

/// Grasshopper component names for the common nodes, so people who know them can search
/// in English ("Construct Point", "Polar Array"). Empty when there is no direct equivalent.
pub fn gh_name(kind: NodeKind) -> &'static str {
    use NodeKind::*;
    match kind {
        Number => "Number Slider",
        Add => "Addition",
        Subtract => "Subtraction",
        Multiply => "Multiplication",
        Divide => "Division",
        Power => "Power",
        Abs => "Absolute",
        Min => "Minimum",
        Max => "Maximum",
        Modulo => "Modulus",
        Sine => "Sine",
        Series => "Series",
        Range => "Range",
        Point => "Construct Point",
        PointComponent => "Deconstruct Point",
        Circle => "Circle",
        Polygon => "Polygon",
        Rectangle => "Rectangle",
        Helix => "Helix",
        Extrude => "Extrude",
        Loft => "Loft",
        Revolve => "Revolution",
        Sphere => "Sphere",
        Box => "Center Box",
        Cylinder => "Cylinder",
        Cone => "Cone",
        Plane => "XY Plane",
        Move => "Move",
        Rotate => "Rotate",
        Scale => "Scale",
        Mirror => "Mirror",
        LinearArray => "Linear Array",
        RadialArray => "Polar Array",
        Merge => "Merge",
        Flatten => "Flatten Tree",
        Graft => "Graft Tree",
        ListItem => "List Item",
        ListLength => "List Length",
        ReverseList => "Reverse List",
        SortList => "Sort List",
        CullPattern => "Cull Pattern",
        ShiftList => "Shift List",
        ConcatList => "Merge List",
        SubList => "Sub List",
        PartitionList => "Partition List",
        Bounds => "Bounds",
        Remap => "Remap Numbers",
        Expression => "Expression",
        Random => "Random",
        Populate => "Populate 2D",
        Distance => "Distance",
        Jitter => "Jitter",
        RemoteSend => "Remote Send",
        RemoteReceive => "Remote Receive",
        Negate => "Negative",
        Round => "Round",
        Floor => "Floor",
        Ceiling => "Ceiling",
        Factorial => "Factorial",
        Clamp => "Bounds Clamp",
        Average => "Average",
        ConstructDomain => "Construct Domain",
        CullNth => "Cull Nth",
        CullIndex => "Cull Index",
        DuplicateData => "Duplicate Data",
        ReplaceItems => "Replace Items",
        InsertItems => "Insert Items",
        SimplifyTree => "Simplify Tree",
        TrimTree => "Trim Tree",
        PruneTree => "Prune Tree",
        _ => "",
    }
}

/// "数値・点 → 曲線": the input types a node takes and the type it gives.
pub fn signature(kind: NodeKind) -> String {
    let spec = kind.spec();
    let mut inputs: Vec<&str> = Vec::new();
    for input in spec.inputs {
        let label = input.kind.label();
        if !inputs.contains(&label) {
            inputs.push(label);
        }
    }
    let from = if inputs.is_empty() {
        "なし".to_owned()
    } else {
        inputs.join("・")
    };
    format!("{from} → {}", spec.output.label())
}

/// Cached, normalized search fields: built once for the actual registered catalog.
struct SearchEntry {
    label: String,
    keywords: String,
    category: String,
    gh: String,
    english: String,
    discovery: String,
}

impl SearchEntry {
    fn new(kind: NodeKind) -> Self {
        let spec = kind.spec();
        let mut english = String::new();
        for (index, c) in format!("{kind:?}").chars().enumerate() {
            if index > 0 && c.is_ascii_uppercase() {
                english.push(' ');
            }
            english.push(c.to_ascii_lowercase());
        }
        Self {
            label: normalize_node_search(spec.label),
            keywords: normalize_node_search(spec.keywords),
            category: normalize_node_search(spec.category),
            gh: normalize_node_search(gh_name(kind)),
            english,
            discovery: normalize_node_search(crate::node_shelf::LibraryPurpose::of(kind).label()),
        }
    }

    fn score(&self, token: &str) -> i32 {
        let fuzzy = token.chars().nth(MIN_FUZZY_CHARS - 1).is_some();
        let legacy = token_score(
            token,
            &self.label,
            &self.keywords,
            &self.category,
            &self.gh,
            fuzzy,
        );
        let english = if self.english == token || self.gh == token {
            160
        } else if self.english.contains(token) {
            95
        } else if fuzzy
            && self
                .english
                .split_whitespace()
                .any(|word| is_subsequence(token, word))
        {
            45
        } else {
            0
        };
        let discovery = if self.discovery.contains(token) {
            25
        } else {
            0
        };
        legacy.max(english).max(discovery)
    }

    fn score_tokens(&self, tokens: &[String]) -> Option<i32> {
        let mut total: i32 = 0;
        for token in tokens {
            let score = self.score(token);
            if score == 0 {
                return None;
            }
            total = total.saturating_add(score);
        }
        Some(total)
    }
}

fn search_index() -> &'static SearchCatalog<NodeKind> {
    static INDEX: OnceLock<SearchCatalog<NodeKind>> = OnceLock::new();
    INDEX.get_or_init(|| {
        // Include hidden legacy aliases for existing graphs and arbitrary base
        // lists. Library visibility is still controlled by the caller.
        SearchCatalog::new(
            NodeKind::all()
                .iter()
                .copied()
                .map(|kind| (kind, SearchEntry::new(kind))),
        )
    })
}

/// Parse each query once, not once per node.
enum SearchQuery {
    Intent(&'static [NodeKind]),
    Tokens(Vec<String>, String, Vec<Option<i32>>),
    /// Nothing can match (for example a lone "を作る").
    Nothing,
}

impl SearchQuery {
    fn new(query: &str) -> Self {
        let normalized = normalize_node_search(query);
        let compact: String = normalized.chars().filter(|c| !c.is_whitespace()).collect();
        if let Some(kinds) = intent(&compact) {
            return Self::Intent(kinds);
        }
        let query = ["を作りたい", "をつくりたい", "を作る", "をつくる"]
            .iter()
            .find_map(|suffix| normalized.trim().strip_suffix(*suffix))
            .unwrap_or(&normalized);
        if query.trim().is_empty() && !normalized.trim().is_empty() {
            return Self::Nothing;
        }
        let tokens: Vec<_> = query
            .split_whitespace()
            .map(|t| alias(t).to_owned())
            .collect();
        let matches = if tokens.is_empty() {
            Vec::new()
        } else {
            search_index().matches(&tokens)
        };
        Self::Tokens(tokens, compact, matches)
    }

    fn score(&self, kind: NodeKind) -> Option<i32> {
        match self {
            Self::Intent(kinds) => kinds
                .iter()
                .position(|k| *k == kind)
                .map(|i| 400 - i as i32 * 50),
            Self::Nothing => None,
            Self::Tokens(tokens, compact, matches) => {
                if tokens.is_empty() {
                    return Some(0);
                }
                // Prefer explicit lesson names and numeric slider aliases without
                // hiding other matches (such as the number panel for "numeric").
                if matches!(
                    (kind, compact.as_str()),
                    (NodeKind::Box, "box")
                        | (NodeKind::Move, "move")
                        | (NodeKind::Output, "output")
                        | (NodeKind::Number, "numeric" | "数値すらいだー")
                ) {
                    return Some(200);
                }
                if let Some(position) = search_index().position(&kind) {
                    return matches.get(position).copied().flatten();
                }
                // Retain the previous fallback for kinds not present in all().
                // A registered miss never repeats normalization or text scoring.
                SearchEntry::new(kind).score_tokens(tokens)
            }
        }
    }
}

// A thread-local LRU avoids contention in parallel callers. Cache only immutable
// text matches, not base ordering, usage, favorites, or wire compatibility.
const SEARCH_CACHE_LIMIT: usize = 16;
const MAX_CACHED_QUERY_BYTES: usize = 512;
type SearchCache = VecDeque<(String, Rc<SearchQuery>)>;

thread_local! {
    static SEARCH_CACHE: RefCell<SearchCache> = const { RefCell::new(VecDeque::new()) };
}

fn cached_search_query(query: &str) -> Rc<SearchQuery> {
    // Long queries still work, but never occupy persistent cache storage.
    if query.len() > MAX_CACHED_QUERY_BYTES {
        return Rc::new(SearchQuery::new(query));
    }
    SEARCH_CACHE.with_borrow_mut(|cache| {
        if let Some(position) = cache.iter().position(|(key, _)| key == query)
            && let Some(hit) = cache.remove(position)
        {
            let result = Rc::clone(&hit.1);
            cache.push_front(hit);
            return result;
        }
        let result = Rc::new(SearchQuery::new(query));
        cache.push_front((query.to_owned(), Rc::clone(&result)));
        cache.truncate(SEARCH_CACHE_LIMIT);
        result
    })
}

/// Total match score of a query for one node, or None if any token fails.
pub fn query_score(kind: NodeKind, query: &str) -> Option<i32> {
    cached_search_query(query).score(kind)
}

/// Nodes of the open work that match a find query, in node order. A node matches
/// by its name, or (for text queries) by its kind label, search aliases and keywords.
/// A numeric query also matches any node whose stored setting equals that number.
pub fn find_in_graph(graph: &Graph, query: &str) -> Vec<NodeId> {
    let query = query.trim();
    if query.is_empty() {
        return Vec::new();
    }
    let needle = normalize(query);
    let number = query.parse::<f64>().ok().filter(|v| v.is_finite());
    // Component metadata is identical for every instance of a kind. Parse
    // once even for an oversized query that bypasses the persistent cache.
    let parsed = number.is_none().then(|| cached_search_query(query));
    graph
        .nodes
        .iter()
        .filter(|node| {
            let by_name = normalize(&node.name).contains(&needle);
            let by_number =
                number.is_some_and(|v| node.params.values().any(|p| (p - v).abs() < 1e-9));
            let by_kind = number.is_none()
                && (normalize(node.kind.spec().label).contains(&needle)
                    || parsed
                        .as_ref()
                        .is_some_and(|query| query.score(node.kind).is_some()));
            by_name || by_number || by_kind
        })
        .map(|node| node.id)
        .collect()
}

/// Effective type for wire-drop search and insertion. Only an enabled, unbaked
/// reroute is known to pass its source unchanged. Keep unknown branches as Any.
pub fn wire_output_type(graph: &Graph, source: NodeId) -> Option<DataType> {
    wire_output_type_with(source, |id| graph.node(id))
}

/// The canvas already indexes node IDs; reuse that index on pointer frames.
pub(crate) fn wire_output_type_with<'a>(
    source: NodeId,
    lookup: impl Fn(NodeId) -> Option<&'a Node>,
) -> Option<DataType> {
    let mut node = lookup(source)?;
    let declared = node.kind.spec().output;
    if node.kind != NodeKind::Reroute {
        return Some(declared);
    }

    // Bound per-frame work and tolerate cycles while the graph is being edited.
    const MAX_RELAY_HOPS: usize = 8;
    for depth in 0..=MAX_RELAY_HOPS {
        if node.off || node.baked.is_some() {
            return Some(declared);
        }
        if node.kind != NodeKind::Reroute {
            return Some(node.kind.spec().output);
        }
        if depth == MAX_RELAY_HOPS {
            break;
        }
        let Some(upstream) = node.inputs.get("value").and_then(|&id| lookup(id)) else {
            return Some(declared);
        };
        node = upstream;
    }
    Some(declared)
}

/// True when some input of `kind` accepts a value of type `source`.
pub fn accepts_from(kind: NodeKind, source: DataType) -> bool {
    first_compatible_input(kind, source).is_some()
}

/// Compatible input ports in preferred order. Exact types beat explicit safe
/// conversions, which beat unconstrained Any. The underlying Graph::connect
/// remains the authority for validating a connection.
pub fn compatible_inputs(
    kind: NodeKind,
    source: DataType,
) -> Vec<&'static nodes::model::InputSpec> {
    let mut ports: Vec<_> = kind
        .spec()
        .inputs
        .iter()
        .filter(|input| input.kind.accepts(source))
        .collect();
    ports.sort_by_key(|input| std::cmp::Reverse(port_quality(input.kind, source)));
    ports
}

fn port_quality(input: DataType, source: DataType) -> i32 {
    if input == source && input != DataType::Any {
        3
    } else if input == DataType::Any || source == DataType::Any {
        1
    } else if input.accepts(source) {
        2
    } else {
        0
    }
}

/// The first compatible input in declared order for non-palette callers.
pub fn first_compatible_input(kind: NodeKind, source: DataType) -> Option<&'static str> {
    kind.spec()
        .inputs
        .iter()
        .find(|input| input.kind.accepts(source))
        .map(|input| input.key)
}

/// Nodes added recently, newest first, without duplicates.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recent {
    kinds: Vec<NodeKind>,
    frequency: BTreeMap<NodeKind, u32>,
}

impl Recent {
    pub fn push(&mut self, kind: NodeKind) {
        self.kinds.retain(|k| *k != kind);
        self.kinds.insert(0, kind);
        self.kinds.truncate(RECENT_LIMIT);
    }
    /// Record a successful manual addition (not a reload or undo).
    pub fn record(&mut self, kind: NodeKind) {
        self.push(kind);
        let count = self.frequency.entry(kind).or_default();
        *count = count.saturating_add(1);
    }

    pub fn count(&self, kind: NodeKind) -> u32 {
        self.frequency.get(&kind).copied().unwrap_or(0)
    }

    pub fn load_frequency(&mut self, settings: &SettingsSnapshot) {
        self.frequency = settings
            .get("node_usage")
            .and_then(|s| serde_json::from_str::<BTreeMap<NodeKind, u32>>(&s).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|(k, _)| NodeKind::all().contains(k))
            .collect();
    }

    pub fn save_frequency(&self) -> Result<(), String> {
        let text = serde_json::to_string(&self.frequency).map_err(|e| e.to_string())?;
        save_setting_line(&format!("node_usage={text}"))
    }

    pub fn kinds(&self) -> &[NodeKind] {
        &self.kinds
    }
    fn position(&self, kind: NodeKind) -> Option<usize> {
        self.kinds.iter().position(|k| *k == kind)
    }
}

// Keep a small, exact result cache for idle frames and repeat queries. The
// library and popup can alternate without evicting one another immediately.
// All ranking inputs are included, including duplicate kinds and base order.
const RANK_CACHE_LIMIT: usize = 4;
const MAX_CACHED_BASE: usize = 20_000;

struct RankedSearch {
    base: Vec<NodeKind>,
    query: String,
    recent: Recent,
    wire: Option<DataType>,
    ranked: Vec<NodeKind>,
}

thread_local! {
    static RANK_CACHE: RefCell<VecDeque<RankedSearch>> = const { RefCell::new(VecDeque::new()) };
}

/// Ranks the nodes for the search popup.
/// `base` is the default order (used for ties and for an empty query).
/// Recently used nodes get a small bonus. When a wire is being dropped, incompatible
/// nodes are excluded rather than merely ranked lower.
pub fn rank(
    base: &[NodeKind],
    query: &str,
    recent: &Recent,
    wire: Option<DataType>,
) -> Vec<NodeKind> {
    if base.len() > MAX_CACHED_BASE || query.len() > MAX_CACHED_QUERY_BYTES {
        return rank_uncached(base, query, recent, wire);
    }
    RANK_CACHE.with_borrow_mut(|cache| {
        let position = cache.iter().position(|entry| {
            entry.query == query
                && entry.wire == wire
                && &entry.recent == recent
                && entry.base.as_slice() == base
        });
        if let Some(hit) = position.and_then(|position| cache.remove(position)) {
            let ranked = hit.ranked.clone();
            cache.push_front(hit);
            return ranked;
        }
        let ranked = rank_uncached(base, query, recent, wire);
        cache.push_front(RankedSearch {
            base: base.to_vec(),
            query: query.to_owned(),
            recent: recent.clone(),
            wire,
            ranked: ranked.clone(),
        });
        cache.truncate(RANK_CACHE_LIMIT);
        ranked
    })
}

fn rank_uncached(
    base: &[NodeKind],
    query: &str,
    recent: &Recent,
    wire: Option<DataType>,
) -> Vec<NodeKind> {
    let query = cached_search_query(query);
    let mut scored: Vec<(i32, usize, NodeKind)> = base
        .iter()
        .enumerate()
        .filter_map(|(index, kind)| {
            if wire.is_some_and(|source| !accepts_from(*kind, source)) {
                return None;
            }
            let mut score = query.score(*kind)?.saturating_mul(64);
            // A type-specific socket outranks generic sockets for the same query.
            // Do not change search ranking when no wire is being dragged.
            if let Some(source) = wire {
                // Score directly from static descriptors; ranking allocates no port list.
                let quality = kind
                    .spec()
                    .inputs
                    .iter()
                    .map(|port| port_quality(port.kind, source))
                    .max()
                    .unwrap_or(0);
                score = score.saturating_add(quality * 128);
            }
            if let Some(position) = recent.position(*kind) {
                let freshness = RECENT_LIMIT.saturating_sub(position) as i32;
                score = score.saturating_add(freshness * RECENT_STEP);
            }
            if recent.position(*kind).is_none() {
                score = score.saturating_add(i32::from(recent.count(*kind).min(3) as u8));
            }
            Some((score, index, *kind))
        })
        .collect();
    // The original base index is a unique tie-break, so an unstable sort
    // preserves the exact ranking without allocating sort scratch space.
    scored.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, _, kind)| kind).collect()
}

/// Application commands are distinct from node kinds and never serialized.
/// An explicit '>' prefix keeps node search and wire-drop search unambiguous.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteCommand {
    New,
    Open,
    Save,
    SaveAs,
    SaveCopy,
    Export,
    Help,
    Tutorial,
    Examples,
    Shortcuts,
    Diagnostics,
    Fit,
}

impl PaletteCommand {
    pub const ALL: [Self; 12] = [
        Self::New,
        Self::Open,
        Self::Save,
        Self::SaveAs,
        Self::SaveCopy,
        Self::Export,
        Self::Help,
        Self::Tutorial,
        Self::Examples,
        Self::Shortcuts,
        Self::Diagnostics,
        Self::Fit,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::New => "新規作品",
            Self::Open => "作品を開く",
            Self::Save => "保存",
            Self::SaveAs => "名前を付けて保存",
            Self::SaveCopy => "作品コピーを保存",
            Self::Export => "STL / OBJ 書き出し",
            Self::Help => "選択ノードのヘルプ",
            Self::Tutorial => "初心者実習",
            Self::Examples => "作品例",
            Self::Shortcuts => "キー操作一覧",
            Self::Diagnostics => "診断と処理時間",
            Self::Fit => "全体表示",
        }
    }

    fn keywords(self) -> &'static str {
        match self {
            Self::New => "new 新規 あたらしい",
            Self::Open => "open 読み込み ひらく",
            Self::Save => "save ほぞん",
            Self::SaveAs => "saveas 別名保存",
            Self::SaveCopy => "save copy savecopy コピー保存",
            Self::Export => "export stl obj 3mf ply 保存 書き出し",
            Self::Help => "help dictionary f1 辞典 へるぷ",
            Self::Tutorial => "tutorial learn 練習 初心者 チュートリアル",
            Self::Examples => "examples template 作例 テンプレート",
            Self::Shortcuts => "shortcuts keyboard ショートカット",
            Self::Diagnostics => "diagnostics errors エラー 原因 診断",
            Self::Fit => "fit zoom 全体 ズーム",
        }
    }
}

/// Dense read-only index for the small, fixed command registries. Only the
/// text is cached: availability and execution are still owned by the caller.
pub(crate) struct CommandSearchIndex {
    fields: Vec<CommandSearchFields>,
}

struct CommandSearchFields {
    label: String,
    keywords: String,
}

impl CommandSearchIndex {
    pub(crate) fn new(fields: impl IntoIterator<Item = (&'static str, &'static str)>) -> Self {
        Self {
            fields: fields
                .into_iter()
                .map(|(label, keywords)| CommandSearchFields {
                    label: normalize(label),
                    keywords: normalize(keywords),
                })
                .collect(),
        }
    }

    fn rank(
        &self,
        query: &str,
        score: fn(&CommandSearchFields, &str) -> Option<i32>,
    ) -> Vec<usize> {
        let mut hits: Vec<_> = self
            .fields
            .iter()
            .enumerate()
            .filter_map(|(index, fields)| score(fields, query).map(|s| (s, index)))
            .collect();
        // The registry index is a unique tie-breaker; stable sorting is unnecessary.
        hits.sort_unstable_by_key(|&(score, index)| (std::cmp::Reverse(score), index));
        hits.into_iter().map(|(_, index)| index).collect()
    }

    pub(crate) fn rank_desktop(&self, query: &str) -> Vec<usize> {
        self.rank(query, CommandSearchFields::score_desktop)
    }

    fn rank_prefixed(&self, query: &str) -> Vec<usize> {
        self.rank(query, CommandSearchFields::score_prefixed)
    }
}

impl CommandSearchFields {
    fn contains_token(&self, token: &str) -> bool {
        self.label.contains(token) || self.keywords.contains(token)
    }

    fn score_desktop(&self, query: &str) -> Option<i32> {
        if query.is_empty() {
            Some(0)
        } else if self.label == query {
            Some(500)
        } else if self.label.starts_with(query) {
            Some(400)
        } else if self.label.contains(query) {
            Some(300)
        } else if self.keywords.split_whitespace().any(|word| word == query) {
            Some(250)
        } else if self.keywords.contains(query) {
            Some(150)
        } else if query.split_whitespace().take(2).count() > 1
            && query
                .split_whitespace()
                .all(|token| self.contains_token(token))
        {
            Some(100)
        } else {
            None
        }
    }

    fn score_prefixed(&self, query: &str) -> Option<i32> {
        if query.is_empty() {
            Some(0)
        } else if self.label == query {
            Some(300)
        } else if self.keywords.split_whitespace().any(|word| word == query) {
            Some(200)
        } else if query
            .split_whitespace()
            .all(|word| self.contains_token(word))
        {
            Some(100)
        } else {
            None
        }
    }
}

/// None means ordinary node search. No fuzzy matching for application actions:
/// a typo must not silently select a different operation.
pub fn rank_commands(query: &str) -> Option<Vec<PaletteCommand>> {
    static INDEX: OnceLock<CommandSearchIndex> = OnceLock::new();
    let normalized = normalize(query);
    let query = normalized.trim_start().strip_prefix('>')?.trim();
    if query.is_empty() {
        return Some(PaletteCommand::ALL.to_vec());
    }
    let index = INDEX.get_or_init(|| {
        CommandSearchIndex::new(
            PaletteCommand::ALL
                .into_iter()
                .map(|command| (command.label(), command.keywords())),
        )
    });
    Some(
        index
            .rank_prefixed(query)
            .into_iter()
            .map(|row| PaletteCommand::ALL[row])
            .collect(),
    )
}

#[cfg(test)]
pub(crate) fn command_search_timing_summary(name: &str, samples: &mut [u128]) {
    samples.sort_unstable();
    let len = samples.len();
    println!(
        "{name}: samples={len}, p50={}ns, p95={}ns, max={}ns",
        samples[(len - 1) / 2],
        samples[(len * 95).div_ceil(100) - 1],
        samples[len - 1],
    );
}

#[cfg(test)]
mod prefixed_command_search_tests {
    use super::*;

    /// None means ordinary node search. No fuzzy matching for application actions:
    /// a typo must not silently select a different operation.
    fn legacy_rank_commands(query: &str) -> Option<Vec<PaletteCommand>> {
        let normalized = normalize(query);
        let query = normalized.trim_start().strip_prefix('>')?.trim();
        let mut scored = Vec::new();
        for command in PaletteCommand::ALL {
            let label = normalize(command.label());
            let keywords = normalize(command.keywords());
            let score = if query.is_empty() {
                0
            } else if label == query {
                300
            } else if keywords.split_whitespace().any(|word| word == query) {
                200
            } else if query
                .split_whitespace()
                .all(|word| label.contains(word) || keywords.contains(word))
            {
                100
            } else {
                continue;
            };
            scored.push((score, command));
        }
        // Stable sort preserves the declared order on ties.
        scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        Some(scored.into_iter().map(|(_, command)| command).collect())
    }

    #[test]
    fn prefixed_index_preserves_legacy_order() {
        let mut queries = vec![
            "".to_owned(),
            "save".to_owned(),
            " > ".to_owned(),
            "　＞　ＳＡＶＥ　".to_owned(),
            "> ほぞん".to_owned(),
            "> help 辞典".to_owned(),
            "> savve".to_owned(),
            "> 書き出し stl".to_owned(),
            "> zzzzz".to_owned(),
        ];
        for command in PaletteCommand::ALL {
            for field in [command.label(), command.keywords()] {
                let normalized = normalize(field);
                for token in normalized.split_whitespace() {
                    queries.push(format!(">{token}"));
                    for (offset, _) in token.char_indices().skip(1) {
                        queries.push(format!(">{}", &token[..offset]));
                        queries.push(format!(">{}", &token[offset..]));
                    }
                }
            }
        }
        for query in queries {
            assert_eq!(
                rank_commands(&query),
                legacy_rank_commands(&query),
                "{query}"
            );
        }
    }

    #[test]
    #[ignore = "informational timing; run with --release --ignored --nocapture"]
    fn prefixed_command_search_benchmark() {
        use std::hint::black_box;
        use std::time::Instant;
        let queries = [
            ">s",
            ">sa",
            ">save",
            ">保存",
            "＞ＳＴＬ",
            "> help 辞典",
            ">書き出し",
            ">zzz",
        ];
        let init = Instant::now();
        let _ = black_box(rank_commands(">save"));
        println!("prefixed first lookup: {}ns", init.elapsed().as_nanos());
        let mut old = Vec::new();
        let mut indexed = Vec::new();
        for _ in 0..200 {
            for query in queries {
                let start = Instant::now();
                let expected = black_box(legacy_rank_commands(black_box(query)));
                old.push(start.elapsed().as_nanos());
                let start = Instant::now();
                let actual = black_box(rank_commands(black_box(query)));
                indexed.push(start.elapsed().as_nanos());
                assert_eq!(actual, expected);
            }
        }
        command_search_timing_summary("prefixed full scan", &mut old);
        command_search_timing_summary("prefixed index", &mut indexed);
    }
}

/// Frequency-first browsing, with search relevance preserved as a filter.
pub fn rank_frequent(base: &[NodeKind], query: &str, recent: &Recent) -> Vec<NodeKind> {
    let mut ranked = rank(base, query, recent, None);
    ranked.retain(|kind| recent.count(*kind) > 0);
    ranked.sort_by_key(|kind| std::cmp::Reverse(recent.count(*kind)));
    ranked
}

/// The first line of `text`, cut to `max` characters with an ellipsis.
pub fn one_line(text: &str, max: usize) -> String {
    let first = text.lines().next().unwrap_or("");
    if first.chars().count() <= max {
        first.to_owned()
    } else {
        let mut cut: String = first.chars().take(max).collect();
        cut.push('…');
        cut
    }
}

/// Snaps a world coordinate to the nearest grid line.
pub fn snap(value: f32, grid: f32) -> f32 {
    if grid <= 0.0 {
        value
    } else {
        (value / grid).round() * grid
    }
}

/// Parses the saved theme line. Unknown text gives `None`.
pub fn parse_theme(text: &str) -> Option<theme::Mode> {
    let text = text.trim();
    if text.starts_with("theme=") {
        theme::Mode::parse(text)
    } else {
        None
    }
}

pub fn format_theme(mode: theme::Mode) -> String {
    format!("theme={}", mode.key())
}

/// Settings file beside the autosave file (same folder rules as `recovery.morph`).
pub fn settings_path() -> Option<PathBuf> {
    if cfg!(target_os = "windows") {
        // Missing, empty, drive-relative or root-relative values must not
        // redirect implicit writes into the executable/working directory.
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .map(|p| p.join("NODES").join("settings.txt"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")))
            .map(|p| p.join("morphlet/settings.txt"))
    }
}

/// User zoom is independent of the operating system's native display scale.
/// Mouse and trackpad presets for moving and zooming the 3D view and the canvas (#672).
/// The standard preset is the behaviour NODES had before presets existed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavPreset {
    Standard,
    Trackpad,
    Mouse,
}

/// What a drag or a scroll does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavAction {
    Orbit,
    Pan,
    Zoom,
}

/// Which pointer buttons and modifier keys a drag is made with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DragInput {
    pub primary: bool,
    pub middle: bool,
    pub secondary: bool,
    pub shift: bool,
}

/// Preset in use by the 3D view and the canvas. Stored as the `NavPreset` index.
static NAV_PRESET: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

impl NavPreset {
    pub const ALL: [Self; 3] = [Self::Standard, Self::Trackpad, Self::Mouse];

    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "NODES 標準",
            Self::Trackpad => "トラックパッド",
            Self::Mouse => "マウス（中ボタン中心）",
        }
    }

    /// Key written to the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Trackpad => "trackpad",
            Self::Mouse => "mouse",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|preset| preset.key() == text.trim())
    }

    /// Assignment table: (action, 3D view, canvas). The canvas has no rotation.
    pub fn table(self) -> [(&'static str, &'static str, &'static str); 3] {
        match self {
            Self::Standard => [
                ("回転", "左ドラッグ", "—"),
                (
                    "移動",
                    "Shift＋左ドラッグ、中ボタンドラッグ",
                    "Space＋左ドラッグ、中ボタンドラッグ",
                ),
                ("拡大", "ホイール", "ホイール"),
            ],
            Self::Trackpad => [
                ("回転", "左ドラッグ", "—"),
                (
                    "移動",
                    "2本指スクロール、Shift＋左ドラッグ",
                    "2本指スクロール、Space＋左ドラッグ",
                ),
                (
                    "拡大",
                    "ピンチ、Ctrl＋スクロール",
                    "ピンチ、Ctrl＋スクロール",
                ),
            ],
            Self::Mouse => [
                ("回転", "中ボタンドラッグ、左ドラッグ", "—"),
                (
                    "移動",
                    "Shift＋中ボタン、右ドラッグ",
                    "中ボタンドラッグ、Space＋左ドラッグ",
                ),
                ("拡大", "ホイール", "ホイール"),
            ],
        }
    }
}

/// The preset in use. Standard until the settings file says otherwise.
pub fn nav_preset() -> NavPreset {
    match NAV_PRESET.load(std::sync::atomic::Ordering::Relaxed) {
        1 => NavPreset::Trackpad,
        2 => NavPreset::Mouse,
        _ => NavPreset::Standard,
    }
}

pub fn set_nav_preset(preset: NavPreset) {
    let index = NavPreset::ALL
        .iter()
        .position(|p| *p == preset)
        .unwrap_or(0);
    NAV_PRESET.store(index as u8, std::sync::atomic::Ordering::Relaxed);
}

/// Reads `navigation_preset=standard|trackpad|mouse`. A missing or unknown value keeps standard.
pub fn load_nav_preset(settings: &SettingsSnapshot) -> NavPreset {
    settings
        .get("navigation_preset")
        .and_then(|value| NavPreset::parse(&value))
        .unwrap_or(NavPreset::Standard)
}

pub fn save_nav_preset(preset: NavPreset) -> Result<(), String> {
    save_setting_line(&format!("navigation_preset={}", preset.key()))
}

/// What a drag does under `preset`. `None` means the drag does nothing.
/// The canvas uses the same drag rules for panning (Space or middle button).
pub fn drag_action(preset: NavPreset, input: DragInput) -> Option<NavAction> {
    match preset {
        NavPreset::Standard | NavPreset::Trackpad => {
            if input.middle || (input.shift && input.primary) {
                Some(NavAction::Pan)
            } else if input.primary {
                Some(NavAction::Orbit)
            } else {
                None
            }
        }
        NavPreset::Mouse => {
            if (input.shift && input.middle) || input.secondary {
                Some(NavAction::Pan)
            } else if input.middle || input.primary {
                Some(NavAction::Orbit)
            } else {
                None
            }
        }
    }
}

/// What a wheel or trackpad scroll does. `modified` means Ctrl or Cmd is held.
/// Only the trackpad preset uses a plain scroll to move the view; the others zoom.
pub fn scroll_action(preset: NavPreset, modified: bool) -> NavAction {
    match preset {
        NavPreset::Trackpad if !modified => NavAction::Pan,
        _ => NavAction::Zoom,
    }
}

pub const UI_SCALE_RANGE: std::ops::RangeInclusive<f32> = 0.85..=1.35;

fn parse_ui_scale(value: &str) -> Option<f32> {
    let scale = value.parse::<f32>().ok()?;
    UI_SCALE_RANGE.contains(&scale).then_some(scale)
}

/// Seconds the pointer must rest on a target before its name appears (#675).
pub const HOVER_LABEL_DELAY: f64 = 0.35;

/// Whether the name of the object under the pointer is shown. On unless the settings say off.
static HOVER_LABELS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn hover_labels_enabled() -> bool {
    HOVER_LABELS.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_hover_labels(on: bool) {
    HOVER_LABELS.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Reads `hover_labels=on|off`. A missing or unknown value keeps the labels on.
pub fn load_hover_labels(settings: &SettingsSnapshot) -> bool {
    !matches!(settings.get("hover_labels").as_deref(), Some("off"))
}

pub fn save_hover_labels(on: bool) -> Result<(), String> {
    save_setting_line(if on {
        "hover_labels=on"
    } else {
        "hover_labels=off"
    })
}

/// The view cube is opt-in; missing or unknown settings keep the old layout.
pub fn load_view_cube(settings: &SettingsSnapshot) -> bool {
    matches!(settings.get("viewport_view_cube").as_deref(), Some("on"))
}

fn view_cube_setting(shown: bool) -> &'static str {
    if shown {
        "viewport_view_cube=on"
    } else {
        "viewport_view_cube=off"
    }
}

pub fn save_view_cube(shown: bool) -> Result<(), String> {
    save_setting_line(view_cube_setting(shown))
}

/// Missing and unrecognized values retain the historical animation behavior.
pub fn load_reduce_motion(settings: &SettingsSnapshot) -> bool {
    matches!(settings.get("reduce_motion").as_deref(), Some("on"))
}

pub fn save_reduce_motion(enabled: bool) -> Result<(), String> {
    save_setting_line(if enabled {
        "reduce_motion=on"
    } else {
        "reduce_motion=off"
    })
}

pub fn load_ui_scale(settings: &SettingsSnapshot) -> f32 {
    settings
        .get("ui_scale")
        .as_deref()
        .and_then(parse_ui_scale)
        .unwrap_or(1.)
}

/// Saved theme; Melt when nothing is saved yet. An older saved `theme=dark` or
/// `theme=light` keeps working, so nobody's choice changes under them.
pub fn load_theme_from(settings: &SettingsSnapshot) -> theme::Mode {
    // The settings file holds other lines too (node lists), so only the theme line is read.
    settings
        .get("theme")
        .and_then(|value| parse_theme(&format!("theme={value}")))
        .unwrap_or(theme::Mode::Melt)
}

pub fn save_theme(mode: theme::Mode) -> Result<(), String> {
    save_setting_line(&format_theme(mode))
}

/// The settings file read once. Startup asks several settings in a row (theme, node
/// lists, tutorial, grid, workspace); one read replaces one file read per question.
/// Missing or unreadable settings use defaults; unexpected read errors are
/// reported on initial GUI load without deleting or rewriting the file.
pub struct SettingsSnapshot(Option<String>);

impl SettingsSnapshot {
    pub fn load() -> Self {
        Self::load_with_warning().0
    }

    pub fn load_with_warning() -> (Self, Option<String>) {
        Self::read_from(settings_path().as_deref())
    }

    fn read_from(path: Option<&Path>) -> (Self, Option<String>) {
        let Some(path) = path else {
            return (
                Self(None),
                Some("設定の保存場所が見つかりません。既定の設定で開始します。".into()),
            );
        };
        match std::fs::read_to_string(path) {
            Ok(text) => (Self(Some(text)), None),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (Self(None), None),
            Err(error) => (
                Self(None),
                Some(format!(
                    concat!(
                        "設定を読み込めないため既定の設定で開始します。\n",
                        "元の設定は変更していません。保存できない場合は、",
                        "NODES を閉じて設定ファイルを別名に退避してください。\n{}: {}"
                    ),
                    path.display(),
                    error
                )),
            ),
        }
    }

    #[cfg(test)]
    fn from_text(text: &str) -> Self {
        Self(Some(text.to_owned()))
    }

    /// Value of the `key=value` line (the text after `key=`), trimmed.
    pub fn get(&self, key: &str) -> Option<String> {
        let prefix = format!("{key}=");
        self.0
            .as_deref()?
            .lines()
            .find_map(|line| line.strip_prefix(prefix.as_str()))
            .map(|value| value.trim().to_owned())
    }
}

/// Writes one setting using the same transactional path as a batch.
pub fn save_setting_line(line: &str) -> Result<(), String> {
    save_setting_lines(&[line])
}

/// Updates related settings together, preserving all unrelated keys.
pub fn save_setting_lines(lines: &[&str]) -> Result<(), String> {
    let path = settings_path().ok_or("設定を保存する場所が見つかりません。")?;
    save_setting_lines_to(&path, lines)
}

fn save_setting_lines_to(path: &Path, lines: &[&str]) -> Result<(), String> {
    if lines.is_empty() {
        return Ok(());
    }
    let old = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        // A failed read must not turn into a successful but destructive write.
        Err(e) => return Err(format!("既存の設定を読み込めません: {e}")),
    };
    let text = replace_settings(&old, lines)?;
    if text == old {
        return Ok(());
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("設定フォルダーを作れません: {e}"))?;
    }
    nodes::persistence::save_bytes_atomic(path, text.as_bytes())
}

fn replace_settings(old: &str, lines: &[&str]) -> Result<String, String> {
    let mut keys = BTreeSet::new();
    for line in lines {
        let Some((key, _)) = line.split_once('=') else {
            return Err("設定の形式が正しくありません。".into());
        };
        if key.is_empty() || line.contains('\n') || line.contains('\r') || !keys.insert(key) {
            return Err("設定の形式が正しくありません。".into());
        }
    }
    let mut text = String::new();
    for line in old.lines() {
        if !line
            .split_once('=')
            .is_some_and(|(key, _)| keys.contains(key))
        {
            text.push_str(line);
            text.push('\n');
        }
    }
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    Ok(text)
}

/// Legacy favourites JSON, read only when the settings favourites key is absent.
/// Corrupt or missing files are harmless; the list is limited to real library nodes.
fn favorites_path() -> Option<PathBuf> {
    settings_path().map(|p| p.with_file_name("favorites.json"))
}

pub fn load_favorites() -> BTreeSet<NodeKind> {
    favorites_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<BTreeSet<NodeKind>>(&s).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|k| NodeKind::all().contains(k))
        .collect()
}

/// Shortcut cheat-sheet rows: (keys, what it does).
pub const SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+S", "保存"),
    ("Ctrl+Shift+S", "名前を付けて保存"),
    ("Ctrl+O", "開く"),
    (
        "Ctrl+Shift+P",
        "アプリの操作を検索（保存・書き出し・表示・診断など）",
    ),
    ("Ctrl+Z / Ctrl+Y", "元に戻す / やり直す"),
    ("Ctrl+D", "選択ノードを複製"),
    ("Ctrl+R", "直前に追加した種類のノードを未接続で再配置"),
    ("Delete / Backspace", "選択ノードを削除"),
    ("Ctrl+A", "すべて選択"),
    ("Shift+クリック", "選択に追加・外す"),
    ("空きをドラッグ", "範囲選択"),
    (
        "Tab / Ctrl+K",
        "ノードを検索して追加（ポインタがキャンバス上ならその位置）",
    ),
    ("Ctrl+Shift+K", "選択した1ノードにつなげて追加"),
    ("+ / −（Ctrlなし）", "キャンバスを拡大・縮小"),
    ("Shift+F10", "選択中の点1個のX・Y・Z座標メニューを開く"),
    ("Ctrl+PageUp / PageDown", "前 / 次のノードを選択"),
    (
        "Ctrl+F",
        "作品の中のノードを名前・数値・種類で検索（Enter で次へ）",
    ),
    (
        "Space を押して離す",
        "キャンバス上でノードを検索して追加（Space+ドラッグは移動）",
    ),
    ("ノード棚のボタンをドラッグ", "キャンバスの好きな場所に配置"),
    ("空きをダブルクリック", "その場所にノードを追加"),
    ("出力の丸から空きへドラッグ", "検索して、つないだ状態で追加"),
    (
        "接続中の入力を Shift+クリック / Shift で離す",
        "同じ出力から連続接続",
    ),
    ("Ctrl+E", "選択ノードを無効 / 有効"),
    ("Ctrl+Q", "選択ノードのプレビュー表示を切り替え"),
    (
        "入力の丸を右クリック",
        "Flatten・Graft・Simplify・Reverse、ワイヤ表示、切断",
    ),
    (
        "Ctrl+入力の丸をドラッグ",
        "接続済みの線を未接続の入力へ移動",
    ),
    (
        "Ctrl+G",
        "選択をグループで囲む（全メンバーを含めると入れ子）",
    ),
    ("Ctrl+Shift+U", "選択ノードのグループを解除"),
    ("Ctrl+Shift+G", "格子への吸着を切り替え"),
    ("Ctrl+I", "選択を反転"),
    ("Ctrl+← / Ctrl+→", "上流 / 下流のノードへ選択を移す"),
    ("F", "形とキャンバスを画面に収める"),
    ("Home", "キャンバスの全ノードを画面に収める"),
    ("Shift+F", "選択ノードを画面に収める"),
    ("Ctrl+C / Ctrl+V", "ノードをコピー / 貼り付け（同じ作品内）"),
    ("F1", "選択ノードのヘルプ（ノード辞典）"),
    ("?", "このショートカット一覧"),
    ("検索欄: ↑ ↓ / Enter", "候補を選ぶ / 追加"),
    ("Esc", "検索・線の接続を中止"),
    ("Space + ドラッグ / 中ボタン", "キャンバスを動かす"),
    (
        "ホイール",
        "キャンバスの拡大・縮小（トラックパッド設定では2本指で移動）",
    ),
    ("3D: 左ドラッグ / Shift+ドラッグ", "回転 / 移動"),
    (
        "3D: Alt+ドラッグ（左→右 / 右→左）",
        "矩形選択（完全内包 / 交差）。Shiftで追加、Ctrlで除外",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_drop_uses_a_reroutes_effective_type_for_search_and_connection() {
        let mut graph = Graph::default();
        let number = graph.add(NodeKind::Number, [0.; 2]).unwrap();
        let first = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        let second = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        graph.connect(number, first, "value").unwrap();
        graph.connect(first, second, "value").unwrap();

        let number_type = wire_output_type(&graph, second);
        assert_eq!(number_type, Some(DataType::Number));
        let available = [NodeKind::CurveLength, NodeKind::Add];
        let recent = Recent::default();
        assert!(rank(&available, "曲線長", &recent, number_type).is_empty());
        assert_eq!(
            first_compatible_input(NodeKind::Add, DataType::Number),
            Some("a")
        );
        assert_eq!(
            first_compatible_input(NodeKind::CurveLength, DataType::Number),
            None
        );

        let line = graph.add(NodeKind::CurveLine, [0.; 2]).unwrap();
        let curve_relay = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        graph.connect(line, curve_relay, "value").unwrap();
        assert_eq!(wire_output_type(&graph, curve_relay), Some(DataType::Curve));
        assert_eq!(
            rank(
                &available,
                "曲線長",
                &recent,
                wire_output_type(&graph, curve_relay)
            ),
            vec![NodeKind::CurveLength]
        );

        let add_relay = |graph: &mut Graph, upstream| {
            let relay = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
            graph.connect(upstream, relay, "value").unwrap();
            relay
        };
        let eight = (0..8).fold(number, |upstream, _| add_relay(&mut graph, upstream));
        assert_eq!(wire_output_type(&graph, eight), Some(DataType::Number));
        let nine = add_relay(&mut graph, eight);
        assert_eq!(wire_output_type(&graph, nine), Some(DataType::Any));

        graph.node_mut(first).unwrap().off = true;
        assert_eq!(wire_output_type(&graph, second), Some(DataType::Any));
        let disconnected = graph.add(NodeKind::Reroute, [0.; 2]).unwrap();
        assert_eq!(wire_output_type(&graph, disconnected), Some(DataType::Any));
        graph
            .node_mut(disconnected)
            .unwrap()
            .inputs
            .insert("value".into(), disconnected);
        assert_eq!(wire_output_type(&graph, disconnected), Some(DataType::Any));
    }

    #[test]
    fn find_in_graph_matches_name_kind_and_numbers_in_node_order() {
        let mut graph = Graph::default();
        let number = graph.add(NodeKind::Number, [0., 0.]).unwrap();
        let reroute = graph.add(NodeKind::Reroute, [10., 0.]).unwrap();
        graph
            .node_mut(number)
            .unwrap()
            .params
            .insert("value".into(), 12.5);
        graph.node_mut(reroute).unwrap().name = "境界線".into();
        assert!(find_in_graph(&graph, "   ").is_empty());
        assert_eq!(find_in_graph(&graph, "12.5"), vec![number]);
        assert_eq!(find_in_graph(&graph, "境界"), vec![reroute]);
        assert_eq!(find_in_graph(&graph, "中継"), vec![reroute]);
        assert!(find_in_graph(&graph, "存在しない語ゼロ").is_empty());
    }

    #[test]
    fn view_cube_preference_preserves_unrelated_settings_and_old_defaults() {
        let old = "theme=dark\nunknown=a=b\n";
        assert!(!load_view_cube(&SettingsSnapshot::from_text(old)));
        assert!(!load_view_cube(&SettingsSnapshot::from_text(
            "viewport_view_cube=invalid\n"
        )));
        let on = replace_settings(old, &[view_cube_setting(true)]).unwrap();
        assert!(load_view_cube(&SettingsSnapshot::from_text(&on)));
        let off = replace_settings(&on, &[view_cube_setting(false)]).unwrap();
        assert!(!load_view_cube(&SettingsSnapshot::from_text(&off)));
        assert_eq!(off, "theme=dark\nunknown=a=b\nviewport_view_cube=off\n");
    }

    #[test]
    fn reduce_motion_defaults_off_for_legacy_or_invalid_settings() {
        for text in [
            "",
            "theme=dark",
            "reduce_motion=off",
            "reduce_motion=unknown",
        ] {
            assert!(!load_reduce_motion(&SettingsSnapshot::from_text(text)));
        }
        assert!(load_reduce_motion(&SettingsSnapshot::from_text(
            "theme=dark\nreduce_motion=on\n"
        )));
    }

    #[test]
    fn settings_snapshot_reads_each_key_like_a_fresh_file_read() {
        let settings = SettingsSnapshot::from_text(
            "theme=dark\ngrid=off \nworkspace_mode=easy\nthemex=light\n",
        );
        assert_eq!(settings.get("theme").as_deref(), Some("dark"));
        assert_eq!(settings.get("grid").as_deref(), Some("off"));
        assert_eq!(settings.get("workspace_mode").as_deref(), Some("easy"));
        assert_eq!(settings.get("missing"), None);
        assert_eq!(
            load_theme_from(&settings),
            parse_theme("theme=dark").unwrap()
        );
        // A missing or unreadable file is the same as an empty one.
        let empty = SettingsSnapshot(None);
        assert_eq!(empty.get("theme"), None);
        assert_eq!(load_theme_from(&empty), theme::Mode::Melt);
    }

    #[test]
    fn startup_settings_failure_uses_defaults_without_changing_existing_files() {
        struct Fixture(PathBuf);

        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // The clock alone is too coarse on Windows: parallel tests can read the same tick.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let stamp = format!(
            "{stamp}-{}",
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let root = std::env::temp_dir().join(format!(
            "nodes-startup-settings-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir(&root).unwrap();
        let fixture = Fixture(root);
        let profile = fixture.0.join("日本語 設定");
        let path = profile.join("settings.txt");

        let (settings, warning) = SettingsSnapshot::read_from(None);
        assert!(warning.is_some());
        assert_eq!(load_ui_scale(&settings), 1.);
        let (settings, warning) = SettingsSnapshot::read_from(Some(&path));
        assert!(warning.is_none());
        assert_eq!(load_theme_from(&settings), theme::Mode::Melt);
        assert!(!profile.exists());

        save_setting_lines_to(&path, &["theme=dark", "ui_scale=1.2"]).unwrap();
        let (settings, warning) = SettingsSnapshot::read_from(Some(&path));
        assert!(warning.is_none());
        assert_eq!(load_theme_from(&settings), theme::Mode::Dark);
        assert_eq!(load_ui_scale(&settings), 1.2);

        let recovery = profile.join("recovery.morph");
        let favorites = profile.join("favorites.json");
        std::fs::write(&recovery, b"recovery sentinel").unwrap();
        std::fs::write(&favorites, b"favorites sentinel").unwrap();
        let corrupt = [0xff, 0xfe, 0x80, 0x00];
        std::fs::write(&path, corrupt).unwrap();
        let (settings, warning) = SettingsSnapshot::read_from(Some(&path));
        assert!(warning.unwrap().contains("元の設定は変更していません"));
        assert_eq!(load_theme_from(&settings), theme::Mode::Melt);
        assert_eq!(load_ui_scale(&settings), 1.);
        assert!(save_setting_lines_to(&path, &["theme=light"]).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), corrupt);

        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        let sentinel = path.join("keep");
        std::fs::write(&sentinel, b"keep").unwrap();
        let (settings, warning) = SettingsSnapshot::read_from(Some(&path));
        assert!(warning.is_some());
        assert_eq!(load_theme_from(&settings), theme::Mode::Melt);
        assert!(save_setting_lines_to(&path, &["theme=light"]).is_err());
        assert_eq!(std::fs::read(sentinel).unwrap(), b"keep");
        assert_eq!(std::fs::read(recovery).unwrap(), b"recovery sentinel");
        assert_eq!(std::fs::read(favorites).unwrap(), b"favorites sentinel");
    }

    #[test]
    fn startup_invalid_scalar_settings_keep_existing_safe_defaults() {
        for value in ["NaN", "inf", "-inf", "0", "1e30", "invalid"] {
            let settings = SettingsSnapshot::from_text(&format!(
                "theme=unknown\nui_scale={value}\nnavigation_preset=unknown\n"
            ));
            assert_eq!(load_ui_scale(&settings), 1.);
            assert_eq!(load_theme_from(&settings), theme::Mode::Melt);
            assert_eq!(load_nav_preset(&settings), NavPreset::Standard);
        }
    }

    fn all() -> Vec<NodeKind> {
        NodeKind::all().to_vec()
    }

    #[test]
    fn discovery_index_contains_every_registered_kind() {
        let index = search_index();
        assert_eq!(index.len(), NodeKind::all().len());
        for kind in NodeKind::all() {
            assert!(
                index
                    .get(kind)
                    .is_some_and(|entry| !entry.english.is_empty())
            );
        }
    }

    // Independent scan of the old per-kind scoring path, including overrides
    // before token matching. Query parsing is shared; existing tests cover it.
    fn scan_score(parsed: &SearchQuery, kind: NodeKind) -> Option<i32> {
        match parsed {
            SearchQuery::Intent(kinds) => kinds
                .iter()
                .position(|k| *k == kind)
                .map(|i| 400 - i as i32 * 50),
            SearchQuery::Nothing => None,
            SearchQuery::Tokens(tokens, compact, _) => {
                if tokens.is_empty() {
                    return Some(0);
                }
                if matches!(
                    (kind, compact.as_str()),
                    (NodeKind::Box, "box")
                        | (NodeKind::Move, "move")
                        | (NodeKind::Output, "output")
                        | (NodeKind::Number, "numeric" | "数値すらいだー")
                ) {
                    return Some(200);
                }
                if let Some(entry) = search_index().get(&kind) {
                    entry.score_tokens(tokens)
                } else {
                    SearchEntry::new(kind).score_tokens(tokens)
                }
            }
        }
    }

    #[test]
    fn indexed_queries_preserve_scores_and_rank_order() {
        let mut queries = vec![
            "",
            "　",
            "円",
            "マル",
            "まる",
            "mesh weld",
            "twst",
            "ボロノイ",
            "ＮＵＲＢＳ",
            "numeric",
            "nume ric",
            "数値スライダー",
            "円 を つくりたい",
            "を作る",
            "bx",
            "点を並べたい",
            "Construct Point",
            "number slider",
            "データ処理",
            "不存在💫",
            "ttt",
            "a",
            "ab",
            "curve surface",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
        // Exercise real metadata, including Japanese prefixes, across the catalog.
        for &kind in NodeKind::all().iter().step_by(11) {
            queries.push(kind.spec().label.to_owned());
            queries.push(kind.spec().label.chars().take(2).collect());
            queries.push(format!("{kind:?}"));
        }
        let mut base = all();
        base.reverse();
        base.extend([NodeKind::Number, NodeKind::Box]);
        let mut recent = Recent::default();
        recent.record(NodeKind::Number);
        recent.record(NodeKind::Box);
        recent.record(NodeKind::Twist);

        for query in queries {
            let parsed = SearchQuery::new(&query);
            for &kind in NodeKind::all() {
                assert_eq!(
                    parsed.score(kind),
                    scan_score(&parsed, kind),
                    "{kind:?}: {query:?}"
                );
            }
            for wire in [None, Some(DataType::Number), Some(DataType::Curve)] {
                let mut expected: Vec<_> = base
                    .iter()
                    .enumerate()
                    .filter_map(|(index, &kind)| {
                        if wire.is_some_and(|source| !accepts_from(kind, source)) {
                            return None;
                        }
                        let mut score = scan_score(&parsed, kind)?.saturating_mul(64);
                        if let Some(position) = recent.position(kind) {
                            let freshness = RECENT_LIMIT.saturating_sub(position) as i32;
                            score = score.saturating_add(freshness * RECENT_STEP);
                        } else {
                            score = score.saturating_add(recent.count(kind).min(3) as i32);
                        }
                        Some((score, index, kind))
                    })
                    .collect();
                expected.sort_by_key(|(score, index, _)| (std::cmp::Reverse(*score), *index));
                let mut actual = rank(&base, &query, &recent, wire);
                let mut expected: Vec<_> = expected.into_iter().map(|(_, _, kind)| kind).collect();
                // #884 may independently change typed-wire ranking. Its
                // ordering belongs to that PR; membership must remain exact.
                if wire.is_some() {
                    actual.sort_unstable();
                    expected.sort_unstable();
                }
                assert_eq!(actual, expected, "{query:?}, {wire:?}");
            }
        }
    }

    #[test]
    fn search_caches_are_bounded_and_keyed_by_ranking_context() {
        SEARCH_CACHE.with_borrow_mut(|cache| cache.clear());
        RANK_CACHE.with_borrow_mut(|cache| cache.clear());
        let first = cached_search_query("mesh");
        let second = cached_search_query("mesh");
        assert!(Rc::ptr_eq(&first, &second));
        for i in 0..SEARCH_CACHE_LIMIT {
            let _ = cached_search_query(&format!("cache-miss-{i}"));
        }
        SEARCH_CACHE.with_borrow(|cache| assert_eq!(cache.len(), SEARCH_CACHE_LIMIT));
        assert!(!Rc::ptr_eq(&first, &cached_search_query("mesh")));

        let long = "a".repeat(MAX_CACHED_QUERY_BYTES + 1);
        let long_first = cached_search_query(&long);
        let long_second = cached_search_query(&long);
        assert!(!Rc::ptr_eq(&long_first, &long_second));

        let base = [NodeKind::Number, NodeKind::Box];
        let mut recent = Recent::default();
        assert_eq!(rank(&base, "", &recent, None), base);
        recent.record(NodeKind::Box);
        assert_eq!(
            rank(&base, "", &recent, None),
            [NodeKind::Box, NodeKind::Number]
        );
        assert_eq!(
            rank(&[NodeKind::Number], "", &recent, None),
            [NodeKind::Number]
        );
        let filtered = rank(&base, "", &recent, Some(DataType::Curve));
        assert!(
            filtered
                .iter()
                .all(|&kind| accepts_from(kind, DataType::Curve))
        );
        assert_eq!(
            filtered,
            rank_uncached(&base, "", &recent, Some(DataType::Curve))
        );
        let reversed = [NodeKind::Box, NodeKind::Number];
        let no_recent = Recent::default();
        assert_eq!(rank(&reversed, "", &no_recent, None), reversed);
        assert_eq!(rank(&base, "", &no_recent, None), base);
        RANK_CACHE.with_borrow(|cache| assert_eq!(cache.len(), RANK_CACHE_LIMIT));
    }

    #[test]
    fn frequency_browsing_uses_successful_additions_only() {
        let mut recent = Recent::default();
        recent.push(NodeKind::Sphere);
        recent.record(NodeKind::Twist);
        recent.record(NodeKind::Box);
        recent.record(NodeKind::Twist);
        assert_eq!(
            rank_frequent(&all(), "", &recent),
            vec![NodeKind::Twist, NodeKind::Box]
        );
        assert_eq!(recent.count(NodeKind::Sphere), 0);
        assert_eq!(
            rank_frequent(&all(), "twist", &recent).first(),
            Some(&NodeKind::Twist)
        );
    }

    #[test]
    fn newer_catalog_names_are_searchable() {
        assert!(query_score(NodeKind::MeshWeldExact, "mesh weld exact").is_some());
        assert!(query_score(NodeKind::Voronoi2d, "ボロノイ").is_some());
        assert!(query_score(NodeKind::PhysSoapFilm, "物理").is_some());
    }

    #[test]
    #[ignore = "manual release-mode timing; no machine-independent timing assertion"]
    fn discovery_search_benchmark() {
        use std::time::Instant;
        let base = all();
        let recent = Recent::default();
        let queries = [
            "",
            "円",
            "mesh weld",
            "ボロノイ",
            "twst",
            "nurbs",
            "データ処理",
        ];
        std::hint::black_box(rank(&base, "warm", &recent, None));
        let mut samples = Vec::with_capacity(700);
        for _ in 0..100 {
            for query in queries {
                let start = Instant::now();
                std::hint::black_box(rank(&base, query, &recent, None));
                samples.push(start.elapsed().as_micros());
            }
        }
        samples.sort_unstable();
        eprintln!(
            "catalog={} queries={} p50_us={} p95_us={} max_us={}",
            base.len(),
            samples.len(),
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100],
            samples.last().unwrap()
        );
    }

    #[test]
    #[ignore = "manual release-mode cold and repeated ranking comparison"]
    fn component_ranking_cache_benchmark() {
        use std::hint::black_box;
        use std::time::Instant;

        let base = all();
        let recent = Recent::default();
        let queries = [
            "",
            "mesh",
            "mesh weld",
            "twst",
            "ボロノイ",
            "円",
            "不存在💫",
        ];
        // Exclude the one-time index build from per-keystroke latency.
        black_box(search_index());
        for query in queries {
            let mut cold = Vec::new();
            let mut warm = Vec::new();
            for _ in 0..100 {
                SEARCH_CACHE.with_borrow_mut(|cache| cache.clear());
                RANK_CACHE.with_borrow_mut(|cache| cache.clear());
                let start = Instant::now();
                let first = black_box(rank(&base, query, &recent, None));
                cold.push(start.elapsed().as_micros());
                let start = Instant::now();
                let second = black_box(rank(&base, query, &recent, None));
                warm.push(start.elapsed().as_micros());
                assert_eq!(first, second);
            }
            cold.sort_unstable();
            warm.sort_unstable();
            eprintln!(
                "catalog={} query={query:?} cold_p95_us={} warm_p95_us={} cold_max_us={}",
                base.len(),
                cold[95],
                warm[95],
                cold[99]
            );
        }
    }

    #[test]
    fn katakana_and_hiragana_match_the_same_label() {
        assert_eq!(normalize("マル"), normalize("まる"));
        assert!(query_score(NodeKind::Circle, "マル").is_some());
        assert!(query_score(NodeKind::Circle, "まる").is_some());
    }

    #[test]
    fn node_search_halfwidth_kana_matches_registered_names() {
        let base = NodeKind::library();
        let recent = Recent::default();
        for (kind, full, half) in [
            (NodeKind::Loft, "ロフト", "ﾛﾌﾄ"),
            (NodeKind::Torus, "ドーナツ", "ﾄﾞｰﾅﾂ"),
            (NodeKind::Cylinder, "シリンダー", "ｼﾘﾝﾀﾞｰ"),
            (NodeKind::Mirror, "ミラー", "ﾐﾗｰ"),
            (NodeKind::Circle, "マル", "ﾏﾙ"),
            (NodeKind::Vase, "プリント", "ﾌﾟﾘﾝﾄ"),
            (NodeKind::Number, "数値スライダー", "数値ｽﾗｲﾀﾞｰ"),
        ] {
            let expected = rank(&base, full, &recent, None);
            assert!(expected.contains(&kind), "{full}");
            let padded = format!(" \u{3000}{half}\t ");
            for query in [half, padded.as_str()] {
                assert_eq!(query_score(kind, query), query_score(kind, full), "{query}");
                assert_eq!(rank(&base, query, &recent, None), expected, "{query}");
                for wire in [DataType::Number, DataType::Curve] {
                    assert_eq!(
                        rank(&base, query, &recent, Some(wire)),
                        rank(&base, full, &recent, Some(wire)),
                        "{query}"
                    );
                }
            }
        }
    }

    #[test]
    fn node_search_halfwidth_kana_preserves_other_input_rules() {
        assert_eq!(
            normalize_node_search("ｳﾞ ｶﾞ ﾊﾟ ﾜﾞ ｦﾞ ｶﾀｶﾅ･ｰ"),
            normalize("ヴ ガ パ ヷ ヺ カタカナ・ー")
        );
        assert_eq!(normalize_node_search("ﾅﾞ ﾞ ﾟ"), "なﾞ ﾞ ﾟ");
        // Shared normalization is still used by the command palette.
        assert_eq!(normalize("ﾏﾙ"), "ﾏﾙ");

        let base = NodeKind::library();
        let recent = Recent::default();
        for (kind, canonical, variants) in [
            (NodeKind::Circle, "circle", [" CiRcLe ", "　ＣＩＲＣＬＥ　"]),
            (NodeKind::Circle, "円", [" 円 ", "　円　"]),
            (NodeKind::Loft, "ロフト", ["ろふと", " ロﾌﾄ "]),
        ] {
            let expected = rank(&base, canonical, &recent, None);
            assert!(expected.contains(&kind), "{canonical}");
            for query in variants {
                assert_eq!(rank(&base, query, &recent, None), expected, "{query}");
            }
        }
        assert_eq!(
            rank(&base, "　\t ", &recent, None),
            rank(&base, "", &recent, None)
        );
        assert_eq!(
            rank(&base, "ﾛﾌﾄ twist", &recent, None),
            rank(&base, "ロフト twist", &recent, None)
        );
        assert!(query_score(NodeKind::Loft, "ﾛﾌﾄ twist").is_none());
    }

    #[test]
    fn exact_keyword_beats_typo_tolerant_match() {
        let exact = query_score(NodeKind::Twist, "twist").unwrap_or(0);
        let fuzzy = query_score(NodeKind::Twist, "twst").unwrap_or(0);
        assert!(exact > fuzzy);
        assert!(fuzzy > 0);
    }

    #[test]
    fn every_token_must_match() {
        assert!(query_score(NodeKind::Circle, "円 twist").is_none());
        assert!(query_score(NodeKind::Circle, "円 ring").is_some());
    }

    #[test]
    fn short_english_tokens_do_not_fuzzy_match() {
        // "bx" is too short for typo tolerance, so it must not match a box by accident.
        assert!(query_score(NodeKind::Circle, "bx").is_none());
    }

    #[test]
    fn ranking_puts_the_best_match_first() {
        let ranked = rank(&all(), "twist", &Recent::default(), None);
        assert_eq!(ranked.first(), Some(&NodeKind::Twist));
    }

    #[test]
    fn empty_query_shows_recent_nodes_first_in_recency_order() {
        let mut recent = Recent::default();
        recent.push(NodeKind::Box);
        recent.push(NodeKind::Twist);
        let ranked = rank(&all(), "", &recent, None);
        assert_eq!(ranked[0], NodeKind::Twist);
        assert_eq!(ranked[1], NodeKind::Box);
        assert_eq!(ranked.len(), NodeKind::all().len());
    }

    #[test]
    fn recent_list_has_no_duplicates_and_is_capped() {
        let mut recent = Recent::default();
        for kind in NodeKind::all().iter().take(RECENT_LIMIT + 3) {
            recent.push(*kind);
        }
        recent.push(NodeKind::all()[RECENT_LIMIT + 2]);
        assert_eq!(recent.kinds().len(), RECENT_LIMIT);
        assert_eq!(recent.kinds()[0], NodeKind::all()[RECENT_LIMIT + 2]);
        let unique: std::collections::BTreeSet<_> = recent.kinds().iter().collect();
        assert_eq!(unique.len(), recent.kinds().len());
    }

    #[test]
    fn dropped_wire_prefers_nodes_that_accept_it() {
        let ranked = rank(&all(), "", &Recent::default(), Some(DataType::Number));
        let first = ranked.first().copied();
        assert!(first.is_some_and(|k| accepts_from(k, DataType::Number)));
    }

    #[test]
    fn natural_japanese_and_full_width_english_find_supported_nodes() {
        for (query, expected) in [
            ("円を作る", NodeKind::Circle),
            ("円を作りたい", NodeKind::Circle),
            ("円 を つくりたい", NodeKind::Circle),
            ("点を並べたい", NodeKind::LinearArray),
            ("点をならべたい", NodeKind::LinearArray),
            ("花瓶をねじりたい", NodeKind::Twist),
            ("花器をねじりたい", NodeKind::Twist),
            ("面を作りたい", NodeKind::Plane),
            ("曲面を作りたい", NodeKind::Loft),
            ("花瓶を作りたい", NodeKind::Vase),
            ("　ＣＩＲＣＬＥ　", NodeKind::Circle),
            ("点を並べる", NodeKind::LinearArray),
            ("面を作る", NodeKind::Plane),
            ("花瓶を作る", NodeKind::Vase),
            ("ねじる", NodeKind::Twist),
            ("Construct Point", NodeKind::Point),
            ("Number Slider", NodeKind::Number),
        ] {
            assert_eq!(
                rank(&all(), query, &Recent::default(), None).first(),
                Some(&expected),
                "{query}"
            );
        }
    }

    #[test]
    fn exact_number_slider_aliases_rank_the_scalar_first() {
        let mut recent = Recent::default();
        recent.push(NodeKind::ParamNumberPanel);
        recent.push(NodeKind::ParamRangeSlider);
        for query in [
            "numeric",
            "ＮＵＭＥＲＩＣ",
            "数値スライダー",
            "数値　スライダー",
            "Number Slider",
        ] {
            assert_eq!(
                rank(&all(), query, &recent, None).first(),
                Some(&NodeKind::Number),
                "{query}"
            );
        }
    }

    #[test]
    fn slider_aliases_preserve_other_matches_and_wire_filters() {
        let recent = Recent::default();
        let all = all();
        assert!(rank(&all, "numeric", &recent, None).contains(&NodeKind::ParamNumberPanel));
        for (query, expected) in [
            ("範囲つきスライダー", NodeKind::ParamRangeSlider),
            ("2D スライダー", NodeKind::ParamMdSlider),
        ] {
            assert_eq!(rank(&all, query, &recent, None).first(), Some(&expected));
        }
        assert!(
            !rank(&all, "数値スライダー", &recent, Some(DataType::Curve))
                .contains(&NodeKind::Number)
        );
        assert!(query_score(NodeKind::Number, "numeric remap").is_none());
    }

    #[test]
    fn beginner_search_corpus_has_no_top_one_misses() {
        let mut recent = Recent::default();
        recent.push(NodeKind::Circle);
        recent.push(NodeKind::Twist);
        let cases = [
            ("箱", NodeKind::Box),
            ("ハコ", NodeKind::Box),
            ("box", NodeKind::Box),
            ("ＢＯＸ", NodeKind::Box),
            ("箱をつくりたい", NodeKind::Box),
            ("移動", NodeKind::Move),
            ("いどう", NodeKind::Move),
            ("move", NodeKind::Move),
            ("形をずらしたい", NodeKind::Move),
            ("出力", NodeKind::Output),
            ("しゅつりょく", NodeKind::Output),
            ("output", NodeKind::Output),
            ("STL に書き出したい", NodeKind::Output),
        ];
        for (query, expected) in cases {
            assert_eq!(
                rank(&all(), query, &recent, None).first(),
                Some(&expected),
                "{query}"
            );
        }
        assert!(rank(&all(), "を作る", &recent, None).is_empty());
    }

    #[test]
    fn wire_search_never_suggests_an_incompatible_node() {
        for source in [
            DataType::Number,
            DataType::Point,
            DataType::Curve,
            DataType::Mesh,
            DataType::Geometry,
            DataType::Any,
        ] {
            let ranked = rank(&all(), "", &Recent::default(), Some(source));
            assert!(!ranked.is_empty());
            assert!(ranked.iter().all(|kind| accepts_from(*kind, source)));
        }
        assert!(rank(&all(), "円を作る", &Recent::default(), Some(DataType::Mesh)).is_empty());
        assert!(
            rank(
                &all(),
                "円を作りたい",
                &Recent::default(),
                Some(DataType::Mesh)
            )
            .is_empty()
        );
        let twists = rank(
            &all(),
            "花瓶をねじりたい",
            &Recent::default(),
            Some(DataType::Mesh),
        );
        assert_eq!(twists, vec![NodeKind::Twist]);
    }

    #[test]
    fn wire_ports_rank_exact_before_generic_and_preserve_declared_ties() {
        for source in [
            DataType::Number,
            DataType::Point,
            DataType::Curve,
            DataType::Mesh,
            DataType::Geometry,
            DataType::Any,
        ] {
            for kind in NodeKind::library() {
                let ports = compatible_inputs(kind, source);
                assert!(ports.iter().all(|port| port.kind.accepts(source)));
                assert!(ports.windows(2).all(|pair| {
                    port_quality(pair[0].kind, source) >= port_quality(pair[1].kind, source)
                }));
                assert_eq!(
                    first_compatible_input(kind, source),
                    kind.spec()
                        .inputs
                        .iter()
                        .find(|input| input.kind.accepts(source))
                        .map(|input| input.key)
                );
            }
        }
    }

    #[test]
    fn wire_ranking_prioritizes_typed_ports_over_generic_for_equal_search() {
        let base = [NodeKind::Add, NodeKind::Reroute];
        let ranked = rank(&base, "", &Recent::default(), Some(DataType::Number));
        assert_eq!(ranked.first(), Some(&NodeKind::Add));
    }

    #[test]
    fn first_compatible_input_skips_incompatible_ports() {
        let key = first_compatible_input(NodeKind::Move, DataType::Number);
        assert!(key.is_some());
    }

    #[test]
    fn command_search_is_explicit_and_non_fuzzy() {
        use PaletteCommand::*;
        assert!(rank_commands("箱").is_none());
        assert_eq!(rank_commands(">").unwrap().len(), PaletteCommand::ALL.len());
        for (query, expected) in [
            ("> 保存", Save),
            (">save", Save),
            (">名前を付けて保存", SaveAs),
            (">コピー保存", SaveCopy),
            (">save copy", SaveCopy),
            ("＞ ＳＴＬ", Export),
            (">初心者", Tutorial),
            (">help", Help),
            (">エラー", Diagnostics),
        ] {
            assert_eq!(rank_commands(query).unwrap().first(), Some(&expected));
        }
        assert!(rank_commands(">sv").unwrap().is_empty());
    }

    #[test]
    fn nav_presets_map_drags_and_scrolls() {
        let primary = DragInput {
            primary: true,
            ..Default::default()
        };
        let shift_primary = DragInput {
            primary: true,
            shift: true,
            ..Default::default()
        };
        let middle = DragInput {
            middle: true,
            ..Default::default()
        };
        let shift_middle = DragInput {
            middle: true,
            shift: true,
            ..Default::default()
        };
        let secondary = DragInput {
            secondary: true,
            ..Default::default()
        };
        // Standard keeps the existing assignments.
        assert_eq!(
            drag_action(NavPreset::Standard, primary),
            Some(NavAction::Orbit)
        );
        assert_eq!(
            drag_action(NavPreset::Standard, shift_primary),
            Some(NavAction::Pan)
        );
        assert_eq!(
            drag_action(NavPreset::Standard, middle),
            Some(NavAction::Pan)
        );
        assert_eq!(drag_action(NavPreset::Standard, secondary), None);
        // Trackpad drags match standard, and its scroll moves the view.
        assert_eq!(
            drag_action(NavPreset::Trackpad, primary),
            Some(NavAction::Orbit)
        );
        assert_eq!(
            drag_action(NavPreset::Trackpad, shift_primary),
            Some(NavAction::Pan)
        );
        assert_eq!(scroll_action(NavPreset::Trackpad, false), NavAction::Pan);
        assert_eq!(scroll_action(NavPreset::Trackpad, true), NavAction::Zoom);
        // Mouse: the middle button orbits, shift + middle or right drag moves.
        assert_eq!(
            drag_action(NavPreset::Mouse, middle),
            Some(NavAction::Orbit)
        );
        assert_eq!(
            drag_action(NavPreset::Mouse, shift_middle),
            Some(NavAction::Pan)
        );
        assert_eq!(
            drag_action(NavPreset::Mouse, secondary),
            Some(NavAction::Pan)
        );
        assert_eq!(scroll_action(NavPreset::Mouse, false), NavAction::Zoom);
        assert_eq!(scroll_action(NavPreset::Standard, false), NavAction::Zoom);
    }

    #[test]
    fn nav_preset_round_trips_through_settings_keys() {
        for preset in NavPreset::ALL {
            assert_eq!(NavPreset::parse(preset.key()), Some(preset));
            assert!(preset.table().iter().all(|(_, view, _)| !view.is_empty()));
        }
        assert_eq!(NavPreset::parse("bogus"), None);
        let settings = SettingsSnapshot::from_text("navigation_preset=mouse\n");
        assert_eq!(load_nav_preset(&settings), NavPreset::Mouse);
        let missing = SettingsSnapshot::from_text("theme=dark\n");
        assert_eq!(load_nav_preset(&missing), NavPreset::Standard);
    }

    #[test]
    fn hover_labels_default_on_and_read_the_off_setting() {
        assert!(load_hover_labels(&SettingsSnapshot::from_text(
            "theme=dark\n"
        )));
        assert!(!load_hover_labels(&SettingsSnapshot::from_text(
            "hover_labels=off\n"
        )));
        assert!(load_hover_labels(&SettingsSnapshot::from_text(
            "hover_labels=on\n"
        )));
    }

    #[test]
    fn one_line_keeps_the_first_line_only() {
        assert_eq!(one_line("abc\ndef", 10), "abc");
        assert_eq!(one_line("あいうえお", 3), "あいう…");
        assert_eq!(one_line("", 3), "");
    }

    #[test]
    fn snapping_rounds_to_the_grid() {
        assert_eq!(snap(13.0, 24.0), 24.0);
        assert_eq!(snap(11.0, 24.0), 0.0);
        assert_eq!(snap(-13.0, 24.0), -24.0);
        assert_eq!(snap(13.0, 0.0), 13.0);
    }

    #[test]
    fn grasshopper_english_names_find_nodes() {
        assert!(query_score(NodeKind::RadialArray, "polar array").is_some());
        assert!(query_score(NodeKind::Point, "construct point").is_some());
    }

    #[test]
    fn signature_lists_inputs_and_output_once() {
        let text = signature(NodeKind::Circle);
        assert!(text.contains('→'));
        assert!(text.ends_with(NodeKind::Circle.spec().output.label()));
        let numbers = text.matches("数値").count();
        assert!(numbers <= 2);
    }

    #[test]
    fn display_scale_rejects_corrupt_or_out_of_range_values() {
        for valid in ["0.85", "1.00", "1.35"] {
            assert_eq!(parse_ui_scale(valid), valid.parse::<f32>().ok());
        }
        for invalid in [
            "", "NaN", "inf", "-inf", "0", "-1", "1.36", "1e30", "broken",
        ] {
            assert_eq!(parse_ui_scale(invalid), None);
        }
    }

    #[test]
    fn batch_settings_replace_only_matching_keys() {
        let old = "# keep\ntheme=dark\nrecent=old\nrecent=duplicate\nunknown=a=b\n";
        let updated = replace_settings(old, &["recent=new", "favorites=box"]).unwrap();
        assert_eq!(
            updated,
            "# keep\ntheme=dark\nunknown=a=b\nrecent=new\nfavorites=box\n"
        );
        assert_eq!(
            replace_settings(&updated, &["recent=new", "favorites=box"]).unwrap(),
            updated
        );
        for invalid in [
            vec!["missing_equals"],
            vec!["=empty"],
            vec!["x=1\ny=2"],
            vec!["x=1", "x=2"],
        ] {
            assert!(replace_settings(old, &invalid).is_err());
        }
    }

    #[test]
    fn settings_write_preserves_unreadable_file_and_updates_related_keys() {
        let directory = std::env::temp_dir().join(format!(
            "nodes-ui-settings-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("settings.txt");
        save_setting_lines_to(&path, &["theme=dark"]).unwrap();
        save_setting_lines_to(&path, &["recent=box", "favorites=circle"]).unwrap();
        let expected = "theme=dark\nrecent=box\nfavorites=circle\n";
        assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
        assert!(save_setting_lines_to(&path, &["invalid"]).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
        std::fs::write(&path, [0xff, 0xfe]).unwrap();
        assert!(save_setting_lines_to(&path, &["theme=light"]).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), vec![0xff, 0xfe]);
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn palette_lists_migrate_once_and_empty_favorites_survive_restart() {
        use crate::node_shelf::{list_setting_lines, restore_lists, toggle_favorite};
        let directory = std::env::temp_dir().join(format!(
            "nodes-palette-lists-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("settings.txt");
        std::fs::write(
            &path,
            "theme=dark\nunknown=keep\nrecent=box,circle,box,missing\n",
        )
        .unwrap();
        let read = || SettingsSnapshot::from_text(&std::fs::read_to_string(&path).unwrap());
        let write = |favorites: &[NodeKind], recent: &[NodeKind]| {
            let [favorites, recent] = list_setting_lines(favorites, recent);
            save_setting_lines_to(&path, &[&favorites, &recent])
        };
        let now = std::time::Instant::now();
        let legacy = || BTreeSet::from([NodeKind::Box]);
        let (mut favorites, mut recent, mut persistence) = restore_lists(&read(), legacy);
        assert_eq!(favorites, vec![NodeKind::Box]);
        assert_eq!(recent.kinds(), &[NodeKind::Box, NodeKind::Circle]);
        // Simulate a failed migration write, followed by removing the legacy entry.
        assert_eq!(
            persistence.flush(&favorites, recent.kinds(), now, false, |_, _| {
                Err("disk".into())
            }),
            Some("disk".into())
        );
        toggle_favorite(&mut favorites, NodeKind::Box);
        // A forced flush must write the empty key, even with recents unchanged.
        assert_eq!(
            persistence.flush(&favorites, recent.kinds(), now, true, write),
            None
        );
        recent.record(NodeKind::Circle);
        assert_eq!(
            persistence.flush(&favorites, recent.kinds(), now, false, write),
            None
        );
        let (favorites, recent, _) = restore_lists(&read(), || panic!("legacy must not be read"));
        assert!(favorites.is_empty());
        assert_eq!(recent.kinds(), &[NodeKind::Circle, NodeKind::Box]);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("theme=dark\nunknown=keep\n"));
        assert!(text.contains("favorites=\n"));
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn untouched_legacy_favorites_migrate_without_a_user_edit() {
        use crate::node_shelf::{list_setting_lines, restore_lists};
        let settings = SettingsSnapshot::from_text("theme=dark\n");
        let (favorites, recent, mut persistence) =
            restore_lists(&settings, || BTreeSet::from([NodeKind::Circle]));
        let now = std::time::Instant::now();
        let mut written = None;
        assert_eq!(
            persistence.flush(&favorites, recent.kinds(), now, false, |f, r| {
                let [favorites, recent] = list_setting_lines(f, r);
                written = Some(replace_settings("theme=dark\n", &[&favorites, &recent])?);
                Ok(())
            }),
            None
        );
        let written = written.unwrap();
        let (restored, _, _) = restore_lists(&SettingsSnapshot::from_text(&written), || {
            panic!("migration is complete")
        });
        assert_eq!(restored, vec![NodeKind::Circle]);
    }

    #[test]
    fn explicit_favorite_order_and_recent_limit_survive_settings_reload() {
        use crate::node_shelf::{format_kinds, restore_lists};
        let kinds = NodeKind::all();
        let text = format!(
            "favorites=circle,box,circle,missing\nrecent={}\n",
            format_kinds(&kinds[..RECENT_LIMIT + 2])
        );
        let (favorites, recent, _) = restore_lists(&SettingsSnapshot::from_text(&text), || {
            panic!("explicit list wins")
        });
        assert_eq!(favorites, vec![NodeKind::Circle, NodeKind::Box]);
        assert_eq!(recent.kinds(), &kinds[..RECENT_LIMIT]);
    }

    #[test]
    fn saved_theme_round_trips() {
        for mode in theme::Mode::ALL {
            assert_eq!(parse_theme(&format_theme(mode)), Some(mode));
        }
        assert_eq!(parse_theme("theme=dark"), Some(theme::Mode::Dark));
        assert_eq!(parse_theme("garbage"), None);
        assert_eq!(parse_theme("theme=pink"), None);
    }
}
