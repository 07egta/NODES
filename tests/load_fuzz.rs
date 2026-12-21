//! Deterministic mutation fuzz for the project file loaders.
//!
//! Valid saved projects (ordinary v1 and tagged multi-port v2) are mutated at
//! the byte level and at the JSON structure level, then decoded under
//! `catch_unwind` with a wall-clock and peak-allocation budget per input.
//! A loader may refuse any of these inputs, but it must return an error
//! instead of panicking, hanging or allocating without bound.
//!
//! No external fuzz dependency: a fixed-seed xorshift generator keeps every
//! run identical, so a failure prints the seed, case number and mutation.

use nodes::engine::Evaluator;
use nodes::model::{Graph, NodeKind};
use nodes::multi_port::PortProject;
use nodes::persistence::{self, MAX_PROJECT_BYTES, Project, ports::PortFile};
use serde_json::{Map, Value};
use std::alloc::{GlobalAlloc, Layout, System};
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Counts live heap bytes so each decode can be held to a peak budget.
struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
/// The allocation counter is process-wide, so measured cases never overlap.
static SERIAL: Mutex<()> = Mutex::new(());
/// Worst observed decode, reported so the budgets' headroom stays visible.
static WORST_MICROS: AtomicU64 = AtomicU64::new(0);
static WORST_PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() {
            let live = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK.fetch_max(live, Ordering::Relaxed);
        }
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let moved = unsafe { System.realloc(pointer, layout, size) };
        if !moved.is_null() {
            if size >= layout.size() {
                let live =
                    LIVE.fetch_add(size - layout.size(), Ordering::Relaxed) + size - layout.size();
                PEAK.fetch_max(live, Ordering::Relaxed);
            } else {
                LIVE.fetch_sub(layout.size() - size, Ordering::Relaxed);
            }
        }
        moved
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Generous for an unoptimized test build on a shared CI runner; a real hang
/// or quadratic blow-up on these few-kilobyte inputs exceeds it by far.
const TIME_BUDGET: Duration = Duration::from_secs(5);
/// A loader may legitimately allocate a multiple of an 8 MiB file, never more.
const ALLOC_BUDGET: usize = 256 * 1024 * 1024;

const SEEDS: &[(&str, &[u8])] = &[
    ("examples/01", include_bytes!("../examples/01.morph")),
    ("examples/09", include_bytes!("../examples/09.morph")),
    ("examples/14", include_bytes!("../examples/14.morph")),
    (
        "examples/omega-expansion11-brep-edit",
        include_bytes!("../examples/omega-expansion11-brep-edit.morph"),
    ),
    (
        "historical/short-knot-span-baked",
        include_bytes!("fixtures/historical_native_v1/short-knot-span-baked.morph"),
    ),
    (
        "native_reference_valid_v1",
        include_bytes!("fixtures/native_reference_valid_v1.morph"),
    ),
    (
        "native_reference_valid_v2",
        include_bytes!("fixtures/native_reference_valid_v2.morph"),
    ),
    (
        "morph_1045_v1",
        include_bytes!("fixtures/morph_1045_v1.morph"),
    ),
    (
        "morph_1045_v2",
        include_bytes!("fixtures/morph_1045_v2.json"),
    ),
];

/// The file seeds carry few fixed values, so build one whose baked payloads
/// cover every stored geometry kind: the exact-geometry decoders (NURBS
/// curves and surfaces, STEP B-rep text, SubD cages, meshes) are the parts of
/// the loader that do real work on untrusted numbers.
fn geometry_seed() -> Vec<u8> {
    let kinds = [
        NodeKind::Box,
        NodeKind::ExactBox,
        NodeKind::Circle,
        NodeKind::PlaneSurface,
        NodeKind::NurbsPanel,
        NodeKind::SphereSurface,
        NodeKind::TorusSurface,
        NodeKind::SubdBoxCage,
    ];
    let mut graph = Graph::default();
    let ids: Vec<_> = kinds
        .iter()
        .enumerate()
        .map(|(i, kind)| graph.add(*kind, [0.0, 120.0 * i as f32]).unwrap())
        .collect();
    let mut outputs = Evaluator::default().evaluate(&graph, &|| false).outputs;
    for (kind, id) in kinds.iter().zip(ids) {
        let tree = outputs
            .remove(&id)
            .and_then(Result::ok)
            .unwrap_or_else(|| panic!("{kind:?} did not evaluate"));
        graph
            .bake_node(id, &tree)
            .unwrap_or_else(|error| panic!("{kind:?} could not be fixed: {error}"));
    }
    let project = Project::new("load fuzz geometry seed", graph);
    let bytes = serde_json::to_vec_pretty(&project).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    for stored in ["mesh", "curve", "surface", "brep", "cage"] {
        assert!(
            text.contains(&format!("\"type\": \"{stored}\"")),
            "geometry seed lost its {stored} payload"
        );
    }
    bytes
}

struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }

    fn chance(&mut self, one_in: u64) -> bool {
        self.next().is_multiple_of(one_in)
    }
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn scratch() -> Scratch {
    let path = std::env::temp_dir().join(format!("nodes-load-fuzz-{}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    Scratch(path)
}

/// Run every loader entry point on `bytes`. Panics, time and memory overruns
/// are reported with `label` so the case can be reproduced exactly.
fn load_all(label: &str, bytes: &[u8], file: &Path, failures: &mut Vec<String>) {
    fs::write(file, bytes).unwrap();
    let entries: [(&str, &dyn Fn()); 5] = [
        ("persistence::decode_project", &|| {
            let _ = persistence::decode_project(bytes);
        }),
        ("persistence::load", &|| {
            let _ = persistence::load(file);
        }),
        ("PortProject::decode", &|| {
            let _ = PortProject::decode(bytes);
        }),
        ("PortProject::load_tagged", &|| {
            let _ = PortProject::load_tagged(file);
        }),
        ("PortFile::open", &|| {
            let _ = PortFile::open(file);
        }),
    ];
    for (name, entry) in entries {
        let baseline = LIVE.load(Ordering::Relaxed);
        PEAK.store(baseline, Ordering::Relaxed);
        let started = Instant::now();
        let outcome = catch_unwind(AssertUnwindSafe(entry));
        let elapsed = started.elapsed();
        let peak = PEAK.load(Ordering::Relaxed).saturating_sub(baseline);
        WORST_MICROS.fetch_max(elapsed.as_micros() as u64, Ordering::Relaxed);
        WORST_PEAK.fetch_max(peak, Ordering::Relaxed);
        let problem = if outcome.is_err() {
            Some("panicked".to_owned())
        } else if elapsed > TIME_BUDGET {
            Some(format!("took {elapsed:?}"))
        } else if peak > ALLOC_BUDGET {
            Some(format!("allocated {peak} bytes"))
        } else {
            None
        };
        if let Some(problem) = problem {
            failures.push(format!(
                "{name} {problem} on {label} ({} bytes)",
                bytes.len()
            ));
        }
    }
}

fn mutate_bytes(rng: &mut XorShift, seed: &[u8]) -> (Vec<u8>, &'static str) {
    let mut bytes = seed.to_vec();
    match rng.below(6) {
        0 => {
            for _ in 0..=rng.below(4) {
                let at = rng.below(bytes.len());
                bytes[at] ^= 1 << rng.below(8);
            }
            (bytes, "bit flip")
        }
        1 => {
            bytes.truncate(rng.below(bytes.len()));
            (bytes, "truncate")
        }
        2 => {
            let at = rng.below(bytes.len());
            let syntax = b"{}[]\",:-0123456789eE.nNtf \\";
            let byte = syntax[rng.below(syntax.len())];
            bytes.insert(at, byte);
            (bytes, "insert syntax byte")
        }
        3 => {
            let start = rng.below(bytes.len());
            let end = (start + 1 + rng.below(64)).min(bytes.len());
            let slice = bytes[start..end].to_vec();
            let at = rng.below(bytes.len());
            bytes.splice(at..at, slice);
            (bytes, "duplicate span")
        }
        4 => {
            let start = rng.below(bytes.len());
            let end = (start + 1 + rng.below(64)).min(bytes.len());
            bytes.drain(start..end);
            (bytes, "remove span")
        }
        _ => {
            // Replace one numeric literal with a hostile spelling.
            let digits: Vec<usize> = bytes
                .iter()
                .enumerate()
                .filter(|(i, b)| {
                    b.is_ascii_digit() && (*i == 0 || !bytes[*i - 1].is_ascii_alphanumeric())
                })
                .map(|(i, _)| i)
                .collect();
            if digits.is_empty() {
                return (bytes, "no number");
            }
            let start = digits[rng.below(digits.len())];
            let mut end = start;
            while end < bytes.len() && b"0123456789.eE+-".contains(&bytes[end]) {
                end += 1;
            }
            let spelling: &[u8] = [
                &b"NaN"[..],
                b"Infinity",
                b"-Infinity",
                b"1e400",
                b"-1e400",
                b"18446744073709551616",
                b"18446744073709551615",
                b"4294967296",
                b"9223372036854775807",
                b"-9223372036854775808",
                b"1e-400",
                b"00",
                b"1.",
            ][rng.below(13)];
            bytes.splice(start..end, spelling.iter().copied());
            (bytes, "hostile number")
        }
    }
}

/// Visit a random value in the JSON tree.
fn pick<'a>(rng: &mut XorShift, value: &'a mut Value, depth: usize) -> &'a mut Value {
    let children = match value {
        Value::Array(items) => items.len(),
        Value::Object(map) => map.len(),
        _ => 0,
    };
    if children == 0 || depth > 40 || rng.chance(4) {
        return value;
    }
    let index = rng.below(children);
    match value {
        Value::Array(items) => pick(rng, &mut items[index], depth + 1),
        Value::Object(map) => {
            let (_, child) = map.iter_mut().nth(index).unwrap();
            pick(rng, child, depth + 1)
        }
        _ => unreachable!(),
    }
}

fn node_ids(value: &Value, out: &mut Vec<u64>) {
    match value {
        Value::Object(map) => {
            if let Some(id) = map.get("id").and_then(Value::as_u64) {
                out.push(id);
            }
            map.values().for_each(|v| node_ids(v, out));
        }
        Value::Array(items) => items.iter().for_each(|v| node_ids(v, out)),
        _ => {}
    }
}

fn nested(depth: usize) -> Value {
    let mut value = Value::from(1);
    for i in 0..depth {
        value = if i % 2 == 0 {
            Value::Array(vec![value])
        } else {
            let mut map = Map::new();
            map.insert("x".into(), value);
            Value::Object(map)
        };
    }
    value
}

fn mutate_structure(rng: &mut XorShift, seed: &[u8]) -> (Vec<u8>, &'static str) {
    let mut root: Value = serde_json::from_slice(seed).unwrap();
    let mut ids = Vec::new();
    node_ids(&root, &mut ids);
    let mut kind = "none";
    for _ in 0..=rng.below(3) {
        let target = pick(rng, &mut root, 0);
        kind = match rng.below(13) {
            0 => {
                if let Value::Object(map) = target
                    && !map.is_empty()
                {
                    let key = map.keys().nth(rng.below(map.len())).unwrap().clone();
                    map.remove(&key);
                }
                "remove field"
            }
            1 => {
                if let Value::Array(items) = target
                    && !items.is_empty()
                {
                    let at = rng.below(items.len());
                    let copy = items[at].clone();
                    items.insert(at, copy);
                }
                "duplicate element"
            }
            2 => {
                if let Value::Array(items) = target
                    && !items.is_empty()
                {
                    items.remove(rng.below(items.len()));
                }
                "remove element"
            }
            3 => {
                *target = [
                    Value::from(u64::MAX),
                    Value::from(i64::MIN),
                    Value::from(f64::MAX),
                    Value::from(-f64::MAX),
                    Value::from(1.0e300),
                    Value::from(4_294_967_295_u64),
                    Value::from(1_000_000_000_u64),
                    Value::from(-1),
                    Value::from(0),
                    Value::from(f64::MIN_POSITIVE / 4.0),
                ][rng.below(10)]
                .clone();
                "huge number"
            }
            4 => {
                *target = nested(20 + rng.below(140));
                "deep nesting"
            }
            5 => {
                // A large but in-budget repeated array: each copy is cheap in
                // JSON and stresses validators that scale with element count.
                if let Value::Array(items) = target
                    && let Some(first) = items.first().cloned()
                {
                    let count = 1 + rng.below(20_000);
                    let encoded = serde_json::to_vec(&first).unwrap().len().max(1);
                    let count = count.min(MAX_PROJECT_BYTES / 2 / encoded);
                    items.extend(std::iter::repeat_n(first, count));
                }
                "huge count"
            }
            6 => {
                if let Value::Object(map) = target {
                    map.insert(
                        "kind".into(),
                        ["no_such_node", "", "cluster", "number", "\u{0}"][rng.below(5)].into(),
                    );
                }
                "unknown node kind"
            }
            7 => {
                if !ids.is_empty() {
                    *target = Value::from(ids[rng.below(ids.len())]);
                }
                "existing id elsewhere (cycle/duplicate)"
            }
            8 => {
                *target = Value::from(1_000_000 + rng.below(1_000_000) as u64);
                "dangling id"
            }
            9 => {
                *target = [
                    Value::Null,
                    Value::Bool(true),
                    Value::String(String::new()),
                    Value::Array(Vec::new()),
                    Value::Object(Map::new()),
                    Value::String("x".repeat(4096)),
                ][rng.below(6)]
                .clone();
                "type confusion"
            }
            10 => {
                if let Value::Object(map) = target {
                    map.insert("unknown_field".into(), Value::from(1));
                }
                "unknown field"
            }
            11 => {
                // Swap all ids in an object for one already used elsewhere.
                if let Value::Object(map) = target
                    && map.contains_key("id")
                    && !ids.is_empty()
                {
                    map.insert("id".into(), Value::from(ids[rng.below(ids.len())]));
                }
                "duplicate node id"
            }
            _ => {
                *target = Value::from(rng.next() as f64 * 1.0e-3);
                "random float"
            }
        };
    }
    let mut bytes = serde_json::to_vec_pretty(&root).unwrap();
    if bytes.len() > MAX_PROJECT_BYTES {
        bytes.truncate(MAX_PROJECT_BYTES);
    }
    (bytes, kind)
}

/// Collect every fixed-value item (objects tagged with a stored `type`).
fn payload_items<'a>(value: &'a mut Value, out: &mut Vec<&'a mut Map<String, Value>>) {
    match value {
        Value::Object(map) => {
            if map.get("type").and_then(Value::as_str).is_some()
                && map
                    .keys()
                    .any(|k| ["step", "surface", "curve", "cage", "vertices"].contains(&k.as_str()))
            {
                out.push(map);
            } else {
                for child in map.values_mut() {
                    payload_items(child, out);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|v| payload_items(v, out)),
        _ => {}
    }
}

/// Mutate STEP text line-wise: entity references, counts and numbers are the
/// parts a hand-edited or damaged B-rep most often gets wrong.
fn mutate_step(rng: &mut XorShift, step: &str) -> String {
    let mut lines: Vec<String> = step.lines().map(str::to_owned).collect();
    if lines.is_empty() {
        return step.to_owned();
    }
    let at = rng.below(lines.len());
    match rng.below(7) {
        0 => {
            lines.remove(at);
        }
        1 => {
            let copy = lines[at].clone();
            lines.insert(rng.below(lines.len()), copy);
        }
        2 => {
            // Point an entity reference somewhere else: dangling, self or huge.
            let line = &lines[at];
            if let Some(hash) = line.match_indices('#').map(|(i, _)| i).nth(1) {
                let end = line[hash + 1..]
                    .find(|c: char| !c.is_ascii_digit())
                    .map_or(line.len(), |e| hash + 1 + e);
                let own = line[1..].split('=').next().unwrap_or("1").trim().to_owned();
                let target = [
                    own,
                    "0".into(),
                    "999999".into(),
                    "18446744073709551616".into(),
                    "1".into(),
                ][rng.below(5)]
                .clone();
                lines[at] = format!("{}{}{}", &line[..=hash], target, &line[end..]);
            }
        }
        3 => {
            let line = &mut lines[at];
            if let Some(i) = line.find(|c: char| c.is_ascii_digit() || c == '.') {
                let end = line[i..]
                    .find(|c: char| !(c.is_ascii_digit() || ".eE+-".contains(c)))
                    .map_or(line.len(), |e| i + e);
                let spelling = [
                    "1E400",
                    "-1E400",
                    "0",
                    "-1",
                    "99999999999",
                    "1.E-400",
                    "NAN",
                    ".",
                ][rng.below(8)];
                line.replace_range(i..end, spelling);
            }
        }
        4 => {
            let cut = rng.below(lines[at].len() + 1);
            let line = &mut lines[at];
            let cut = (0..=cut)
                .rev()
                .find(|&c| line.is_char_boundary(c))
                .unwrap_or(0);
            line.truncate(cut);
        }
        5 => {
            // Duplicate a parenthesised list element, growing a list count.
            let line = &mut lines[at];
            if let (Some(open), Some(close)) = (line.find('('), line.rfind(')'))
                && open < close
            {
                let inner = line[open + 1..close].to_owned();
                line.replace_range(open + 1..close, &format!("{inner},{inner}"));
            }
        }
        _ => {
            let a = rng.below(lines.len());
            lines.swap(at, a);
        }
    }
    lines.join("\n")
}

/// Semantic edits of one fixed geometry payload: counts that disagree with
/// their arrays, hostile degrees and indices, and damaged STEP text.
fn mutate_payload(rng: &mut XorShift, seed: &[u8]) -> Option<(Vec<u8>, &'static str)> {
    let mut root: Value = serde_json::from_slice(seed).ok()?;
    let mut items = Vec::new();
    payload_items(&mut root, &mut items);
    if items.is_empty() {
        return None;
    }
    let index = rng.below(items.len());
    let item = &mut items[index];
    let hostile = [
        Value::from(0),
        Value::from(1),
        Value::from(2),
        Value::from(65_535),
        Value::from(u32::MAX),
        Value::from(u64::MAX),
        Value::from(-1),
        Value::from(1.0e300),
    ];
    let kind = if let Some(Value::String(step)) = item.get_mut("step") {
        *step = mutate_step(rng, step);
        "step text"
    } else {
        // Any integer or array somewhere inside the payload.
        // JSON pointers to every value inside the payload, below `type`.
        fn pointers(value: &Value, at: String, out: &mut Vec<String>) {
            match value {
                Value::Array(items) => {
                    for (i, v) in items.iter().enumerate() {
                        pointers(v, format!("{at}/{i}"), out);
                    }
                }
                Value::Object(map) => {
                    for (key, v) in map {
                        pointers(v, format!("{at}/{key}"), out);
                    }
                }
                _ => {}
            }
            out.push(at);
        }
        let mut slots = Vec::new();
        for (key, value) in item.iter() {
            if key != "type" {
                pointers(value, format!("/{key}"), &mut slots);
            }
        }
        let mut payload = Value::Object(std::mem::take(&mut **item));
        let pointer = &slots[rng.below(slots.len())];
        let target = payload
            .pointer_mut(pointer)
            .expect("pointer was collected from this payload");
        let kind = match target {
            Value::Array(list) if !list.is_empty() && rng.chance(2) => {
                if rng.chance(2) {
                    list.truncate(rng.below(list.len()));
                    "payload array shortened"
                } else {
                    let first = list[rng.below(list.len())].clone();
                    let count = 1 + rng.below(64);
                    list.extend(std::iter::repeat_n(first, count));
                    "payload array lengthened"
                }
            }
            _ => {
                *target = hostile[rng.below(hostile.len())].clone();
                "payload hostile value"
            }
        };
        if let Value::Object(map) = payload {
            **item = map;
        }
        kind
    };
    let bytes = serde_json::to_vec_pretty(&root).ok()?;
    (bytes.len() <= MAX_PROJECT_BYTES).then_some((bytes, kind))
}

/// Text-level cases that `serde_json::Value` cannot spell.
fn handcrafted(seed: &[u8]) -> Vec<(String, Vec<u8>)> {
    let text = String::from_utf8_lossy(seed).into_owned();
    let mut cases = Vec::new();
    // Duplicate members at the top level and inside the graph object.
    cases.push((
        "duplicate top-level member".into(),
        text.replacen('{', "{\"name\":\"a\",", 1).into_bytes(),
    ));
    cases.push((
        "duplicate graph member".into(),
        text.replacen("\"nodes\"", "\"nodes\": [], \"nodes\"", 1)
            .into_bytes(),
    ));
    // Nesting far past serde's recursion limit, at several insertion points.
    for depth in [127, 129, 1_000, 100_000] {
        for anchor in ["\"name\"", "\"params\"", "\"nodes\"", "\"position\""] {
            if let Some(at) = text.find(anchor) {
                let open = "[".repeat(depth);
                let mut bytes = text.as_bytes()[..at].to_vec();
                bytes.extend_from_slice(b"\"deep\":");
                bytes.extend_from_slice(open.as_bytes());
                bytes.extend(std::iter::repeat_n(b']', depth));
                bytes.extend_from_slice(b",");
                bytes.extend_from_slice(&text.as_bytes()[at..]);
                cases.push((format!("nesting {depth} before {anchor}"), bytes));
            }
        }
    }
    // Unterminated nesting and a huge whitespace run at the size limit.
    cases.push(("unterminated nesting".into(), vec![b'['; 1 << 20]));
    let mut padded = seed.to_vec();
    padded.resize(MAX_PROJECT_BYTES, b' ');
    cases.push(("padded to the byte limit".into(), padded));
    let mut over = seed.to_vec();
    over.resize(MAX_PROJECT_BYTES + 1, b' ');
    cases.push(("one byte over the limit".into(), over));
    cases.push(("empty".into(), Vec::new()));
    cases.push(("BOM".into(), [b"\xEF\xBB\xBF", seed].concat()));
    let mut invalid = seed.to_vec();
    if let Some(at) = invalid.iter().position(|&b| b == b'"') {
        invalid.insert(at + 1, 0xFF);
    }
    cases.push(("invalid UTF-8".into(), invalid));
    cases
}

fn run_campaign(seed_value: u64, cases_per_seed: usize) {
    let _serial = SERIAL.lock().unwrap_or_else(|poison| poison.into_inner());
    let dir = scratch();
    let file = dir.0.join("case.morph");
    let mut rng = XorShift(seed_value);
    let mut failures = Vec::new();
    // How far mutants get: proves the campaign exercises validation, not
    // only the JSON syntax check.
    let (mut accepted, mut refused_after_parse, mut total) = (0, 0, 0);
    // A longer local campaign: NODES_LOAD_FUZZ_CASES=20000 cargo test --test load_fuzz
    let cases_per_seed = std::env::var("NODES_LOAD_FUZZ_CASES")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(cases_per_seed);
    let geometry = geometry_seed();
    let seeds = SEEDS
        .iter()
        .copied()
        .chain([("generated/all-fixed-geometry", geometry.as_slice())]);
    // Narrow a local campaign to seeds whose name contains this text.
    let only = std::env::var("NODES_LOAD_FUZZ_ONLY").unwrap_or_default();
    for (name, seed) in seeds.filter(|(name, _)| name.contains(only.as_str())) {
        // The seeds themselves must still load: the fuzz baseline is valid.
        assert!(
            PortProject::decode(seed).is_ok(),
            "seed {name} no longer loads: {:?}",
            PortProject::decode(seed).err()
        );
        for (label, bytes) in handcrafted(seed) {
            load_all(&format!("{name} / {label}"), &bytes, &file, &mut failures);
        }
        for case in 0..cases_per_seed {
            let payload = if rng.chance(3) {
                mutate_payload(&mut rng, seed)
            } else {
                None
            };
            let (bytes, kind) = match payload {
                Some(mutant) => mutant,
                None if rng.chance(2) => mutate_bytes(&mut rng, seed),
                None => mutate_structure(&mut rng, seed),
            };
            load_all(
                &format!("{name} / rng {seed_value:#x} case {case} / {kind}"),
                &bytes,
                &file,
                &mut failures,
            );
            total += 1;
            match catch_unwind(|| persistence::decode_project(&bytes)) {
                Ok(Ok(_)) => accepted += 1,
                Ok(Err(error)) if !error.starts_with("作品の内容を読み取れませんでした") => {
                    refused_after_parse += 1
                }
                _ => {}
            }
        }
    }
    eprintln!(
        "load fuzz {seed_value:#x}: {total} mutants, {accepted} accepted, \
         {refused_after_parse} refused by validation after parsing; slowest decode \
         {} ms, largest peak allocation {} KiB",
        WORST_MICROS.load(Ordering::Relaxed) / 1000,
        WORST_PEAK.load(Ordering::Relaxed) / 1024
    );
    assert!(
        accepted > 0 && refused_after_parse > total / 50,
        "mutants no longer reach validation: {accepted} accepted, \
         {refused_after_parse} refused after parsing of {total}"
    );
    assert!(
        failures.is_empty(),
        "{} loader failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn malformed_projects_are_refused_without_panic_hang_or_unbounded_allocation() {
    run_campaign(0x9E37_79B9_7F4A_7C15, 200);
}

#[test]
fn second_fuzz_stream_is_also_refused_cleanly() {
    run_campaign(0xD1B5_4A32_D192_ED03, 200);
}
