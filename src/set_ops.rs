//! Exact, stable membership for the existing Sets nodes.
//! SPDX-License-Identifier: MIT OR Apache-2.0
use crate::engine::cancelled;
use crate::model::{NodeKind as K, Value};
use std::collections::HashMap;
use std::collections::hash_map::{DefaultHasher, Entry};
use std::hash::{Hash, Hasher};
use std::mem::{Discriminant, discriminant};

// Structural equality can traverse large payloads. Bound the fallback work
// independently of the fast scalar index, even for adversarial fingerprints.
const MAX_GEOMETRY_COMPARE_WEIGHT: usize = 16_000_000;
const NONE: usize = usize::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum ScalarKey {
    Number(u64),
    Point([u64; 3]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ShapeKey {
    variant: Discriminant<Value>,
    fingerprint: u64,
}

enum Key {
    Scalar(ScalarKey),
    Shape(ShapeKey),
    // Legacy Member Index uses PartialEq: a NaN never matches a scalar.
    Unmatchable,
}

fn bits(x: f64) -> u64 {
    if x == 0.0 { 0 } else { x.to_bits() }
}

fn hash_points(
    points: &[[f64; 3]],
    hasher: &mut DefaultHasher,
    strict: bool,
    stop: &dyn Fn() -> bool,
) -> Result<(), String> {
    points.len().hash(hasher);
    for (i, p) in points.iter().enumerate() {
        if i % 1024 == 0 {
            cancelled(stop)?;
        }
        if strict && p.iter().any(|x| !x.is_finite()) {
            return Err("集合の形状に有限でない座標があります。".into());
        }
        p.map(bits).hash(hasher);
    }
    Ok(())
}

fn key(v: &Value, strict: bool, stop: &dyn Fn() -> bool) -> Result<Key, String> {
    let scalar = match v {
        Value::Number(x) => {
            if strict && !x.is_finite() {
                return Err("集合では有限値のみ比較できます。".into());
            }
            if x.is_nan() {
                return Ok(Key::Unmatchable);
            }
            Some(ScalarKey::Number(bits(*x)))
        }
        Value::Point(p) => {
            if strict && p.iter().any(|x| !x.is_finite()) {
                return Err("集合では有限な座標のみ比較できます。".into());
            }
            if p.iter().any(|x| x.is_nan()) {
                return Ok(Key::Unmatchable);
            }
            Some(ScalarKey::Point(p.map(bits)))
        }
        _ => None,
    };
    if let Some(k) = scalar {
        return Ok(Key::Scalar(k));
    }

    // Fingerprints only select candidates: a match ALWAYS requires full
    // structural Value equality, including the exact geometry of a curve.
    // Never infer geometric equivalence from a preview, hash or Arc address.
    let mut hasher = DefaultHasher::new();
    match v {
        Value::Curve(c) => {
            c.closed.hash(&mut hasher);
            c.geometry.is_some().hash(&mut hasher);
            hash_points(&c.points, &mut hasher, strict, stop)?;
        }
        Value::Mesh(m) => {
            hash_points(&m.vertices, &mut hasher, strict, stop)?;
            m.triangles.len().hash(&mut hasher);
            for (i, triangle) in m.triangles.iter().enumerate() {
                if i % 1024 == 0 {
                    cancelled(stop)?;
                }
                triangle.hash(&mut hasher);
            }
        }
        // Other runtime shapes have no public structural hash contract.
        // Fall back to the type bucket and bounded structural comparisons.
        _ => {}
    }
    Ok(Key::Shape(ShapeKey {
        variant: discriminant(v),
        fingerprint: hasher.finish(),
    }))
}

type Candidate<'a> = (&'a Value, usize);

struct Index<'a> {
    scalars: HashMap<ScalarKey, usize>,
    shapes: HashMap<ShapeKey, Vec<Candidate<'a>>>,
    compare_left: usize,
    strict: bool,
}

fn find_candidate(
    candidates: &[Candidate<'_>],
    value: &Value,
    remaining: &mut usize,
    stop: &dyn Fn() -> bool,
) -> Result<Option<usize>, String> {
    let weight = value.weight().max(1);
    for (i, (candidate, _)) in candidates.iter().enumerate() {
        cancelled(stop)?;
        let cost = weight.max(candidate.weight().max(1));
        *remaining = remaining
            .checked_sub(cost)
            .ok_or("集合の形状比較の計算量が上限を超えました。")?;
        if *candidate == value {
            return Ok(Some(i));
        }
    }
    Ok(None)
}

impl<'a> Index<'a> {
    fn new(strict: bool) -> Self {
        Self {
            scalars: HashMap::new(),
            shapes: HashMap::new(),
            compare_left: MAX_GEOMETRY_COMPARE_WEIGHT,
            strict,
        }
    }

    fn build(values: &'a [Value], strict: bool, stop: &dyn Fn() -> bool) -> Result<Self, String> {
        let mut index = Self::new(strict);
        for (i, v) in values.iter().enumerate() {
            index.insert(v, i, false, stop)?;
        }
        Ok(index)
    }

    // Return the previous matching index; replace only for the reverse scan
    // building Member Index's ascending linked occurrence chains.
    fn insert(
        &mut self,
        value: &'a Value,
        position: usize,
        replace: bool,
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<usize>, String> {
        cancelled(stop)?;
        match key(value, self.strict, stop)? {
            Key::Scalar(k) => match self.scalars.entry(k) {
                Entry::Occupied(mut e) => {
                    let previous = *e.get();
                    if replace {
                        e.insert(position);
                    }
                    Ok(Some(previous))
                }
                Entry::Vacant(e) => {
                    e.insert(position);
                    Ok(None)
                }
            },
            Key::Shape(k) => {
                let candidates = self.shapes.entry(k).or_default();
                if let Some(i) = find_candidate(candidates, value, &mut self.compare_left, stop)? {
                    let previous = candidates[i].1;
                    if replace {
                        candidates[i] = (value, position);
                    }
                    Ok(Some(previous))
                } else {
                    candidates.push((value, position));
                    Ok(None)
                }
            }
            Key::Unmatchable => Ok(None),
        }
    }

    fn get(&mut self, value: &Value, stop: &dyn Fn() -> bool) -> Result<Option<usize>, String> {
        cancelled(stop)?;
        match key(value, self.strict, stop)? {
            Key::Scalar(k) => Ok(self.scalars.get(&k).copied()),
            Key::Shape(k) => {
                if let Some(candidates) = self.shapes.get(&k) {
                    let found = find_candidate(candidates, value, &mut self.compare_left, stop)?;
                    Ok(found.map(|i| candidates[i].1))
                } else {
                    Ok(None)
                }
            }
            Key::Unmatchable => Ok(None),
        }
    }
}

fn push(out: &mut Vec<Value>, value: Value, limit: usize) -> Result<(), String> {
    if out.len() >= limit {
        return Err("集合の結果が要素数の上限を超えました。".into());
    }
    out.push(value);
    Ok(())
}

fn flag(value: bool) -> Value {
    Value::Number(if value { 1.0 } else { 0.0 })
}

// The graph supplies its existing MAX_ITEMS limit; larger values are used
// only by the internal benchmark. Never expose hash-table iteration order.
pub(crate) fn run(
    kind: K,
    a: &[Value],
    b: &[Value],
    limit: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    let mut out = Vec::new();
    match kind {
        K::CreateSet | K::SetUnion | K::DuplicateDetection => {
            let mut seen = Index::new(true);
            let tail = if kind == K::SetUnion { b } else { &[] };
            for (i, v) in a.iter().chain(tail).enumerate() {
                let fresh = seen.insert(v, i, false, stop)?.is_none();
                if kind == K::DuplicateDetection {
                    push(&mut out, flag(!fresh), limit)?;
                } else if fresh {
                    push(&mut out, v.clone(), limit)?;
                }
            }
        }
        K::SetContains | K::SetIsSubset => {
            let mut in_a = Index::build(a, true, stop)?;
            for v in b {
                let present = in_a.get(v, stop)?.is_some();
                if kind == K::SetContains {
                    push(&mut out, flag(present), limit)?;
                } else if !present {
                    push(&mut out, flag(false), limit)?;
                    return Ok(out);
                }
            }
            if kind == K::SetIsSubset {
                push(&mut out, flag(true), limit)?;
            }
        }
        K::SetIntersection | K::SetDifference => {
            let mut in_b = Index::build(b, true, stop)?;
            let mut seen = Index::new(true);
            for (i, v) in a.iter().enumerate() {
                let present = in_b.get(v, stop)?.is_some();
                if present == (kind == K::SetIntersection)
                    && seen.insert(v, i, false, stop)?.is_none()
                {
                    push(&mut out, v.clone(), limit)?;
                }
            }
        }
        K::SetSymmetricDifference => {
            let mut in_a = Index::build(a, true, stop)?;
            let mut in_b = Index::build(b, true, stop)?;
            // First index is also the deduplication marker. No third set.
            for (i, v) in a.iter().enumerate() {
                if in_a.get(v, stop)? == Some(i) && in_b.get(v, stop)?.is_none() {
                    push(&mut out, v.clone(), limit)?;
                }
            }
            for (i, v) in b.iter().enumerate() {
                if in_b.get(v, stop)? == Some(i) && in_a.get(v, stop)?.is_none() {
                    push(&mut out, v.clone(), limit)?;
                }
            }
        }
        _ => return Err("集合演算ノードではありません。".into()),
    }
    Ok(out)
}

pub(crate) fn member_indices(
    list: &[Value],
    members: &[Value],
    limit: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    let mut out = Vec::new();
    if list.is_empty() || members.is_empty() {
        return Ok(out);
    }
    let mut index = Index::new(false);
    // Unlike a Vec per distinct member, this uses one contiguous link array.
    // Reverse insertion leaves the earliest index at the head of each chain.
    let mut next = vec![NONE; list.len()];
    for (i, value) in list.iter().enumerate().rev() {
        next[i] = index.insert(value, i, true, stop)?.unwrap_or(NONE);
    }
    for member in members {
        let mut at = index.get(member, stop)?.unwrap_or(NONE);
        while at != NONE {
            cancelled(stop)?;
            push(&mut out, Value::Number(at as f64), limit)?;
            at = next[at];
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Curve, Mesh};
    use std::cell::Cell;
    use std::collections::BTreeSet;
    use std::sync::Arc;
    use std::time::Instant;

    fn nums(xs: &[f64]) -> Vec<Value> {
        xs.iter().copied().map(Value::Number).collect()
    }

    fn op(kind: K, a: &[Value], b: &[Value]) -> Vec<Value> {
        run(kind, a, b, 100, &|| false).unwrap()
    }

    #[test]
    fn stable_set_algebra_and_empty_inputs() {
        let a = nums(&[3., 1., 3., 2.]);
        let b = nums(&[2., 4., 4., 1., 5.]);
        assert_eq!(op(K::CreateSet, &a, &[]), nums(&[3., 1., 2.]));
        assert_eq!(op(K::SetUnion, &a, &b), nums(&[3., 1., 2., 4., 5.]));
        assert_eq!(op(K::SetIntersection, &a, &b), nums(&[1., 2.]));
        assert_eq!(op(K::SetDifference, &a, &b), nums(&[3.]));
        assert_eq!(op(K::SetSymmetricDifference, &a, &b), nums(&[3., 4., 5.]));
        assert_eq!(op(K::SetContains, &a, &b), nums(&[1., 0., 0., 1., 0.]));
        assert_eq!(op(K::DuplicateDetection, &a, &[]), nums(&[0., 0., 1., 0.]));
        assert_eq!(op(K::SetIsSubset, &a, &[]), nums(&[1.]));
        assert_eq!(op(K::SetIsSubset, &a, &b), nums(&[0.]));
        assert_eq!(op(K::SetUnion, &[], &b), nums(&[2., 4., 1., 5.]));
        assert!(op(K::SetIntersection, &[], &b).is_empty());
        assert_eq!(op(K::SetDifference, &a, &[]), nums(&[3., 1., 2.]));
        assert_eq!(op(K::SetSymmetricDifference, &[], &a), nums(&[3., 1., 2.]));
        assert_eq!(op(K::SetContains, &[], &b), nums(&[0.; 5]));
    }

    #[test]
    fn signed_zero_type_and_nearby_floats() {
        let a = [
            Value::Number(-0.0),
            Value::Number(0.0),
            Value::Point([0.0; 3]),
            Value::Point([-0.0; 3]),
            Value::Number(f64::from_bits(1)),
            Value::Number(1.0),
            Value::Number(1.0 + f64::EPSILON),
        ];
        let result = op(K::CreateSet, &a, &[]);
        assert_eq!(result.len(), 5);
        assert_eq!(result[0].number().unwrap().to_bits(), (-0.0_f64).to_bits());
        assert_eq!(result[1], Value::Point([0.; 3]));
        assert_eq!(
            op(K::DuplicateDetection, &a, &[]),
            nums(&[0., 1., 0., 1., 0., 0., 0.])
        );
        for invalid in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(run(K::CreateSet, &nums(&[invalid]), &[], 10, &|| false).is_err());
        }
        assert!(
            run(
                K::CreateSet,
                &[Value::Point([0., f64::NAN, 0.])],
                &[],
                10,
                &|| false
            )
            .is_err()
        );
    }

    #[test]
    fn structural_geometry_not_pointer_or_geometric_equivalence() {
        let mesh = Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            triangles: vec![[0, 1, 2]],
        };
        let a = Value::Mesh(Arc::new(mesh.clone()));
        let b = Value::Mesh(Arc::new(mesh.clone()));
        let mut flipped = mesh;
        flipped.triangles[0] = [0, 2, 1];
        let c = Value::Mesh(Arc::new(flipped));
        let curve = Curve {
            points: vec![[0.; 3], [1., 0., 0.]],
            closed: false,
            geometry: None,
        };
        let d = Value::Curve(Arc::new(curve.clone()));
        let e = Value::Curve(Arc::new(curve));
        let all = [a.clone(), b.clone(), c.clone(), d.clone(), e.clone()];
        assert_eq!(
            op(K::CreateSet, &all, &[]),
            vec![a.clone(), c.clone(), d.clone()]
        );
        assert_eq!(op(K::SetIntersection, &all, &[b.clone(), e]), vec![a, d]);
        assert_eq!(
            member_indices(&all, &[b, c], 10, &|| false).unwrap(),
            nums(&[0., 1., 2.])
        );
    }

    #[test]
    fn member_occurrences_query_order_and_budgets() {
        let list = nums(&[7., 9., 7., 3., 9.]);
        let queries = nums(&[9., 7., 9., 0.]);
        assert_eq!(
            member_indices(&list, &queries, 20, &|| false).unwrap(),
            nums(&[1., 4., 0., 2., 1., 4.])
        );
        assert!(member_indices(&list, &queries, 5, &|| false).is_err());
        assert!(member_indices(&list, &[], 0, &|| false).unwrap().is_empty());
        assert_eq!(
            member_indices(
                &nums(&[f64::NAN, f64::INFINITY, -0.0]),
                &nums(&[f64::NAN, 0.0, f64::INFINITY]),
                10,
                &|| false
            )
            .unwrap(),
            nums(&[2., 1.])
        );
        assert!(run(K::SetUnion, &list, &queries, 2, &|| false).is_err());
        let calls = Cell::new(0);
        let stop = || {
            calls.set(calls.get() + 1);
            calls.get() > 3
        };
        assert!(run(K::SetUnion, &list, &queries, 20, &stop).is_err());
        assert!(member_indices(&list, &queries, 20, &|| true).is_err());
    }

    #[test]
    fn many_queries_without_quadratic_guard() {
        let list: Vec<_> = (0..16_000).map(|i| Value::Number(i as f64)).collect();
        let queries = list.iter().rev().cloned().collect::<Vec<_>>();
        let result = member_indices(&list, &queries, 16_000, &|| false).unwrap();
        assert_eq!(result, queries);
    }

    fn million_inputs() -> (Vec<Value>, Vec<Value>) {
        let a = (0..1_000_000).map(|i| Value::Number(i as f64)).collect();
        let b = (500_000..1_500_000)
            .map(|i| Value::Number(i as f64))
            .collect();
        (a, b)
    }

    fn report(label: &str, start: Instant, result: &[Value]) {
        let elapsed = start.elapsed();
        assert_eq!(result.len(), 1_500_000);
        assert!(
            result
                .iter()
                .enumerate()
                .all(|(i, v)| *v == Value::Number(i as f64)),
            "union result must be exactly the ascending first occurrence sequence"
        );
        eprintln!("{label}: {elapsed:?}, {} outputs", result.len());
        #[cfg(target_os = "linux")]
        if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
            for line in status
                .lines()
                .filter(|s| s.starts_with("VmHWM:") || s.starts_with("VmRSS:"))
            {
                eprintln!("{line}");
            }
        }
    }

    // Separate processes make Linux VmHWM comparable. This recreates the old
    // union path, including its redundant index of B and output cloning.
    #[test]
    #[ignore = "million-element performance measurement"]
    fn million_baseline_union() {
        let (a, b) = million_inputs();
        let start = Instant::now();
        let as_key = |v: &Value| ScalarKey::Number(bits(v.number().unwrap()));
        let mut aa = BTreeSet::new();
        let mut bb = BTreeSet::new();
        for v in &b {
            bb.insert(as_key(v));
        }
        let mut out = Vec::new();
        for v in a.iter().chain(&b) {
            if aa.insert(as_key(v)) {
                out.push(v.clone());
            }
        }
        std::hint::black_box(&bb);
        report("legacy ordered-set union", start, &out);
    }

    #[test]
    #[ignore = "million-element performance measurement"]
    fn million_hash_union() {
        let (a, b) = million_inputs();
        let start = Instant::now();
        let out = run(K::SetUnion, &a, &b, 1_500_000, &|| false).unwrap();
        report("hash-index union", start, &out);
    }

    #[test]
    #[ignore = "million-element performance measurement"]
    fn million_member_indices() {
        let (a, _) = million_inputs();
        let queries = a.iter().rev().cloned().collect::<Vec<_>>();
        let start = Instant::now();
        let out = member_indices(&a, &queries, 1_000_000, &|| false).unwrap();
        let elapsed = start.elapsed();
        assert_eq!(out, queries);
        eprintln!("million reverse queries: {elapsed:?}");
    }
}


#[cfg(test)]
#[path = "set_ops_compat_tests.rs"]
mod compat_tests;
