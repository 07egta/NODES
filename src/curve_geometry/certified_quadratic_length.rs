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

type Jet = [I; 5];

fn products_sum(mut terms: impl Iterator<Item = Option<I>>) -> Option<I> {
    terms.try_fold(I::point(0.), |sum, term| Some(sum.add(term?)))
}

/// Taylor coefficients through order four, enclosed at every parameter on the panel.
fn jet_mul(a: Jet, b: Jet) -> Option<Jet> {
    let mut c = [I::point(0.); 5];
    for (i, value) in c.iter_mut().enumerate() {
        *value = products_sum((0..=i).map(|j| a[j].mul(b[i - j])))?;
    }
    Some(c)
}
fn jet_sqrt(a: Jet) -> Option<Jet> {
    if a[0].lo <= 0. {
        return None;
    }
    let mut c = [a[0].sqrt(); 5];
    for i in 1..5 {
        let rest = products_sum((1..i).map(|j| c[j].mul(c[i - j])))?;
        c[i] = a[i].sub(rest).div(c[0].times_positive(2.))?;
    }
    Some(c)
}
fn jet_recip(a: Jet) -> Option<Jet> {
    let mut c = [I::point(1.).div(a[0])?; 5];
    for i in 1..5 {
        let rest = products_sum((1..=i).map(|j| a[j].mul(c[i - j])))?;
        c[i] = I::point(0.).sub(rest).div(a[0])?;
    }
    Some(c)
}
fn quadratic_jet([a, b, c]: [I; 3]) -> Jet {
    let hull = |values: &[I]| I {
        lo: values.iter().map(|v| v.lo).fold(f64::INFINITY, f64::min),
        hi: values
            .iter()
            .map(|v| v.hi)
            .fold(f64::NEG_INFINITY, f64::max),
    };
    [
        hull(&[a, b, c]),
        hull(&[b.sub(a).times_positive(2.), c.sub(b).times_positive(2.)]),
        a.sub(b.times_positive(2.)).add(c),
        I::point(0.),
        I::point(0.),
    ]
}

// Bernstein coefficients of X'W−XW'. Form once before restriction, so short
// panels do not subtract nearly equal products of subdivided control values.
fn velocity_numerator([a, b, c]: Controls) -> Option<Controls> {
    let mut v = [[I::point(0.); 4]; 3];
    for i in 0..3 {
        let wedge = |x: H, y: H| -> Option<I> { Some(y[i].mul(x[3])?.sub(x[i].mul(y[3])?)) };
        v[0][i] = wedge(a, b)?.times_positive(2.);
        v[1][i] = wedge(a, c)?;
        v[2][i] = wedge(b, c)?.times_positive(2.);
    }
    Some(v)
}

fn simpson_length(controls: Controls, velocity: Controls) -> Option<I> {
    let w = controls.map(|p| p[3]);
    let v: [[I; 3]; 3] = std::array::from_fn(|i| velocity.map(|p| p[i]));
    let mut square_speed_numerator = [I::point(0.); 5];
    for axis in v {
        let j = quadratic_jet(axis);
        let mut square = jet_mul(j, j)?;
        square[0] = j[0].square();
        for (a, b) in square_speed_numerator.iter_mut().zip(square) {
            *a = a.add(b);
        }
    }
    let rw = jet_recip(quadratic_jet(w))?;
    let speed_jet = jet_mul(jet_sqrt(square_speed_numerator)?, jet_mul(rw, rw)?)?;
    // On a unit panel Simpson's bound is max |f''''| / 2880. The fourth
    // Taylor coefficient encloses f'''' / 24 at every point of this panel.
    let e = (speed_jet[4].lo.abs().max(speed_jet[4].hi.abs()) / 120.).next_up();
    if !e.is_finite() {
        return None;
    }
    let evaluate = |p: [I; 3], i: usize| match i {
        0 => p[0],
        1 => p[0]
            .add(p[1].times_positive(2.))
            .add(p[2])
            .times_positive(0.25),
        _ => p[2],
    };
    let speed = |i| {
        v.iter()
            .fold(I::point(0.), |sum, x| sum.add(evaluate(*x, i).square()))
            .sqrt()
            .div(evaluate(w, i).square())
    };
    let mid = speed(0)?
        .add(speed(1)?.times_positive(4.))
        .add(speed(2)?)
        .div(I::point(6.))?;
    let result = mid.add(I { lo: -e, hi: e });
    (result.lo.is_finite() && result.hi.is_finite()).then_some(result)
}
fn split_controls([a, b, c]: Controls) -> [Controls; 2] {
    let d = midpoint(a, b);
    let e = midpoint(b, c);
    let f = midpoint(d, e);
    [[a, d, f], [f, e, c]]
}
fn scale_controls(mut c: Controls, factor: I) -> Option<Controls> {
    for x in c.iter_mut().flatten() {
        *x = x.mul(factor)?;
    }
    Some(c)
}

#[derive(Clone, Copy, Debug)]
struct Leaf {
    controls: Controls,
    numerator: Option<Controls>,
    length: I,
    depth: u8,
    order: usize,
}
impl Leaf {
    fn new(
        controls: Controls,
        numerator: Option<Controls>,
        depth: u8,
        order: usize,
    ) -> Option<Self> {
        let [a, b, c] = controls;
        let [a, b, c] = [project(a)?, project(b)?, project(c)?];
        let lo = distance(a, c).lo.max(0.);
        let hi = distance(a, b).add(distance(b, c)).hi;
        let mut length = I { lo, hi };
        if lo.is_finite()
            && hi.is_finite()
            && let Some(n) = numerator
            && let Some(q) = simpson_length(controls, n)
        {
            let combined = I {
                lo: lo.max(q.lo),
                hi: hi.min(q.hi),
            };
            if combined.lo <= combined.hi {
                length = combined;
            }
        }
        (lo.is_finite() && hi.is_finite() && lo <= hi).then_some(Self {
            controls,
            numerator,
            length,
            depth,
            order,
        })
    }
    fn split(self, serial: usize) -> Option<(Self, Self)> {
        let [left, right] = split_controls(self.controls);
        let [nl, nr] = self.numerator.map_or([None; 2], |n| {
            split_controls(n).map(|child| scale_controls(child, I::point(0.5)))
        });
        Some((
            Self::new(left, nl, self.depth + 1, serial)?,
            Self::new(right, nr, self.depth + 1, serial + 1)?,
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
    let numerator = velocity_numerator(h);
    let (h, numerator) = if basis == active {
        (h, numerator)
    } else {
        let [lo, hi] = basis;
        let span = I::point(hi).sub(I::point(lo));
        let checked = |t: f64| -> Option<(I, I)> {
            if !(lo..=hi).contains(&t) {
                return None;
            }
            if t == lo {
                return Some((I::point(0.), I::point(1.)));
            }
            if t == hi {
                return Some((I::point(1.), I::point(0.)));
            }
            let clamp = |x: I| {
                let [lo, hi] = [x.lo.max(0.), x.hi.min(1.)];
                (lo <= hi).then_some(I { lo, hi })
            };
            // Compute both Bernstein factors in the original knot chart.
            // Forming 1-r after r rounded to near 1 can lose most of the
            // significant bits of a legitimate finite endpoint trim.
            Some((
                clamp(I::point(t).sub(I::point(lo)).div(span)?)?,
                clamp(I::point(hi).sub(I::point(t)).div(span)?)?,
            ))
        };
        let a = checked(active[0]).ok_or(Refuse::Unsupported)?;
        let b = checked(active[1]).ok_or(Refuse::Unsupported)?;
        let lerp = |a: I, b: I, (r, rest): (I, I)| -> Option<I> {
            if r.lo == 0. && r.hi == 0. {
                return Some(a);
            }
            if r.lo == 1. && r.hi == 1. {
                return Some(b);
            }
            Some(a.mul(rest)?.add(b.mul(r)?))
        };
        let blossom = |h: Controls, s: (I, I), t: (I, I)| -> Option<H> {
            let mut v = [I::point(0.); 4];
            for i in 0..4 {
                v[i] = lerp(lerp(h[0][i], h[1][i], s)?, lerp(h[1][i], h[2][i], s)?, t)?;
            }
            Some(v)
        };
        let restrict = |h| Some([blossom(h, a, a)?, blossom(h, a, b)?, blossom(h, b, b)?]);
        let n = numerator
            .and_then(restrict)
            // Subtract exact native knots first. In particular, two
            // nearby normalized endpoints near 1 can each carry an ulp
            // wide interval that is disproportionate to their distance.
            .and_then(|n| {
                scale_controls(n, I::point(active[1]).sub(I::point(active[0])).div(span)?)
            });
        (restrict(h).ok_or(Refuse::Unsupported)?, n)
    };
    let first = Leaf::new(h, numerator, 0, 0).ok_or(Refuse::Unsupported)?;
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

#[cfg(test)]
#[test]
fn certified_narrow_parameter_circle_keeps_the_curved_length() {
    let a = 2f64.powi(-18);
    let controls = [
        [125. * a * a, 0., 0., 5. * a * a],
        [100. * a, 75. * a, 0., 4. * a],
        [35., 120., 0., 5.],
    ];
    let b = [0.125, 0.875];
    let active = [0.125 + 0.75 * 2f64.powi(-38), 0.21875];
    let want = 32.174_225_760_143_53;
    for origin in [
        [0., 0., 0.],
        [65_536., -32_768., 8_192.],
        [-65_536., 32_768., -8_192.],
        [67_108_864., -33_554_432., 16_777_216.],
    ] {
        let translated = controls.map(|p| {
            [
                p[0] + origin[0] * p[3],
                p[1] + origin[1] * p[3],
                p[2] + origin[2] * p[3],
                p[3],
            ]
        });
        let got = certified_length(translated, b, active, 1e-9, 8192, &|| false).unwrap();
        assert!((got - want).abs() < 5.1e-10, "{origin:?}: {got:.15}");
    }
    assert!(matches!(
        certified_length(controls, b, active, 1e-9, 8192, &|| true),
        Err(LengthError::Cancelled)
    ));
}

#[cfg(test)]
#[test]
fn stationary_and_near_stationary_curves_keep_the_scalar_fallback() {
    let w0 = 2f64.powi(-38);
    let w2 = 2f64.powi(-30);
    let basis = [0.125, 0.875];
    let lo = 2f64.powi(-38);
    let hi = 1. - 2f64.powi(-29);
    let active = [0.125 + 0.75 * lo, 0.125 + 0.75 * hi];
    let control = [[0., 0., 0., w0], [12., 0., 0., 1.], [0., 0., 0., w2]];
    let h = control.map(|p| p.map(I::point));
    assert!(simpson_length(h, velocity_numerator(h).unwrap()).is_none());
    let x = |t: f64| {
        let u = t / (1. - t);
        24. / (w0 / u + 2. + w2 * u)
    };
    let exact = 2.0 * (12. / (1. + 2f64.powi(-34))) - x(lo) - x(hi);
    let cusp = certified_length(control, basis, active, 1e-9, 8192, &|| false).unwrap();
    assert!((cusp - exact).abs() < 5.1e-10, "{cusp:.17} vs {exact:.17}");

    let mut near = control;
    near[2][1] = w2 / 32.;
    // Independent 90-digit integral of the analytic rational speed in u=t/(1-t).
    let reference = 6.400_008_133_024_068;
    let got = certified_length(near, basis, active, 1e-9, 8192, &|| false).unwrap();
    assert!(
        (got - reference).abs() < 5.1e-10,
        "{got:.17} vs {reference:.17}"
    );
    assert!((got - cusp).abs() > 8e-6);
}

#[cfg(test)]
#[test]
fn nearby_endpoint_knots_preserve_the_velocity_scale() {
    let a = 2f64.powi(-24);
    let controls = [
        [125., 0., 0., 5.],
        [100. * a, 75. * a, 0., 4. * a],
        [35. * a * a, 120. * a * a, 0., 5. * a * a],
    ];
    let t = [1. - 2f64.powi(-24), 1. - 2f64.powi(-28)];
    let active = t.map(|v| 0.125 + 0.75 * v);
    let want = 14.302_572_576_243_842;
    for origin in [
        [0., 0., 0.],
        [65_536., -32_768., 8_192.],
        [-65_536., 32_768., -8_192.],
    ] {
        let input = controls.map(|p| {
            [
                p[0] + origin[0] * p[3],
                p[1] + origin[1] * p[3],
                p[2] + origin[2] * p[3],
                p[3],
            ]
        });
        let got = certified_length(input, [0.125, 0.875], active, 1e-9, 8192, &|| false).unwrap();
        assert!(
            (got - want).abs() < 5.1e-10,
            "{origin:?}: {got:.16} vs {want:.16}"
        );
    }
}

#[cfg(test)]
#[test]
fn admitted_reverse_circle_on_a_short_knot_basis_has_known_length() {
    let a = 2f64.powi(-19);
    let controls = [
        [125., 0., 0., 5.],
        [100. * a, 75. * a, 0., 4. * a],
        [35. * a * a, 120. * a * a, 0., 5. * a * a],
    ];
    let span = 2f64.powi(-18);
    let basis = [1. - span, 1.];
    let native = [1. - a * span, 1. - a * span / 16.];
    let got = certified_length(controls, basis, native, 1e-9, 8192, &|| false).unwrap();
    assert!((got - 14.302_587_777_974_363).abs() < 5.1e-10, "{got:.17}");
}
