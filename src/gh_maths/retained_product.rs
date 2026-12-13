//! Certify nearest-even results while a nonzero prefix is too small for
//! ordinary multiplication to retain all of its information.
use crate::{engine::cancelled, model::MAX_ITEMS};

const SIGN: u64 = 1 << 63;
const MIN_NORMAL: u64 = 1 << 52;
const INFINITY: u64 = 0x7ff0_0000_0000_0000;
const PRECISION: u32 = 74;
// A represented prefix seed and at most MAX_ITEMS factors, each at
// most 53 bits. The exact path is entered only after an ambiguous bound.
const EXACT_WORD_LIMIT: usize = ((MAX_ITEMS + 1) * 53).div_ceil(64);

#[derive(Clone, Copy)]
struct Dyad {
    odd: u64,
    exponent: i32,
}

impl Dyad {
    fn from_positive_bits(bits: u64) -> Self {
        let biased = (bits >> 52) as i32;
        let fraction = bits & (MIN_NORMAL - 1);
        let (m, e) = if biased == 0 {
            (fraction, -1074)
        } else {
            (fraction | MIN_NORMAL, biased - 1075)
        };
        debug_assert!(m != 0 && bits < INFINITY);
        let zeros = m.trailing_zeros();
        Self {
            odd: m >> zeros,
            exponent: e + zeros as i32,
        }
    }
}

fn round_magnitude(length: i32, exponent: i32, round_shift: impl FnOnce(i32) -> u64) -> u64 {
    let mut highest = exponent + length - 1;
    if highest < -1022 {
        return round_shift(-1074 - exponent);
    }
    if highest > 1023 {
        return INFINITY;
    }
    let mut m = round_shift(length - 53);
    if m == 1 << 53 {
        m >>= 1;
        highest += 1;
    }
    if highest > 1023 {
        INFINITY
    } else {
        ((highest + 1023) as u64) << 52 | (m - MIN_NORMAL)
    }
}

fn round_endpoint(x: u128, e: i32, direction_if_open: i8) -> u64 {
    if x == 0 {
        return 0;
    }
    let length = (128 - x.leading_zeros()) as i32;
    round_magnitude(length, e, |shift| {
        if shift <= 0 {
            return (x << (-shift)) as u64;
        }
        if shift > length {
            return 0;
        }
        let unit = 1_u128 << shift;
        let half = unit / 2;
        let base = x >> shift;
        let residue = x & (unit - 1);
        let increase = residue > half
            || (residue == half
                && (direction_if_open > 0 || (direction_if_open == 0 && base & 1 != 0)));
        base as u64 + increase as u64
    })
}

struct Interval {
    low: u128,
    high: u128,
    exponent: i32,
    low_open: bool,
    high_open: bool,
}

impl Interval {
    fn new(seed: Dyad) -> Self {
        Self {
            low: seed.odd as u128,
            high: seed.odd as u128,
            exponent: seed.exponent,
            low_open: false,
            high_open: false,
        }
    }

    fn multiply(&mut self, factor: Dyad) {
        self.low *= factor.odd as u128;
        self.high *= factor.odd as u128;
        self.exponent += factor.exponent;
        let mut shift = (128 - self.high.leading_zeros()).saturating_sub(PRECISION);
        if shift == 0 {
            return;
        }
        let mut mask = (1_u128 << shift) - 1;
        // Outward rounding of the topmost 74-bit value can use one
        // extra bit. Keep the next endpoint multiplication within u128.
        if ((self.high >> shift) + (self.high & mask != 0) as u128) >> PRECISION != 0 {
            shift += 1;
            mask = (1_u128 << shift) - 1;
        }
        self.low_open |= self.low & mask != 0;
        let high_tail = self.high & mask != 0;
        self.high_open |= high_tail;
        self.low >>= shift;
        self.high = (self.high >> shift) + high_tail as u128;
        self.exponent += shift as i32;
    }

    fn certified(&self) -> Option<u64> {
        let low = round_endpoint(self.low, self.exponent, self.low_open as i8);
        let high = round_endpoint(self.high, self.exponent, -(self.high_open as i8));
        (low == high).then_some(low)
    }
}

struct Exact {
    // Little-endian integer limbs, times 2^exponent.
    limbs: Vec<u64>,
    exponent: i32,
    next_index: usize,
}

impl Exact {
    fn new(seed: Dyad, index: usize) -> Self {
        Self {
            limbs: vec![seed.odd],
            exponent: seed.exponent,
            next_index: index,
        }
    }

    fn multiply(&mut self, factor: Dyad, stop: &dyn Fn() -> bool) -> Result<(), String> {
        self.exponent += factor.exponent;
        if factor.odd == 1 {
            return Ok(());
        }
        let mut carry = 0_u128;
        for (i, word) in self.limbs.iter_mut().enumerate() {
            if i.is_multiple_of(512) {
                cancelled(stop)?;
            }
            let p = *word as u128 * factor.odd as u128 + carry;
            *word = p as u64;
            carry = p >> 64;
        }
        if carry != 0 {
            if self.limbs.len() >= EXACT_WORD_LIMIT {
                return Err("極小値の積を丸めるための計算量が上限を超えました。".into());
            }
            self.limbs.push(carry as u64);
        }
        Ok(())
    }

    fn word_at(&self, position: usize) -> u64 {
        let i = position / 64;
        let offset = position % 64;
        let low = self.limbs.get(i).copied().unwrap_or(0);
        if offset == 0 {
            low
        } else {
            (low >> offset) | (self.limbs.get(i + 1).copied().unwrap_or(0) << (64 - offset))
        }
    }

    fn round(&self) -> u64 {
        let top = self.limbs.last().unwrap();
        let length = (64 * (self.limbs.len() - 1) + 64 - top.leading_zeros() as usize) as i32;
        round_magnitude(length, self.exponent, |shift| {
            if shift <= 0 {
                return self.limbs[0] << (-shift);
            }
            if shift > length {
                return 0;
            }
            let shift = shift as usize;
            let base = self.word_at(shift);
            let half_bit = shift - 1;
            let word = half_bit / 64;
            let offset = half_bit % 64;
            let boundary = 1_u64 << offset;
            let half = self.limbs[word] & boundary != 0;
            let sticky = self.limbs[word] & (boundary - 1) != 0
                || self.limbs[..word].iter().any(|v| *v != 0);
            base + (half && (sticky || base & 1 != 0)) as u64
        })
    }
}

struct Episode {
    starting_prefix: Dyad,
    start_index: usize,
    interval: Interval,
    exact: Option<Exact>,
}

impl Episode {
    fn new(positive_prefix: u64, index: usize) -> Self {
        let seed = Dyad::from_positive_bits(positive_prefix);
        Self {
            starting_prefix: seed,
            start_index: index,
            interval: Interval::new(seed),
            exact: None,
        }
    }

    fn step(
        &mut self,
        values: &[f64],
        index: usize,
        factor: Dyad,
        stop: &dyn Fn() -> bool,
    ) -> Result<u64, String> {
        self.interval.multiply(factor);
        if let Some(result) = self.interval.certified() {
            return Ok(result);
        }
        // Restore exact state at most once per episode. A later ambiguous
        // prefix only replays factors since the previous exact check.
        let (seed, start) = (self.starting_prefix, self.start_index);
        let exact = self.exact.get_or_insert_with(|| Exact::new(seed, start));
        for value in &values[exact.next_index..=index] {
            cancelled(stop)?;
            exact.multiply(Dyad::from_positive_bits(value.to_bits() & !SIGN), stop)?;
        }
        exact.next_index = index + 1;
        Ok(exact.round())
    }
}

pub(super) fn prefixes(values: &[f64], stop: &dyn Fn() -> bool) -> Result<Vec<f64>, String> {
    if values.len() > MAX_ITEMS {
        return Err("結果の個数が上限を超えました。".into());
    }
    let mut out = Vec::with_capacity(values.len());
    let mut prefix = 1_f64;
    let mut tiny = None;
    for (index, &factor) in values.iter().enumerate() {
        cancelled(stop)?;
        if !factor.is_finite() {
            return Err("計算結果が有限ではありません。".into());
        }
        let product = prefix * factor;
        let product_bits = product.to_bits();
        let product_abs = product_bits & !SIGN;
        let factor_abs = factor.to_bits() & !SIGN;
        if factor_abs == 0 || (tiny.is_none() && (prefix == 0. || product_abs >= MIN_NORMAL)) {
            if !product.is_finite() {
                return Err("計算結果が大きすぎます。".into());
            }
            prefix = product;
            tiny = None; // A real ±0 clears even a nonzero retained magnitude.
        } else {
            let episode = tiny.get_or_insert_with(|| Episode::new(prefix.to_bits() & !SIGN, index));
            let magnitude =
                episode.step(values, index, Dyad::from_positive_bits(factor_abs), stop)?;
            if magnitude == INFINITY {
                return Err("計算結果が大きすぎます。".into());
            }
            prefix = f64::from_bits((product_bits & SIGN) | magnitude);
            if magnitude >= MIN_NORMAL {
                tiny = None;
            }
        }
        out.push(prefix);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expect(values: &[f64], want: &[u64]) {
        let got = prefixes(values, &|| false).unwrap();
        let bits: Vec<_> = got.into_iter().map(f64::to_bits).collect();
        assert_eq!(bits.as_slice(), want);
    }

    #[test]
    fn small_prefix_keeps_hidden_bits_until_normal_or_actual_zero() {
        let x = f64::from_bits(0x20b0_0000_0000_0001);
        let y = f64::from_bits(0x1f20_0000_0000_0001);
        expect(
            &[x, y, 2., -1., 4., 2.],
            &[
                x.to_bits(),
                0x0002_0000_0000_0000,
                0x0004_0000_0000_0001,
                0x8004_0000_0000_0001,
                0x8010_0000_0000_0002,
                0x8020_0000_0000_0002,
            ],
        );
        expect(
            &[x, y, 8., 0.25],
            &[
                x.to_bits(),
                0x0002_0000_0000_0000,
                0x0010_0000_0000_0002,
                0x0004_0000_0000_0000,
            ],
        );
        let t = f64::from_bits(1);
        expect(
            &[t, -0.25, 1., -1., 8., -0., 2.],
            &[1, SIGN, SIGN, 0, 2, SIGN, SIGN],
        );
    }

    #[test]
    fn exact_replay_resolves_sticky_bits_and_a_first_normal_tie() {
        let t = f64::from_bits(1);
        let e = f64::EPSILON;
        let below = [t, 1.5, 1. + e, 1. + e, 1. - e, 1. - e];
        let product = prefixes(&below, &|| false).unwrap();
        assert_eq!(product.last().unwrap().to_bits(), 1);
        let edge = ((1_u64 << 52) as f64) - 0.5;
        let below_cross = [t, 1. - e, 1. - e, 1. + e, 1. + e, edge, 1., 2.];
        let result = prefixes(&below_cross, &|| false).unwrap();
        assert_eq!(result[5].to_bits(), MIN_NORMAL - 1);
        assert_eq!(result[6].to_bits(), MIN_NORMAL - 1);
        assert_eq!(
            prefixes(&[t, edge], &|| false).unwrap()[1].to_bits(),
            MIN_NORMAL
        );
    }
}
