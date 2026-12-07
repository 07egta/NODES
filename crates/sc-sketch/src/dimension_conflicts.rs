//! Exact, deliberately limited evidence of contradictory driving dimensions.
//! Numerical non-convergence alone is never an infeasibility certificate.

use crate::{CONSISTENT, ConstraintKind, Sketch};
use std::collections::BTreeMap;

/// Two numeric driving dimensions measuring the same quantity with incompatible targets.
/// Values are in sketch length units. The IDs identify the constraints, not their geometry.
#[derive(Clone, Debug, PartialEq)]
pub struct DimensionConflict {
    pub first_id: String,
    pub first_value: f64,
    pub second_id: String,
    pub second_value: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Target {
    Distance(usize, usize),
    DistanceX(usize, usize),
    DistanceY(usize, usize),
    Length(usize),
    Radius(usize),
    Diameter(usize),
}

struct Extremes<'a> {
    low: (&'a str, f64),
    high: (&'a str, f64),
}

/// Detect incompatible literal targets on the same measurement in O(n log n) time.
/// Reference/parameter-driven dimensions and angles are excluded. Angles may wrap;
/// distinct measurement kinds and geometrically implied equalities are not compared.
/// One extremal pair per measurement bounds the result even for thousands of duplicates.
///
/// The gap must exceed four times the solver's acceptance tolerance. This is conservative,
/// including zero-distance constraints whose residual is expressed in two coordinates.
/// An empty result does NOT certify feasibility or absence of redundant constraints.
pub fn conflicting_dimensions(sk: &Sketch) -> Vec<DimensionConflict> {
    let mut groups = BTreeMap::<Target, Extremes<'_>>::new();
    for c in &sk.constraints {
        if c.driven || c.param.is_some() {
            continue;
        }
        let (target, value) = match c.kind {
            ConstraintKind::Distance { p, q, value } => (Target::Distance(p.min(q), p.max(q)), value),
            ConstraintKind::DistanceX { p, q, value } => (Target::DistanceX(p.min(q), p.max(q)), value),
            ConstraintKind::DistanceY { p, q, value } => (Target::DistanceY(p.min(q), p.max(q)), value),
            ConstraintKind::Length { l, value } => (Target::Length(l), value),
            ConstraintKind::Radius { c, value } => (Target::Radius(c), value),
            ConstraintKind::Diameter { c, value } => (Target::Diameter(c), value),
            _ => continue,
        };
        if !value.is_finite() || value < 0.0 {
            continue;
        }
        let entry = groups.entry(target).or_insert(Extremes { low: (&c.id, value), high: (&c.id, value) });
        if value < entry.low.1 {
            entry.low = (&c.id, value);
        }
        if value > entry.high.1 {
            entry.high = (&c.id, value);
        }
    }
    groups
        .into_values()
        .filter(|e| e.high.1 - e.low.1 > 4.0 * CONSISTENT)
        .map(|e| DimensionConflict {
            first_id: e.low.0.to_owned(),
            first_value: e.low.1,
            second_id: e.high.0.to_owned(),
            second_value: e.high.1,
        })
        .collect()
}
