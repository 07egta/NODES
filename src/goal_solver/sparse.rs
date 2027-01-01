//! Sparse symmetric LDLᵀ, with deterministic minimum-degree pivot ordering.
//! Use the same scalar factor for all three coordinates, and for every local step.
use super::{LIMIT, NUMERIC, P, Stop, add, mul, sub, tick};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Matrix {
    diagonal: Vec<f64>,
    rows: Vec<BTreeMap<usize, f64>>,
    fixed: Vec<bool>,
}

struct Column {
    pivot: usize,
    inverse: f64,
    below: Vec<(usize, f64)>,
}

pub(super) struct Factor {
    columns: Vec<Column>,
    pub cost: usize,
}

impl Matrix {
    pub fn new(fixed: Vec<bool>) -> Self {
        let n = fixed.len();
        Self {
            diagonal: vec![0.; n],
            rows: vec![BTreeMap::new(); n],
            fixed,
        }
    }

    // Add w Aᵀ A on free coordinates. Unknowns are increments, so the
    // eliminated hard-anchor increments have no right-hand side term.
    pub fn row(&mut self, row: &[(usize, f64)], w: f64) {
        for &(i, a) in row {
            if self.fixed[i] {
                continue;
            }
            for &(j, b) in row {
                if self.fixed[j] {
                    continue;
                }
                if i == j {
                    self.diagonal[i] += w * a * b;
                } else {
                    *self.rows[i].entry(j).or_default() += w * a * b;
                }
            }
        }
    }

    pub fn factor(mut self, stop: Stop) -> Result<Factor, String> {
        let mut order = BTreeSet::new();
        for (i, d) in self.diagonal.iter_mut().enumerate() {
            if !self.fixed[i] {
                // Proximal regularization removes the translation nullspace.
                // The shift multiplies the increment, never the position.
                *d += if *d == 0. { 1. } else { *d * 1e-10 };
                order.insert((self.rows[i].len(), i));
            }
        }
        let mut columns = Vec::with_capacity(order.len());
        let mut cost = 0;
        let mut work = 0;
        let mut entries = self.rows.iter().map(BTreeMap::len).sum::<usize>();
        while let Some((degree, pivot)) = order.pop_first() {
            tick(columns.len(), stop)?;
            cost += degree + 1;
            work += degree * degree;
            if cost > 1_000_000 || work > 35_000_000 {
                return Err(LIMIT.into());
            }
            let inverse = self.diagonal[pivot].recip();
            if !inverse.is_finite() || inverse <= 0. {
                return Err(NUMERIC.into());
            }
            let row = std::mem::take(&mut self.rows[pivot]);
            let mut below = Vec::with_capacity(degree);
            entries -= degree;
            for (&i, &x) in &row {
                tick(below.len(), stop)?;
                let scale = x * inverse;
                below.push((i, scale));
                let r = &mut self.rows[i];
                order.remove(&(r.len(), i));
                entries -= r.len();
                r.remove(&pivot);
                self.diagonal[i] -= x * scale;
                for (&j, &y) in &row {
                    if i != j {
                        *r.entry(j).or_default() -= scale * y;
                    }
                }
                entries += r.len();
                if entries > 1_500_000 {
                    return Err(LIMIT.into());
                }
                order.insert((r.len(), i));
            }
            columns.push(Column {
                pivot,
                inverse,
                below,
            });
        }
        Ok(Factor { columns, cost })
    }
}

impl Factor {
    pub fn solve(&self, rhs: &mut [P], stop: Stop) -> Result<(), String> {
        for (j, c) in self.columns.iter().enumerate() {
            tick(j, stop)?;
            let v = rhs[c.pivot];
            for &(i, a) in &c.below {
                rhs[i] = sub(rhs[i], mul(v, a));
            }
            rhs[c.pivot] = mul(v, c.inverse);
        }
        for (j, c) in self.columns.iter().rev().enumerate() {
            tick(j, stop)?;
            let mut v = rhs[c.pivot];
            for &(i, a) in &c.below {
                v = add(v, mul(rhs[i], -a));
            }
            rhs[c.pivot] = v;
        }
        Ok(())
    }
}
