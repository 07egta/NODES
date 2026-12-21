//! STEP conversion-layer representation reference lookup, independent of B-rep construction.
use super::{Reader, p21};
use std::fmt::Write as _;
use std::hint::black_box;
use std::sync::Arc;
use std::time::Instant;

// Exact pre-change traversal from main b6e1480 (including the 1025-ID limit).
fn legacy_closure(reader: &Reader, roots: &[u64]) -> Vec<u64> {
    let mut seen = Vec::new();
    let mut stack = roots.to_vec();
    while let Some(r) = stack.pop() {
        if seen.contains(&r) || seen.len() > 1024 {
            continue;
        }
        seen.push(r);
        if let Some(l) = reader.rep_links.get(&r) {
            stack.extend(l.iter().copied());
        }
    }
    seen
}

fn reader(text: &str) -> Reader {
    let mut rd = Reader::new(Arc::new(p21::parse(text).unwrap()), 1);
    rd.index();
    rd
}

// Reproducible Part 21 fixture: sparse IDs, relationship records before their
// referenced representations, independent cyclic groups. No geometry/kernel work.
fn fixture(groups: u64, width: u64) -> (String, Vec<u64>) {
    assert!((1..=1030).contains(&width));
    let mut text = String::from("ISO-10303-21;DATA;\n");
    let mut roots = Vec::new();
    for group in 0..groups {
        let first = group * 100_000 + 1;
        roots.push(first);
        for i in 0..width {
            let a = first + 3 * i;
            let b = first + 3 * ((i + 1) % width);
            let rel = first + 50_000 + i;
            writeln!(text, "#{rel}=REPRESENTATION_RELATIONSHIP('','',#{a},#{b});").unwrap();
        }
        for i in 0..width {
            let id = first + 3 * i;
            writeln!(text, "#{id}=REPRESENTATION('',(),$);").unwrap();
        }
    }
    text.push_str("ENDSEC;END-ISO-10303-21;");
    (text, roots)
}

#[test]
fn forward_duplicate_missing_and_cyclic_references_preserve_order() {
    let rd = reader(
        "ISO-10303-21;DATA;
        #90=REPRESENTATION_RELATIONSHIP('','',#1,#2);
        #91=REPRESENTATION_RELATIONSHIP('','',#1,#3);
        #92=REPRESENTATION_RELATIONSHIP('','',#2,#3);
        #93=REPRESENTATION_RELATIONSHIP('','',#3,#99);
        #1=REPRESENTATION('',(),$);
        #2=REPRESENTATION('',(),$);
        #3=REPRESENTATION('',(),$);
        #90=REPRESENTATION_RELATIONSHIP('','',#1,#100);
        ENDSEC;END-ISO-10303-21;",
    );
    assert_eq!(rd.ex.duplicates, vec![90]);
    assert!(rd.ex.get(99).is_none());
    // Missing targets are retained in the closure, as before; actual entity
    // lookup remains fallible. Duplicate definitions retain the first record.
    assert_eq!(rd.rep_closure(&[1]), vec![1, 3, 99, 2]);
    for roots in [vec![], vec![1], vec![2, 1, 2], vec![99], vec![100, 1]] {
        assert_eq!(rd.rep_closure(&roots), legacy_closure(&rd, &roots));
    }
}

#[test]
fn large_part21_fixture_and_limit_match_main() {
    for width in [15, 16, 17, 1024, 1025, 1030] {
        let groups = if width == 1024 { 16 } else { 1 };
        let (text, roots) = fixture(groups, width);
        let rd = reader(&text);
        assert_eq!(rd.ex.entities.len(), (groups * width * 2) as usize);
        for root in roots {
            let actual = rd.rep_closure(&[root, root]);
            assert_eq!(actual, legacy_closure(&rd, &[root, root]));
            assert_eq!(actual.len(), width.min(1025) as usize);
        }
    }
}

#[test]
#[ignore = "manual release-mode comparison; no timing threshold in CI"]
fn compare_reference_lookup_on_large_step() {
    const ROUNDS: usize = 16;
    let (text, roots) = fixture(32, 1024);
    let rd = reader(&text);
    assert_eq!(rd.ex.entities.len(), 65_536);
    for &root in &roots {
        assert_eq!(rd.rep_closure(&[root]), legacy_closure(&rd, &[root]));
    }
    let run = |legacy: bool| {
        let start = Instant::now();
        for _ in 0..ROUNDS {
            for &root in &roots {
                let input = black_box([root]);
                let result = if legacy { legacy_closure(&rd, &input) } else { rd.rep_closure(&input) };
                black_box(result);
            }
        }
        start.elapsed()
    };
    // Alternate order to reduce warm-cache/order bias; report raw samples.
    for legacy_first in [true, false, true, false, true] {
        let (old, new) = if legacy_first {
            (run(true), run(false))
        } else {
            let new = run(false);
            (run(true), new)
        };
        println!("65536 entities, {ROUNDS} rounds: main={old:?}, indexed={new:?}");
    }
}
