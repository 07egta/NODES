// Private, positive-weight quadratic rational Bezier *length only*.
// Convex polygon upper bound is valid for the quadratic with positive weights:
// rational splitting forms D on AB, E on BC and F on DE, so total child control
// polygons have AD + DE + EC <= AB + BC. Child chord sums approach arc length.
use std::{cmp::Ordering, collections::BinaryHeap};

#[derive(Clone, Copy, Debug)]
struct I {
    lo: f64,
    hi: f64,
}
impl I {
    fn point(x: f64) -> Self {
        Self { lo: x, hi: x }
    }
    fn outward(lo: f64, hi: f64) -> Self {
        Self {
            lo: lo.next_down(),
            hi: hi.next_up(),
        }
    }
    fn add(self, b: Self) -> Self {
        Self::outward(self.lo + b.lo, self.hi + b.hi)
    }
    fn sub(self, b: Self) -> Self {
        Self::outward(self.lo - b.hi, self.hi - b.lo)
    }
    fn mul(self, b: Self) -> Option<Self> {
        let terms = [
            self.lo * b.lo,
            self.lo * b.hi,
            self.hi * b.lo,
            self.hi * b.hi,
        ];
        if terms.into_iter().any(|x| !x.is_finite()) {
            return None;
        }
        Some(Self::outward(
            terms.into_iter().fold(f64::INFINITY, f64::min),
            terms.into_iter().fold(f64::NEG_INFINITY, f64::max),
        ))
    }
    fn times_positive(self, w: f64) -> Self {
        Self::outward(self.lo * w, self.hi * w)
    }
    fn midpoint(self, b: Self) -> Self {
        self.add(b).times_positive(0.5)
    }
    fn div(self, w: Self) -> Option<Self> {
        if w.lo <= 0. || !w.hi.is_finite() {
            return None;
        }
        let lo = self.lo / if self.lo >= 0. { w.hi } else { w.lo };
        let hi = self.hi / if self.hi >= 0. { w.lo } else { w.hi };
        Some(Self::outward(lo, hi))
    }
    fn square(self) -> Self {
        let max = self.lo.abs().max(self.hi.abs());
        let min = if self.lo <= 0. && self.hi >= 0. {
            0.
        } else {
            self.lo.abs().min(self.hi.abs())
        };
        Self::outward(min * min, max * max)
    }
    fn sqrt(self) -> Self {
        Self::outward(self.lo.max(0.).sqrt(), self.hi.max(0.).sqrt())
    }
    fn width(self) -> f64 {
        (self.hi - self.lo).next_up()
    }
}
type H = [I; 4];
type Controls = [H; 3];

fn midpoint(a: H, b: H) -> H {
    std::array::from_fn(|i| a[i].midpoint(b[i]))
}
fn project(h: H) -> Option<[I; 3]> {
    Some([h[0].div(h[3])?, h[1].div(h[3])?, h[2].div(h[3])?])
}
fn distance(a: [I; 3], b: [I; 3]) -> I {
    a.into_iter()
        .zip(b)
        .fold(I::point(0.), |sum, (p, q)| sum.add(p.sub(q).square()))
        .sqrt()
}

#[derive(Clone, Copy, Debug)]
struct Leaf {
    controls: Controls,
    length: I,
    depth: u8,
    order: usize,
}
impl Leaf {
    fn new(controls: Controls, depth: u8, order: usize) -> Option<Self> {
        let [a, b, c] = controls;
        let [a, b, c] = [project(a)?, project(b)?, project(c)?];
        let lo = distance(a, c).lo.max(0.);
        let hi = distance(a, b).add(distance(b, c)).hi;
        (lo.is_finite() && hi.is_finite() && lo <= hi).then_some(Self {
            controls,
            length: I { lo, hi },
            depth,
            order,
        })
    }
    fn split(self, serial: usize) -> Option<(Self, Self)> {
        let [a, b, c] = self.controls;
        let d = midpoint(a, b);
        let e = midpoint(b, c);
        let f = midpoint(d, e);
        Some((
            Self::new([a, d, f], self.depth + 1, serial)?,
            Self::new([f, e, c], self.depth + 1, serial + 1)?,
        ))
    }
}
impl Eq for Leaf {}
impl PartialEq for Leaf {
    fn eq(&self, b: &Self) -> bool {
        self.cmp(b) == Ordering::Equal
    }
}
impl Ord for Leaf {
    fn cmp(&self, b: &Self) -> Ordering {
        self.length
            .width()
            .total_cmp(&b.length.width())
            .then_with(|| b.order.cmp(&self.order))
    }
}
impl PartialOrd for Leaf {
    fn partial_cmp(&self, b: &Self) -> Option<Ordering> {
        Some(self.cmp(b))
    }
}

#[derive(Debug)]
pub(super) enum LengthError {
    Unsupported,
    Budget,
    Cancelled,
}

pub(super) fn certified_length(
    input: [[f64; 4]; 3],
    basis: [f64; 2],
    active: [f64; 2],
    eps: f64,
    limit: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<f64, LengthError> {
    use LengthError as Refuse;
    if !eps.is_finite()
        || eps <= 0.
        || !(1..=8192).contains(&limit)
        || !input.iter().flatten().all(|x| x.is_finite())
        || !input
            .iter()
            .all(|p| (2f64.powi(-48)..=2f64.powi(48)).contains(&p[3]))
    {
        return Err(Refuse::Unsupported);
    }
    let origin = std::array::from_fn::<_, 3, _>(|i| input[1][i] / input[1][3]);
    if origin.iter().any(|x| !x.is_finite() || x.abs() > 1e8) {
        return Err(Refuse::Unsupported);
    }
    // Translating the exact stored homogeneous controls is interval-enclosed.
    // The finite, rounded origin itself is just an arbitrary fixed translation.
    let h = input.map(|p| {
        std::array::from_fn(|i| {
            if i == 3 {
                I::point(p[3])
            } else {
                // One rounding around the exact local residual, rather than
                // widening a large origin-times-weight product before subtraction.
                let residual = (-origin[i]).mul_add(p[3], p[i]);
                I::outward(residual, residual)
            }
        })
    });
    let h = if basis == active {
        h
    } else {
        let [lo, hi] = basis;
        let span = I::point(hi).sub(I::point(lo));
        let checked = |t: f64| -> Option<I> {
            if !(lo..=hi).contains(&t) {
                return None;
            }
            if t == lo {
                return Some(I::point(0.));
            }
            if t == hi {
                return Some(I::point(1.));
            }
            let fraction = I::point(t).sub(I::point(lo)).div(span)?;
            let [lo, hi] = [fraction.lo.max(0.), fraction.hi.min(1.)];
            (lo <= hi).then_some(I { lo, hi })
        };
        let a = checked(active[0]).ok_or(Refuse::Unsupported)?;
        let b = checked(active[1]).ok_or(Refuse::Unsupported)?;
        let lerp = |a: I, b: I, r: I| -> Option<I> {
            if r.lo == 0. && r.hi == 0. {
                return Some(a);
            }
            if r.lo == 1. && r.hi == 1. {
                return Some(b);
            }
            Some(a.mul(I::point(1.).sub(r))?.add(b.mul(r)?))
        };
        let blossom = |s: I, t: I| -> Option<H> {
            let mut v = [I::point(0.); 4];
            for i in 0..4 {
                v[i] = lerp(lerp(h[0][i], h[1][i], s)?, lerp(h[1][i], h[2][i], s)?, t)?;
            }
            Some(v)
        };
        [
            blossom(a, a).ok_or(Refuse::Unsupported)?,
            blossom(a, b).ok_or(Refuse::Unsupported)?,
            blossom(b, b).ok_or(Refuse::Unsupported)?,
        ]
    };
    let first = Leaf::new(h, 0, 0).ok_or(Refuse::Unsupported)?;
    let mut queue = BinaryHeap::from([first]);
    let mut length = first.length;
    let mut serial = 1;
    loop {
        if cancel() {
            return Err(Refuse::Cancelled);
        }
        if length.width() <= eps {
            // Within the certified interval, the arithmetic midpoint
            // adds at most one binary64 rounding.
            let center = length.lo + (length.hi - length.lo) * 0.5;
            return center
                .is_finite()
                .then_some(center)
                .ok_or(Refuse::Unsupported);
        }
        if queue.len() >= limit {
            return Err(Refuse::Budget);
        }
        let leaf = queue.pop().ok_or(Refuse::Budget)?;
        if leaf.depth >= 48 {
            return Err(Refuse::Budget);
        }
        let (a, b) = leaf.split(serial).ok_or(Refuse::Unsupported)?;
        serial += 2;
        // Replace two scalar one-sided sums; subtract each exact endpoint
        // scalar from its own directed accumulator, not interval subtraction.
        length.lo = ((length.lo - leaf.length.lo).next_down() + a.length.lo).next_down();
        length.lo = (length.lo + b.length.lo).next_down().max(0.);
        length.hi = ((length.hi - leaf.length.hi).next_up() + a.length.hi).next_up();
        length.hi = (length.hi + b.length.hi).next_up();
        queue.push(a);
        queue.push(b);
        if queue.len().is_multiple_of(64) {
            length = queue
                .iter()
                .fold(I::point(0.), |acc, segment| acc.add(segment.length));
        }
    }
}
