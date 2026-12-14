//! Deterministic robustness fuzz for STEP import.
//!
//! Valid STEP fixtures already in the repository are mutated (truncation, bit flips,
//! broken / dangling / cyclic references, wrong arity, huge counts and knot vectors,
//! degenerate / extreme numbers, deep nesting, duplicated ids, unknown entities) and fed to
//! both the kernel's `step_import` and the NODES import path. Every case must finish with
//! `Ok` or `Err` — never a panic, a hang or an unbounded allocation.
//!
//! The default run is small and fast. For a long run set
//! `NODES_STEP_FUZZ_CASES=<cases per fixture>` (and optionally `NODES_STEP_FUZZ_SEED`).

use std::alloc::{GlobalAlloc, Layout, System};
use std::io::Write;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------------------------
// Allocation accounting
// ---------------------------------------------------------------------------------------------

/// Live heap bytes, the peak since the last reset, and the largest single request.
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static LARGEST: AtomicUsize = AtomicUsize::new(0);

/// A single request this large is never legitimate for a few-kilobyte file. It cannot be
/// turned into a panic inside the allocator, so it aborts with a clear message instead of
/// letting the machine swap.
const HARD_SINGLE_LIMIT: usize = 1 << 31;

/// Peak extra heap any one case may use.
const CASE_HEAP_BUDGET: usize = 256 << 20;

/// Wall time after which a case counts as hung.
const CASE_TIME_LIMIT: Duration = Duration::from_secs(20);

struct Counting;

impl Counting {
    fn grew(size: usize) {
        if size > HARD_SINGLE_LIMIT {
            let _ = std::io::stderr()
                .write_all(b"step_import_fuzz: single allocation over 2 GiB requested; aborting\n");
            std::process::abort();
        }
        LARGEST.fetch_max(size, Ordering::Relaxed);
        let live = LIVE.fetch_add(size, Ordering::Relaxed) + size;
        PEAK.fetch_max(live, Ordering::Relaxed);
    }
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        Self::grew(layout.size());
        // SAFETY: forwarded unchanged to the system allocator.
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        Self::grew(layout.size());
        // SAFETY: forwarded unchanged to the system allocator.
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        // SAFETY: `ptr` came from this allocator with this layout.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        Self::grew(new_size);
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        // SAFETY: forwarded unchanged to the system allocator.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

// ---------------------------------------------------------------------------------------------
// Deterministic random numbers
// ---------------------------------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }
    fn next(&mut self) -> u64 {
        // xorshift64*
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            0
        } else {
            (self.next() % n as u64) as usize
        }
    }
    fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        items.get(self.below(items.len()))
    }
}

// ---------------------------------------------------------------------------------------------
// A light view of a Part 21 text (enough to aim mutations; never needs to be exact)
// ---------------------------------------------------------------------------------------------

/// One `#id = ... ;` record: byte span of the whole record, its id, and the byte range of
/// its body (after the `=`, without the `;`).
#[derive(Clone)]
struct Record {
    span: (usize, usize),
    id: u64,
    body: (usize, usize),
}

#[derive(Default)]
struct View {
    records: Vec<Record>,
    /// `#n` references inside record bodies: (start of `#`, end of digits).
    refs: Vec<(usize, usize)>,
    /// Numeric tokens inside record bodies.
    numbers: Vec<(usize, usize)>,
    /// Entity type keywords inside record bodies.
    keywords: Vec<(usize, usize)>,
    /// `(` positions inside record bodies.
    opens: Vec<usize>,
}

fn view(s: &[u8]) -> View {
    let mut v = View::default();
    let Some(data) = find(s, b"DATA;") else {
        return v;
    };
    let mut i = data + 5;
    while i < s.len() {
        // Find the next record start.
        match s[i] {
            b'#' => {}
            b'E' if s[i..].starts_with(b"ENDSEC;") => break,
            _ => {
                i += 1;
                continue;
            }
        }
        let start = i;
        let mut j = i + 1;
        while j < s.len() && s[j].is_ascii_digit() {
            j += 1;
        }
        let id: u64 = std::str::from_utf8(&s[i + 1..j])
            .ok()
            .and_then(|t| t.parse().ok())
            .unwrap_or(0);
        while j < s.len() && s[j] != b'=' && s[j] != b';' {
            j += 1;
        }
        if j >= s.len() || s[j] != b'=' {
            i = j + 1;
            continue;
        }
        let body_start = j + 1;
        let mut k = body_start;
        let mut in_str = false;
        while k < s.len() {
            let c = s[k];
            if in_str {
                if c == b'\'' {
                    in_str = false;
                }
            } else if c == b'\'' {
                in_str = true;
            } else if c == b';' {
                break;
            } else if c == b'#' {
                let st = k;
                let mut e = k + 1;
                while e < s.len() && s[e].is_ascii_digit() {
                    e += 1;
                }
                if e > st + 1 {
                    v.refs.push((st, e));
                }
                k = e;
                continue;
            } else if c == b'(' {
                v.opens.push(k);
            } else if (c.is_ascii_digit() || c == b'-' || c == b'+')
                && !s[k - 1].is_ascii_alphanumeric()
                && s[k - 1] != b'_'
            {
                let st = k;
                let mut e = k + 1;
                while e < s.len()
                    && (s[e].is_ascii_digit() || matches!(s[e], b'.' | b'E' | b'e' | b'-' | b'+'))
                {
                    e += 1;
                }
                v.numbers.push((st, e));
                k = e;
                continue;
            } else if c.is_ascii_uppercase()
                && !s[k - 1].is_ascii_alphanumeric()
                && s[k - 1] != b'.'
            {
                let st = k;
                let mut e = k + 1;
                while e < s.len() && (s[e].is_ascii_alphanumeric() || s[e] == b'_') {
                    e += 1;
                }
                if s.get(e) == Some(&b'(') {
                    v.keywords.push((st, e));
                }
                k = e;
                continue;
            }
            k += 1;
        }
        let end = (k + 1).min(s.len());
        v.records.push(Record {
            span: (start, end),
            id,
            body: (body_start, k.min(s.len())),
        });
        i = end;
    }
    v
}

fn find(s: &[u8], pat: &[u8]) -> Option<usize> {
    s.windows(pat.len()).position(|w| w == pat)
}

fn splice(s: &[u8], (a, b): (usize, usize), with: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() + with.len());
    out.extend_from_slice(&s[..a]);
    out.extend_from_slice(with);
    out.extend_from_slice(&s[b..]);
    out
}

// ---------------------------------------------------------------------------------------------
// Mutations
// ---------------------------------------------------------------------------------------------

const NUMBERS: &[&str] = &[
    "0",
    "0.",
    "-0.",
    "1",
    "-1",
    "2",
    "3",
    "1.E308",
    "-1.E308",
    "1.7976931348623157E308",
    "1.E-308",
    "4.9E-324",
    "1.E-300",
    "1.E300",
    "1.E15",
    "-1.E15",
    "2147483647",
    "-2147483648",
    "4294967296",
    "9223372036854775807",
    "-9223372036854775808",
    "1000000",
    "1000000000",
    "100000",
    "65536",
    "1.E30",
    "1.E-30",
    "0.5",
    "1.E999",
    "99999999999999999999999",
];

const REFS: &[&str] = &[
    "#0",
    "#1",
    "#999999999",
    "#4294967295",
    "#18446744073709551615",
    "#99999999999999999999",
];

const KEYWORDS: &[&str] = &[
    "UNKNOWN_ENTITY",
    "CARTESIAN_POINT",
    "DIRECTION",
    "VECTOR",
    "LINE",
    "CIRCLE",
    "ELLIPSE",
    "PLANE",
    "CYLINDRICAL_SURFACE",
    "CONICAL_SURFACE",
    "SPHERICAL_SURFACE",
    "TOROIDAL_SURFACE",
    "B_SPLINE_CURVE_WITH_KNOTS",
    "B_SPLINE_SURFACE_WITH_KNOTS",
    "AXIS2_PLACEMENT_3D",
    "EDGE_CURVE",
    "ORIENTED_EDGE",
    "EDGE_LOOP",
    "FACE_BOUND",
    "FACE_OUTER_BOUND",
    "ADVANCED_FACE",
    "CLOSED_SHELL",
    "OPEN_SHELL",
    "MANIFOLD_SOLID_BREP",
    "BREP_WITH_VOIDS",
    "SHELL_BASED_SURFACE_MODEL",
    "VERTEX_POINT",
    "POLY_LOOP",
    "FACETED_BREP",
    "SURFACE_OF_REVOLUTION",
    "SURFACE_OF_LINEAR_EXTRUSION",
    "TRIMMED_CURVE",
    "PCURVE",
    "SEAM_CURVE",
    "SURFACE_CURVE",
    "PRODUCT_DEFINITION",
    "NEXT_ASSEMBLY_USAGE_OCCURRENCE",
    "SHAPE_REPRESENTATION",
    "ADVANCED_BREP_SHAPE_REPRESENTATION",
    "ITEM_DEFINED_TRANSFORMATION",
    "REPRESENTATION_RELATIONSHIP",
    "MAPPED_ITEM",
    "REPRESENTATION_MAP",
    "LENGTH_UNIT",
    "CONVERSION_BASED_UNIT",
    "OFFSET_SURFACE",
    "RATIONAL_B_SPLINE_SURFACE",
];

#[derive(Clone, Copy, Debug)]
enum Kind {
    Truncate,
    BitFlip,
    DanglingRef,
    SelfRef,
    CrossRef,
    Cycle,
    DropParam,
    ExtraParams,
    EmptyParams,
    Number,
    HugeInteger,
    LongList,
    DeepNesting,
    DuplicateId,
    Rename,
    SwapNames,
    DeleteRecord,
    GarbageBytes,
}

const KINDS: &[Kind] = &[
    Kind::Truncate,
    Kind::BitFlip,
    Kind::DanglingRef,
    Kind::SelfRef,
    Kind::CrossRef,
    Kind::Cycle,
    Kind::DropParam,
    Kind::ExtraParams,
    Kind::EmptyParams,
    Kind::Number,
    Kind::HugeInteger,
    Kind::LongList,
    Kind::DeepNesting,
    Kind::DuplicateId,
    Kind::Rename,
    Kind::SwapNames,
    Kind::DeleteRecord,
    Kind::GarbageBytes,
];

/// Positions of the top-level commas of the record body starting at `open` (a `(`), and the
/// matching `)`.
fn top_commas(s: &[u8], open: usize) -> (Vec<usize>, Option<usize>) {
    let mut depth = 0usize;
    let mut commas = Vec::new();
    let mut in_str = false;
    for (k, &c) in s.iter().enumerate().skip(open) {
        if in_str {
            in_str = c != b'\'';
            continue;
        }
        match c {
            b'\'' => in_str = true,
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return (commas, Some(k));
                }
            }
            b',' if depth == 1 => commas.push(k),
            b';' => break,
            _ => {}
        }
    }
    (commas, None)
}

fn mutate(s: &[u8], v: &View, kind: Kind, r: &mut Rng) -> Vec<u8> {
    let rec = r.pick(&v.records).cloned();
    match kind {
        Kind::Truncate => s[..r.below(s.len() + 1)].to_vec(),
        Kind::BitFlip => {
            let mut out = s.to_vec();
            for _ in 0..1 + r.below(8) {
                let i = r.below(out.len());
                out[i] ^= 1 << r.below(8);
            }
            out
        }
        Kind::DanglingRef => match r.pick(&v.refs) {
            Some(&span) => splice(s, span, r.pick(REFS).unwrap().as_bytes()),
            None => s.to_vec(),
        },
        Kind::SelfRef => {
            // Point a reference inside a record back at the record itself.
            let Some(rec) = rec else { return s.to_vec() };
            let inside: Vec<_> = v
                .refs
                .iter()
                .filter(|(a, _)| *a >= rec.body.0 && *a < rec.body.1)
                .copied()
                .collect();
            match r.pick(&inside) {
                Some(&span) => splice(s, span, format!("#{}", rec.id).as_bytes()),
                None => s.to_vec(),
            }
        }
        Kind::CrossRef => match (r.pick(&v.refs), r.pick(&v.records)) {
            (Some(&span), Some(target)) => splice(s, span, format!("#{}", target.id).as_bytes()),
            _ => s.to_vec(),
        },
        Kind::Cycle => {
            // Make record B refer to A where A (transitively) refers to B: pick a reference
            // A -> B and point B's first reference back to A.
            let Some(&(ra, rb)) = r.pick(&v.refs) else {
                return s.to_vec();
            };
            let target: u64 = std::str::from_utf8(&s[ra + 1..rb])
                .ok()
                .and_then(|t| t.parse().ok())
                .unwrap_or(0);
            let Some(owner) = v.records.iter().find(|x| x.body.0 <= ra && ra < x.body.1) else {
                return s.to_vec();
            };
            let Some(b) = v.records.iter().find(|x| x.id == target) else {
                return s.to_vec();
            };
            match v.refs.iter().find(|(a, _)| *a >= b.body.0 && *a < b.body.1) {
                Some(&span) => splice(s, span, format!("#{}", owner.id).as_bytes()),
                None => s.to_vec(),
            }
        }
        Kind::DropParam | Kind::ExtraParams | Kind::EmptyParams => {
            let Some(rec) = rec else { return s.to_vec() };
            let Some(open) = s[rec.body.0..rec.body.1]
                .iter()
                .position(|&c| c == b'(')
                .map(|p| p + rec.body.0)
            else {
                return s.to_vec();
            };
            let (commas, close) = top_commas(s, open);
            let Some(close) = close else {
                return s.to_vec();
            };
            match kind {
                Kind::EmptyParams => splice(s, (open + 1, close), b""),
                Kind::ExtraParams => {
                    let extra = [
                        ",$", ",*", ",#1", ",()", ",(1.,2.)", ",.T.", ",'x'", ",1.E308",
                    ];
                    let mut add = Vec::new();
                    for _ in 0..1 + r.below(3) {
                        add.extend_from_slice(r.pick(&extra).unwrap().as_bytes());
                    }
                    splice(s, (close, close), &add)
                }
                _ => {
                    if commas.is_empty() {
                        splice(s, (open + 1, close), b"")
                    } else {
                        let i = r.below(commas.len());
                        let end = commas.get(i + 1).copied().unwrap_or(close);
                        splice(s, (commas[i], end), b"")
                    }
                }
            }
        }
        Kind::Number => match r.pick(&v.numbers) {
            Some(&span) => splice(s, span, r.pick(NUMBERS).unwrap().as_bytes()),
            None => s.to_vec(),
        },
        Kind::HugeInteger => {
            // Integers in B-spline records are degrees and knot multiplicities: make one huge.
            let ints: Vec<_> = v
                .numbers
                .iter()
                .filter(|(a, b)| s[*a..*b].iter().all(u8::is_ascii_digit))
                .copied()
                .collect();
            let huge = [
                "1000000",
                "1000000000",
                "2147483647",
                "65535",
                "100000",
                "4096",
                "0",
                "-1",
            ];
            match r.pick(&ints) {
                Some(&span) => splice(s, span, r.pick(&huge).unwrap().as_bytes()),
                None => s.to_vec(),
            }
        }
        Kind::LongList => {
            // Repeat the first element of a list many times.
            let Some(&open) = r.pick(&v.opens) else {
                return s.to_vec();
            };
            let (commas, close) = top_commas(s, open);
            let Some(close) = close else {
                return s.to_vec();
            };
            let first_end = commas.first().copied().unwrap_or(close);
            let item = &s[open + 1..first_end];
            if item.is_empty() {
                return s.to_vec();
            }
            // Bounded so a long item (say, one already nested 100 000 deep) is not copied into
            // gigabytes of text by the harness itself.
            let n = [10usize, 1000, 20_000][r.below(3)]
                .min((4 << 20) / (item.len() + 1))
                .max(2);
            let mut add = Vec::with_capacity((item.len() + 1) * n);
            for _ in 0..n {
                add.push(b',');
                add.extend_from_slice(item);
            }
            splice(s, (first_end, first_end), &add)
        }
        Kind::DeepNesting => {
            let Some(&open) = r.pick(&v.opens) else {
                return s.to_vec();
            };
            let depth = [32usize, 63, 64, 65, 200, 100_000][r.below(6)];
            let typed = r.below(2) == 0;
            let mut add = Vec::new();
            for _ in 0..depth {
                add.extend_from_slice(if typed { b"LENGTH_MEASURE(" } else { b"(" });
            }
            add.extend_from_slice(b"1.");
            add.extend(std::iter::repeat_n(b')', depth));
            add.push(b',');
            splice(s, (open + 1, open + 1), &add)
        }
        Kind::DuplicateId => {
            // Copy one record's body under another record's id (before or after it).
            let (Some(a), Some(b)) = (rec, r.pick(&v.records)) else {
                return s.to_vec();
            };
            let line = format!(
                "#{}={};\n",
                b.id,
                String::from_utf8_lossy(&s[a.body.0..a.body.1])
            );
            let at = if r.below(2) == 0 { b.span.0 } else { b.span.1 };
            splice(s, (at, at), line.as_bytes())
        }
        Kind::Rename => match r.pick(&v.keywords) {
            Some(&span) => splice(s, span, r.pick(KEYWORDS).unwrap().as_bytes()),
            None => s.to_vec(),
        },
        Kind::SwapNames => {
            let (Some(&a), Some(&b)) = (r.pick(&v.keywords), r.pick(&v.keywords)) else {
                return s.to_vec();
            };
            let (a, b) = if a.0 <= b.0 { (a, b) } else { (b, a) };
            if a.1 > b.0 {
                return s.to_vec();
            }
            let mut out = Vec::with_capacity(s.len() + 64);
            out.extend_from_slice(&s[..a.0]);
            out.extend_from_slice(&s[b.0..b.1]);
            out.extend_from_slice(&s[a.1..b.0]);
            out.extend_from_slice(&s[a.0..a.1]);
            out.extend_from_slice(&s[b.1..]);
            out
        }
        Kind::DeleteRecord => match rec {
            Some(rec) => splice(s, rec.span, b""),
            None => s.to_vec(),
        },
        Kind::GarbageBytes => {
            let garbage: &[&[u8]] = &[
                b"\0", b"'", b"(", b")", b";", b"/*", b"*/", b"#", b"=", b"\xff", b"ENDSEC;",
            ];
            let i = r.below(s.len() + 1);
            splice(s, (i, i), r.pick(garbage).unwrap())
        }
    }
}

/// Hand-written inputs that no mutation of a fixture is likely to hit.
fn fixed_cases() -> Vec<(String, Vec<u8>)> {
    let head = "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('','',(''),(''),'','','');\nFILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\nENDSEC;\nDATA;\n";
    let tail = "ENDSEC;\nEND-ISO-10303-21;\n";
    let body = |b: &str| format!("{head}{b}{tail}").into_bytes();
    let deep = |n: usize| {
        body(&format!(
            "#1=CARTESIAN_POINT('',{}1.{});\n",
            "(".repeat(n),
            ")".repeat(n)
        ))
    };
    // One B-spline control point of a cylinder moved far out: a 27 m sliver face whose
    // 20 000-node outline took over half a minute to triangulate.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/step-conformance");
    let cylinder = std::fs::read_to_string(root.join("cylinder_nurbs.step")).expect("fixture");
    let far = "#32=CARTESIAN_POINT('',(10.000000000000002,10.0,30.0));";
    assert!(cylinder.contains(far), "cylinder_nurbs.step changed");
    let far = cylinder.replace(far, "#32=CARTESIAN_POINT('',(65536,10.0,30.0));");
    vec![
        ("far control point".into(), far.into_bytes()),
        ("empty".into(), Vec::new()),
        ("magic only".into(), b"ISO-10303-21;".to_vec()),
        ("header only".into(), head.as_bytes().to_vec()),
        ("empty data".into(), body("")),
        ("deep list".into(), deep(100_000)),
        (
            "self placement".into(),
            body("#1=AXIS2_PLACEMENT_3D('',#1,#1,#1);\n#2=PLANE('',#1);\n"),
        ),
        (
            "cyclic solids".into(),
            body(
                "#1=MANIFOLD_SOLID_BREP('',#2);\n#2=CLOSED_SHELL('',(#3));\n#3=ADVANCED_FACE('',(#3),#2,.T.);\n",
            ),
        ),
        (
            "huge bspline".into(),
            body(
                "#1=CARTESIAN_POINT('',(0.,0.,0.));\n#2=CARTESIAN_POINT('',(1.,0.,0.));\n\
                 #3=B_SPLINE_CURVE_WITH_KNOTS('',2147483647,(#1,#2),.UNSPECIFIED.,.F.,.F.,(2147483647,2147483647),(0.,1.),.UNSPECIFIED.);\n",
            ),
        ),
    ]
}

// ---------------------------------------------------------------------------------------------
// Running cases
// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
enum Outcome {
    Finished,
    Panicked(String),
}

fn panic_text(p: Box<dyn std::any::Any + Send>) -> String {
    p.downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| p.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "<non-string panic>".into())
}

/// Run `text` through the kernel and the NODES import path on a worker thread.
/// Outcome, wall time, peak extra heap and largest single allocation of one case.
fn run_case(text: String) -> Option<(Outcome, Duration, usize, usize)> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("step-fuzz-case".into())
        .spawn(move || {
            let base = LIVE.load(Ordering::Relaxed);
            PEAK.store(base, Ordering::Relaxed);
            LARGEST.store(0, Ordering::Relaxed);
            let t = Instant::now();
            let kernel = catch_unwind(AssertUnwindSafe(|| {
                let _ = solidcraft_kernel::step_import(&text);
            }));
            let app = catch_unwind(AssertUnwindSafe(|| {
                let stop = || false;
                let _ = nodes::kernel_bridge::step_import(&text, &stop);
            }));
            let outcome = match (kernel, app) {
                (Err(p), _) => Outcome::Panicked(format!("kernel step_import: {}", panic_text(p))),
                (_, Err(p)) => {
                    Outcome::Panicked(format!("kernel_bridge::step_import: {}", panic_text(p)))
                }
                _ => Outcome::Finished,
            };
            let heap = PEAK.load(Ordering::Relaxed).saturating_sub(base);
            let largest = LARGEST.load(Ordering::Relaxed);
            let _ = tx.send((outcome, t.elapsed(), heap, largest));
        })
        .expect("spawn fuzz case");
    rx.recv_timeout(CASE_TIME_LIMIT).ok()
}

fn fixtures() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut out = Vec::new();
    for dir in ["fixtures/step", "step-conformance", "fixtures"] {
        let Ok(entries) = std::fs::read_dir(root.join(dir)) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let ext = p
                .extension()
                .and_then(|x| x.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let small = e.metadata().is_ok_and(|m| m.len() <= 10_000);
            if matches!(ext.as_str(), "step" | "stp") && small {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

fn env_u64(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|v| v.trim().parse().ok())
}

#[test]
fn malformed_step_never_panics_hangs_or_explodes() {
    let paths = fixtures();
    assert!(
        paths.len() >= 10,
        "expected the repository STEP fixtures, found {paths:?}"
    );
    let per_fixture = env_u64("NODES_STEP_FUZZ_CASES").unwrap_or(2) as usize;
    let seed = env_u64("NODES_STEP_FUZZ_SEED").unwrap_or(0x5EED_57E9);

    // Cases are made one at a time, so a long run holds one mutated text at a time.
    let mut cases: Vec<(String, Vec<u8>)> = fixed_cases();
    let mut generated = Vec::new();
    for (f, path) in paths.iter().enumerate() {
        let src = std::fs::read(path).expect("read fixture");
        let v = view(&src);
        assert!(
            !v.records.is_empty(),
            "no records found in {}",
            path.display()
        );
        generated.push((f, src, v));
    }
    let only = std::env::var("NODES_STEP_FUZZ_ONLY").ok();
    let dump = std::env::var("NODES_STEP_FUZZ_DUMP").ok();
    let verbose = std::env::var_os("NODES_STEP_FUZZ_VERBOSE").is_some();
    let mut fixture_cases = generated.iter().flat_map(|(f, src, v)| {
        let name = paths[*f].file_name().unwrap().to_string_lossy().to_string();
        KINDS.iter().enumerate().flat_map(move |(k, &kind)| {
            let name = name.clone();
            (0..per_fixture).map(move |n| {
                let mut r = Rng::new(seed ^ ((*f as u64) << 40) ^ ((k as u64) << 24) ^ n as u64);
                let mut text = mutate(src, v, kind, &mut r);
                // Every other case stacks a second, random mutation on top (unless the first
                // already made a large text: the second would only multiply it).
                if n % 2 == 1 && text.len() < 1 << 20 {
                    let second = *r.pick(KINDS).unwrap();
                    text = mutate(&text, &view(&text), second, &mut r);
                }
                (format!("{name} {kind:?} #{n}"), text)
            })
        })
    });

    let started = Instant::now();
    let mut failures = Vec::new();
    let (mut count, mut slowest, mut slowest_name) = (0usize, Duration::ZERO, String::new());
    let (mut heaviest, mut largest) = (0usize, 0usize);
    loop {
        let Some((name, bytes)) = cases.pop().or_else(|| fixture_cases.next()) else {
            break;
        };
        // Reproduction aids: run only cases whose name contains a filter, and write them out.
        if only.as_ref().is_some_and(|o| !name.contains(o.as_str())) {
            continue;
        }
        if let Some(dir) = &dump {
            std::fs::write(Path::new(dir).join(format!("case{count}.step")), &bytes)
                .expect("dump case");
        }
        count += 1;
        let text = String::from_utf8_lossy(&bytes).into_owned();
        drop(bytes);
        match run_case(text) {
            None => {
                failures.push(format!(
                    "{name}: no result within {CASE_TIME_LIMIT:?} (hang)"
                ));
                // The stuck thread cannot be stopped; later timings would be meaningless.
                break;
            }
            Some((outcome, took, heap, single)) => {
                if verbose {
                    eprintln!("{name}: {took:.1?}, {} KiB", heap >> 10);
                }
                if let Outcome::Panicked(msg) = outcome {
                    failures.push(format!("{name}: panic: {msg}"));
                }
                if heap > CASE_HEAP_BUDGET {
                    failures.push(format!("{name}: peak heap {} MiB over budget", heap >> 20));
                }
                if took > slowest {
                    (slowest, slowest_name) = (took, name.clone());
                }
                heaviest = heaviest.max(heap);
                largest = largest.max(single);
            }
        }
    }
    eprintln!(
        "step fuzz: {count} cases from {} fixtures in {:.1?}; slowest {:.1?} ({slowest_name}); peak heap {} KiB; largest single allocation {} KiB",
        paths.len(),
        started.elapsed(),
        slowest,
        heaviest >> 10,
        largest >> 10,
    );
    assert!(
        failures.is_empty(),
        "{} STEP fuzz failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
