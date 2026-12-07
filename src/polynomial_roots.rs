//! Real roots of polynomials of degree at most three.
//! SPDX-License-Identifier: MIT OR Apache-2.0
//!
//! Exact signs of binary64 dyadic products avoid overflow, cancellation and
//! tolerance-based degree/discriminant decisions. Only the returned roots are
//! rounded. This module is independent of geometry and graph evaluation.

use std::cmp::Ordering::{self, Equal, Greater, Less};

/// An isolated real root and its algebraic multiplicity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RealRoot {
    pub value: f64,
    pub multiplicity: u8,
}

/// The real solution set, with finite roots in increasing order.
#[derive(Clone, Debug, PartialEq)]
pub enum RealRoots {
    AllReal,
    Finite(Vec<RealRoot>),
}

/// Explicit failure rather than silently dropping or merging roots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootError {
    NonFiniteCoefficient,
    UnrepresentableRoot,
    UnresolvedDistinctRoots,
}

// A signed integer times 2^exponent, in little-endian base 2^32.
// Inputs are finite and each expression has at most five factors per term.
// Consequently even the largest exponent alignment is bounded by a few
// hundred words, independently of input magnitude.
#[derive(Clone)]
struct Term {
    negative: bool,
    exponent: i32,
    words: Vec<u32>,
}

impl Term {
    fn product(factors: &[f64]) -> Self {
        let mut term = Self {
            negative: false,
            exponent: 0,
            words: vec![1],
        };
        for &factor in factors {
            term.multiply(factor);
        }
        term
    }

    fn multiply(&mut self, factor: f64) {
        if self.words.is_empty() {
            return;
        }
        let bits = factor.to_bits();
        let exponent = ((bits >> 52) & 0x7ff) as i32;
        let fraction = bits & ((1_u64 << 52) - 1);
        let mantissa = if exponent == 0 {
            self.exponent -= 1074;
            fraction
        } else {
            self.exponent += exponent - 1023 - 52;
            fraction | (1_u64 << 52)
        };
        if mantissa == 0 {
            self.words.clear();
            return;
        }
        self.negative ^= bits >> 63 != 0;
        let mut carry = 0_u128;
        for word in &mut self.words {
            let product = u128::from(*word) * u128::from(mantissa) + carry;
            *word = product as u32;
            carry = product >> 32;
        }
        while carry != 0 {
            self.words.push(carry as u32);
            carry >>= 32;
        }
    }
}

fn add_shifted(dst: &mut Vec<u32>, words: &[u32], shift: usize) {
    let offset = shift / 32;
    let bit = shift % 32;
    for (i, &word) in words.iter().enumerate() {
        let mut carry = u64::from(word) << bit;
        let mut index = offset + i;
        while carry != 0 {
            if index >= dst.len() {
                dst.resize(index + 1, 0);
            }
            let sum = u64::from(dst[index]) + (carry & 0xffff_ffff);
            dst[index] = sum as u32;
            carry = (carry >> 32) + (sum >> 32);
            index += 1;
        }
    }
}

fn sum_sign(terms: &[Term]) -> Ordering {
    let Some(min_exp) = terms
        .iter()
        .filter(|term| !term.words.is_empty())
        .map(|term| term.exponent)
        .min()
    else {
        return Equal;
    };
    let (mut positive, mut negative) = (Vec::new(), Vec::new());
    for term in terms.iter().filter(|term| !term.words.is_empty()) {
        let dst = if term.negative {
            &mut negative
        } else {
            &mut positive
        };
        add_shifted(dst, &term.words, (term.exponent - min_exp) as usize);
    }
    positive
        .len()
        .cmp(&negative.len())
        .then_with(|| positive.iter().rev().cmp(negative.iter().rev()))
}

type Expression = [(Term, usize)];

fn term(factors: &[f64], power: usize) -> (Term, usize) {
    (Term::product(factors), power)
}

fn polynomial(coefficients: &[f64]) -> Vec<(Term, usize)> {
    coefficients
        .iter()
        .enumerate()
        .map(|(i, &coefficient)| term(&[coefficient], coefficients.len() - 1 - i))
        .collect()
}

fn terms_at(expression: &Expression, x: f64) -> Vec<Term> {
    expression
        .iter()
        .map(|(coefficient, power)| {
            let mut t = coefficient.clone();
            for _ in 0..*power {
                t.multiply(x);
            }
            t
        })
        .collect()
}

fn sign_at(expression: &Expression, x: f64) -> Ordering {
    sum_sign(&terms_at(expression, x))
}

fn sign_of_products(products: &[&[f64]]) -> Ordering {
    let terms: Vec<_> = products
        .iter()
        .map(|factors| Term::product(factors))
        .collect();
    sum_sign(&terms)
}

// Monotonic IEEE-754 bit ordering. Bisection in this space needs at most
// 64 steps even across all binary64 exponents; no arithmetic midpoint
// can overflow or stagnate.
const SIGN_BIT: u64 = 1_u64 << 63;

fn ordered_key(x: f64) -> u64 {
    let bits = x.to_bits();
    if bits & SIGN_BIT == 0 {
        bits ^ SIGN_BIT
    } else {
        !bits
    }
}

fn from_ordered_key(key: u64) -> f64 {
    f64::from_bits(if key & SIGN_BIT == 0 {
        !key
    } else {
        key ^ SIGN_BIT
    })
}

fn canonical_zero(x: f64) -> f64 {
    if x == 0.0 { 0.0 } else { x }
}

// The caller establishes a bracket containing exactly one sign-changing
// root (or a linear equation for a repeated root).
fn isolate(
    expression: &Expression,
    lo: f64,
    hi: f64,
    stationary: bool,
) -> Result<f64, RootError> {
    let low_sign = sign_at(expression, lo);
    let high_sign = sign_at(expression, hi);
    if low_sign == Equal {
        return Ok(canonical_zero(lo));
    }
    if high_sign == Equal {
        return Ok(canonical_zero(hi));
    }
    if lo >= hi || low_sign == high_sign {
        return Err(RootError::UnrepresentableRoot);
    }
    let (mut low, mut high) = (ordered_key(lo), ordered_key(hi));
    while high - low > 1 {
        let mid = low + (high - low) / 2;
        match sign_at(expression, from_ordered_key(mid)) {
            Equal => return Ok(canonical_zero(from_ordered_key(mid))),
            s if s == low_sign => low = mid,
            _ => high = mid,
        }
    }

    // Choose the adjacent representable endpoint with smaller exact
    // absolute polynomial residual. Since endpoint signs oppose, the
    // sign of their exact sum is sufficient for the comparison.
    let (lo, hi) = (from_ordered_key(low), from_ordered_key(high));
    if !stationary && (lo == 0.0 || hi == 0.0) {
        // The nonzero root is below the minimum subnormal magnitude.
        return Err(RootError::UnrepresentableRoot);
    }
    let mut terms = terms_at(expression, lo);
    terms.extend(terms_at(expression, hi));
    let root = if sum_sign(&terms) == low_sign {
        hi
    } else {
        lo
    };
    Ok(canonical_zero(root))
}

fn isolate_full(expression: &Expression) -> Result<f64, RootError> {
    isolate(expression, -f64::MAX, f64::MAX, false)
}

// A stationary point is rounded to binary64. Check both adjacent values
// before deciding that the sign-changing intervals cannot be separated.
// A strictly required sign prevents close distinct roots becoming a
// fabricated repeated root.
fn interior(expression: &Expression, center: f64, required: Ordering) -> Result<f64, RootError> {
    [center, center.next_down(), center.next_up()]
        .into_iter()
        .find(|&x| x.is_finite() && sign_at(expression, x) == required)
        .ok_or(RootError::UnresolvedDistinctRoots)
}

fn distinct_quadratic(
    expression: &Expression,
    derivative: &Expression,
    leading_sign: Ordering,
    stationary: bool,
) -> Result<[f64; 2], RootError> {
    // Internal stationary points may round to zero without the actual
    // output roots underflowing. Do not reject the entire polynomial.
    let vertex = isolate(derivative, -f64::MAX, f64::MAX, true)?;
    let split = interior(expression, vertex, leading_sign.reverse())?;
    Ok([
        isolate(expression, -f64::MAX, split, stationary)?,
        isolate(expression, split, f64::MAX, stationary)?,
    ])
}

fn finish(mut roots: Vec<RealRoot>) -> Result<RealRoots, RootError> {
    roots.sort_by(|a, b| a.value.total_cmp(&b.value));
    if roots.windows(2).any(|pair| pair[0].value >= pair[1].value) {
        return Err(RootError::UnresolvedDistinctRoots);
    }
    Ok(RealRoots::Finite(roots))
}

fn root(value: f64, multiplicity: u8) -> RealRoot {
    RealRoot {
        value,
        multiplicity,
    }
}

/// Solve a*x^3 + b*x^2 + c*x + d = 0 over the reals.
///
/// Coefficients are in descending order. Only exact zero leading
/// coefficients lower the degree. The zero polynomial has all real
/// solutions, whereas a nonzero constant has none. Repeated roots are
/// returned once with their multiplicity. Non-finite coefficients,
/// roots outside the representable range and unresolved distinct roots
/// are explicit errors. The result is not a certified forward-error
/// interval, particularly for ill-conditioned roots.
pub fn solve_real_roots([a, b, c, d]: [f64; 4]) -> Result<RealRoots, RootError> {
    if ![a, b, c, d].into_iter().all(f64::is_finite) {
        return Err(RootError::NonFiniteCoefficient);
    }
    // Exact zero constant: factor x before interval separation. This
    // preserves even adjacent representable roots at zero/subnormal scale.
    if d == 0.0 && (a != 0.0 || b != 0.0 || c != 0.0) {
        return match solve_real_roots([0.0, a, b, c])? {
            RealRoots::Finite(mut roots) => {
                if let Some(zero) = roots.iter_mut().find(|r| r.value == 0.0) {
                    zero.multiplicity += 1;
                } else {
                    roots.push(root(0.0, 1));
                }
                finish(roots)
            }
            RealRoots::AllReal => Ok(RealRoots::AllReal),
        };
    }
    if a == 0.0 {
        if b == 0.0 {
            if c == 0.0 {
                return if d == 0.0 {
                    Ok(RealRoots::AllReal)
                } else {
                    finish(Vec::new())
                };
            }
            return finish(vec![root(isolate_full(&polynomial(&[c, d]))?, 1)]);
        }
        let discriminant = sign_of_products(&[&[c, c], &[-4.0, b, d]]);
        let derivative = vec![term(&[2.0, b], 1), term(&[c], 0)];
        return match discriminant {
            Less => finish(Vec::new()),
            Equal => finish(vec![root(isolate_full(&derivative)?, 2)]),
            Greater => {
                let expression = polynomial(&[b, c, d]);
                let sign = if b > 0.0 { Greater } else { Less };
                let [x, y] = distinct_quadratic(&expression, &derivative, sign, false)?;
                finish(vec![root(x, 1), root(y, 1)])
            }
        };
    }

    let discriminant = sign_of_products(&[
        &[18.0, a, b, c, d],
        &[-4.0, b, b, b, d],
        &[b, b, c, c],
        &[-4.0, a, c, c, c],
        &[-27.0, a, a, d, d],
    ]);
    let expression = polynomial(&[a, b, c, d]);
    match discriminant {
        Less => finish(vec![root(isolate_full(&expression)?, 1)]),
        Equal => {
            if sign_of_products(&[&[b, b], &[-3.0, a, c]]) == Equal {
                let linear = vec![term(&[3.0, a], 1), term(&[b], 0)];
                return finish(vec![root(isolate_full(&linear)?, 3)]);
            }
            // Double root r = (9ad-bc)/(2(b²-3ac)).
            // Simple root s = (4abc-9a²d-b³)/(a(b²-3ac)).
            // Solve the equivalent linear equations with exact signs,
            // avoiding cancellation from subtracting the double root.
            let repeated = vec![
                term(&[2.0, b, b], 1),
                term(&[-6.0, a, c], 1),
                term(&[-9.0, a, d], 0),
                term(&[b, c], 0),
            ];
            let simple = vec![
                term(&[a, b, b], 1),
                term(&[-3.0, a, a, c], 1),
                term(&[-4.0, a, b, c], 0),
                term(&[9.0, a, a, d], 0),
                term(&[b, b, b], 0),
            ];
            finish(vec![
                root(isolate_full(&repeated)?, 2),
                root(isolate_full(&simple)?, 1),
            ])
        }
        Greater => {
            let derivative = vec![term(&[3.0, a], 2), term(&[2.0, b], 1), term(&[c], 0)];
            let second = vec![term(&[6.0, a], 1), term(&[2.0, b], 0)];
            let sign = if a > 0.0 { Greater } else { Less };
            let [x, y] = distinct_quadratic(&derivative, &second, sign, true)?;
            let left = interior(&expression, x, sign)?;
            let right = interior(&expression, y, sign.reverse())?;
            if left >= right {
                return Err(RootError::UnresolvedDistinctRoots);
            }
            finish(vec![
                root(isolate(&expression, -f64::MAX, left, false)?, 1),
                root(isolate(&expression, left, right, false)?, 1),
                root(isolate(&expression, right, f64::MAX, false)?, 1),
            ])
        }
    }
}
