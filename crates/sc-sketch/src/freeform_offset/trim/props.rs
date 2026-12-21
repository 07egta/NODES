//! Property tests: random free-form curves and chains, offset by random distances, checked
//! against the source by dense sampling and refined closest points (independent of the code
//! under test). Every output point must lie at the offset distance, and every point of the
//! plain offset that no source point is nearer to than the distance (the trimmed parallel
//! boundary) must be covered by the output.
use super::*;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }
}

/// Distance from `p` to the source: dense samples, then a golden-section refinement round
/// the best few samples.
pub(super) fn closest(source: &[Seg2], p: Vec2) -> f64 {
    const N: usize = 160;
    let mut per: Vec<(f64, usize, usize)> = Vec::with_capacity(source.len());
    for (k, s) in source.iter().enumerate() {
        let mut best = (f64::INFINITY, k, 0);
        for j in 0..=N {
            let d = s.point_at(j as f64 / N as f64).dist(p);
            if d < best.0 {
                best = (d, k, j);
            }
        }
        per.push(best);
    }
    per.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut found = f64::INFINITY;
    for &(d, k, j) in per.iter().take(4) {
        found = found.min(d);
        let s = &source[k];
        // A wider bracket than one sample step, so a minimum between samples is inside it.
        let (mut lo, mut hi) = (((j as f64 - 2.0) / N as f64).max(0.0), ((j as f64 + 2.0) / N as f64).min(1.0));
        let g = 0.5 * (5f64.sqrt() - 1.0);
        for _ in 0..60 {
            let (a, b) = (hi - g * (hi - lo), lo + g * (hi - lo));
            if s.point_at(a).dist(p) < s.point_at(b).dist(p) {
                hi = b;
            } else {
                lo = a;
            }
        }
        found = found.min(s.point_at(0.5 * (lo + hi)).dist(p));
    }
    found
}

/// Where the worst output point is, for diagnostics.
pub(super) fn worst_point(sk: &Sketch, source: &[Seg2], curves: &[usize], d: f64) -> (f64, Vec2, usize, String) {
    let mut worst = (0.0, Vec2::new(0.0, 0.0), 0, String::new());
    for c in curves {
        for seg in sk.exact_pieces(*c) {
            for j in 0..=64 {
                let p = seg.point_at(j as f64 / 64.0);
                let e = (closest(source, p) - d.abs()).abs();
                if e > worst.0 {
                    worst = (e, p, *c, format!("{:?}", sk.curves[*c].kind));
                }
            }
        }
    }
    worst
}

pub(super) struct Report {
    /// Largest |distance to source - |d|| over the output.
    pub worst_distance: f64,
    /// Largest distance from a kept plain-offset point to the output.
    pub worst_coverage: f64,
    /// Largest gap between output ends that should meet (closed results).
    pub worst_gap: f64,
}

/// Measure an offset result. `plain` maps a source sample to its plain offset point.
pub(super) fn measure(sk: &Sketch, source: &[Seg2], curves: &[usize], d: f64, closed: bool) -> Report {
    let out: Vec<Seg2> = curves.iter().flat_map(|c| sk.exact_pieces(*c)).collect();
    let mut worst_distance = 0.0f64;
    for seg in &out {
        for j in 0..=64 {
            let p = seg.point_at(j as f64 / 64.0);
            worst_distance = worst_distance.max((closest(source, p) - d.abs()).abs());
        }
    }
    let mut worst_coverage = 0.0f64;
    for seg in source {
        for j in 0..=48 {
            let t = j as f64 / 48.0;
            let Some(n) = seg.derivative(t).normalized() else { continue };
            let q = seg.point_at(t) + n.perp() * d;
            // Only points of the trimmed boundary (with a margin, so points at a trim corner
            // whose position the fit tolerance moves are not counted).
            if closest(source, q) < d.abs() - 1e-4 {
                continue;
            }
            worst_coverage = worst_coverage.max(closest(&out, q));
        }
    }
    let mut worst_gap = 0.0f64;
    if closed {
        let ends: Vec<Vec2> = curves
            .iter()
            .flat_map(|c| {
                let s = sk.exact_pieces(*c);
                [s.first().map(Seg2::start), s.last().map(Seg2::end)]
            })
            .flatten()
            .collect();
        for e in &ends {
            let mut others: Vec<f64> = ends.iter().map(|f| f.dist(*e)).collect();
            others.sort_by(f64::total_cmp);
            // The nearest other end (the first entry is the end itself).
            worst_gap = worst_gap.max(others.get(1).copied().unwrap_or(f64::INFINITY));
        }
    }
    Report { worst_distance, worst_coverage, worst_gap }
}

fn blob(rng: &mut Rng) -> (Sketch, usize) {
    let n = 5 + (rng.next() * 7.0) as usize;
    let mut sk = Sketch::new();
    let pts = (0..n)
        .map(|i| {
            let a = std::f64::consts::TAU * (i as f64 + rng.range(-0.3, 0.3)) / n as f64;
            let r = 20.0 * rng.range(0.45, 1.3);
            sk.add_point(Vec2::new(r * a.cos(), r * a.sin()), None).unwrap()
        })
        .collect::<Vec<usize>>();
    let mut pts = pts;
    // A periodic spline repeats its first node at the end.
    pts.push(pts[0]);
    let c = sk.add_curve(CurveKind::Spline { pts, control: false, degree: 3, periodic: true }, None).unwrap();
    (sk, c)
}

fn wiggle(rng: &mut Rng) -> (Sketch, usize) {
    let n = 3 + (rng.next() * 6.0) as usize;
    let mut sk = Sketch::new();
    let mut p = Vec2::new(0.0, 0.0);
    let mut heading: f64 = 0.0;
    let mut pts = Vec::new();
    for _ in 0..n {
        pts.push(sk.add_point(p, None).unwrap());
        heading += rng.range(-1.6, 1.6);
        p += Vec2::new(heading.cos(), heading.sin()) * rng.range(4.0, 14.0);
    }
    let c = sk.add_curve(CurveKind::Spline { pts, control: false, degree: 3, periodic: false }, None).unwrap();
    (sk, c)
}

fn corner_chain(rng: &mut Rng) -> (Sketch, Vec<(usize, bool)>) {
    let n = 3 + (rng.next() * 4.0) as usize;
    let corners: Vec<Vec2> = (0..n)
        .map(|i| {
            let a = std::f64::consts::TAU * (i as f64 + rng.range(-0.2, 0.2)) / n as f64;
            let r = 20.0 * rng.range(0.6, 1.2);
            Vec2::new(r * a.cos(), r * a.sin())
        })
        .collect();
    let mut sk = Sketch::new();
    let ids: Vec<usize> = corners.iter().map(|p| sk.add_point(*p, None).unwrap()).collect();
    let mut order = Vec::new();
    for i in 0..n {
        let (a, b) = (corners[i], corners[(i + 1) % n]);
        let side = (b - a).perp();
        let h1 = a + (b - a) * 0.3 + side * rng.range(-0.4, 0.4);
        let h2 = a + (b - a) * 0.7 + side * rng.range(-0.4, 0.4);
        let mid = [h1, h2].map(|p| sk.add_point(p, None).unwrap());
        let c = sk
            .add_curve(CurveKind::Spline { pts: vec![ids[i], mid[0], mid[1], ids[(i + 1) % n]], control: true, degree: 3, periodic: false }, None)
            .unwrap();
        order.push((c, true));
    }
    (sk, order)
}

/// Is the source free of self-crossings (by a dense polyline)? An offset of a crossing
/// source is not defined, so such random sources are skipped.
fn simple(source: &[Seg2], closed: bool) -> bool {
    let pts: Vec<Vec2> = source.iter().flat_map(|s| (0..64).map(move |j| s.point_at(j as f64 / 64.0))).chain(source.last().map(Seg2::end)).collect();
    let n = pts.len() - 1;
    for i in 0..n {
        for j in i + 2..n {
            if closed && i == 0 && j + 1 == n {
                continue;
            }
            if segment_crossing(pts[i], pts[i + 1], pts[j], pts[j + 1]).is_some() {
                return false;
            }
        }
    }
    true
}

#[derive(Default)]
struct Tally {
    cases: usize,
    ok: usize,
    worst_distance: f64,
    worst_coverage: f64,
    worst_gap: f64,
    failures: Vec<String>,
}

impl Tally {
    fn add(&mut self, label: String, r: Report) {
        self.ok += 1;
        self.worst_distance = self.worst_distance.max(r.worst_distance);
        self.worst_coverage = self.worst_coverage.max(r.worst_coverage);
        self.worst_gap = self.worst_gap.max(r.worst_gap);
        if r.worst_distance > OFFSET_TOLERANCE || r.worst_coverage > OFFSET_TOLERANCE || r.worst_gap > 1e-9 {
            self.failures.push(format!("{label}: distance {:.3e} coverage {:.3e} gap {:.3e}", r.worst_distance, r.worst_coverage, r.worst_gap));
        }
    }
    fn finish(&self, name: &str) {
        eprintln!(
            "{name}: {}/{} succeeded, worst distance error {:.3e}, worst coverage {:.3e}, worst gap {:.3e}",
            self.ok, self.cases, self.worst_distance, self.worst_coverage, self.worst_gap
        );
        assert!(self.failures.is_empty(), "{name}:\n{}", self.failures.join("\n"));
    }
}

fn check(tally: &mut Tally, label: String, sk: &Sketch, source: &[Seg2], curves: &[usize], d: f64, closed: bool) {
    let r = measure(sk, source, curves, d, closed);
    let label = if r.worst_distance > OFFSET_TOLERANCE {
        let (e, p, c, kind) = worst_point(sk, source, curves, d);
        format!("{label} [worst {e:.3e} at {p:?} on curve {c} of {}: {kind}]", curves.len())
    } else {
        label
    };
    tally.add(label, r);
}

const DISTANCES: [f64; 8] = [0.5, -0.5, 2.0, -2.0, 4.5, -4.5, 9.0, -9.0];

#[test]
fn random_closed_splines_offset_at_the_distance_and_cover_the_boundary() {
    let mut rng = Rng(0x0FF5E7);
    let mut tally = Tally::default();
    for case in 0..12 {
        let (sk, c) = blob(&mut rng);
        let Some(source) = sk.exact_segs(c) else { continue };
        if !simple(&source, true) {
            continue;
        }
        for d in DISTANCES {
            tally.cases += 1;
            let mut out = sk.clone();
            let Ok(result) = out.offset_freeform(c, true, d) else { continue };
            let curves = match result {
                FreeformOffsetOutput::Linked(i) => vec![i],
                FreeformOffsetOutput::Unlinked(v) => v,
            };
            check(&mut tally, format!("blob {case} d={d}"), &out, &source, &curves, d, true);
        }
    }
    tally.finish("closed splines");
}

#[test]
fn random_open_splines_offset_at_the_distance_and_cover_the_boundary() {
    let mut rng = Rng(0x5EED);
    let mut tally = Tally::default();
    let mut linked = 0usize;
    for case in 0..12 {
        let (sk, c) = wiggle(&mut rng);
        let Some(source) = sk.exact_segs(c) else { continue };
        if !simple(&source, false) {
            continue;
        }
        for d in DISTANCES {
            tally.cases += 1;
            let mut out = sk.clone();
            let Ok(result) = out.offset_freeform(c, true, d) else { continue };
            // A linked offset of an open curve is the plain normal offset, which has no round
            // caps at its ends; it must still keep the distance everywhere (an end that would
            // pass nearer another part of the source is trimmed or refused).
            let curves = match result {
                FreeformOffsetOutput::Linked(i) => {
                    linked += 1;
                    vec![i]
                }
                FreeformOffsetOutput::Unlinked(v) => v,
            };
            check(&mut tally, format!("wiggle {case} d={d}"), &out, &source, &curves, d, false);
        }
    }
    eprintln!("open splines: {linked} linked results");
    tally.finish("open splines");
}

#[test]
fn random_cornered_chains_offset_at_the_distance_and_cover_the_boundary() {
    let mut rng = Rng(0xC0FFEE);
    let mut tally = Tally::default();
    for case in 0..10 {
        let (sk, order) = corner_chain(&mut rng);
        let source: Vec<Seg2> = order.iter().flat_map(|(c, _)| sk.exact_segs(*c).unwrap()).collect();
        if !simple(&source, true) {
            continue;
        }
        for d in DISTANCES {
            tally.cases += 1;
            let mut out = sk.clone();
            let Ok(curves) = out.offset_freeform_chain(&order, d) else { continue };
            check(&mut tally, format!("chain {case} d={d}"), &out, &source, &curves, d, true);
        }
    }
    tally.finish("cornered chains");
}

/// Found by the random open splines: a 9 mm offset over a bend of about 6 mm radius folds
/// near the curve's open end and never crosses back. Newton stopped at two parameters a
/// hair either side of the fold's cusp and called it a crossing, and the result ended at
/// that cusp, 2.6 mm nearer the source than asked. It must be refused or be right.
#[test]
fn a_fold_tip_is_not_a_crossing() {
    let mut rng = Rng(0x5EED);
    let mut case = None;
    for _ in 0..9 {
        case = Some(wiggle(&mut rng));
    }
    let (sk, c) = case.unwrap();
    let source = sk.exact_segs(c).unwrap();
    let mut out = sk.clone();
    match out.offset_freeform(c, true, 9.0) {
        Ok(FreeformOffsetOutput::Unlinked(curves)) => {
            let r = measure(&out, &source, &curves, 9.0, false);
            assert!(r.worst_distance <= OFFSET_TOLERANCE, "trimmed result is {} off the distance", r.worst_distance);
        }
        Ok(FreeformOffsetOutput::Linked(_)) => panic!("a folding offset cannot be linked"),
        Err(error) => assert_eq!(out, sk, "a refused offset leaves the sketch unchanged ({error})"),
    }
}

/// Found by the random open splines: offsets of 4.5 and 9 mm of this curve never cross
/// themselves, but near its free end they run into the round cap about the other end and
/// came up to 0.71 mm nearer the source than asked, as a linked offset. The plain offset is
/// not the offset there: it must be trimmed where it meets the cap (or refused).
#[test]
fn an_open_offset_is_trimmed_where_it_runs_into_an_end_cap() {
    let mut rng = Rng(0x5EED);
    let mut case = None;
    for _ in 0..10 {
        case = Some(wiggle(&mut rng));
    }
    let (sk, c) = case.unwrap();
    let source = sk.exact_segs(c).unwrap();
    for d in [4.5, 9.0] {
        let mut linked = sk.clone();
        assert!(linked.add_freeform_offset(c, true, d).is_err(), "d={d}: the plain offset is not at the distance, so it cannot be linked");
        assert_eq!(linked, sk, "a refused linked offset leaves the sketch unchanged");
        let mut out = sk.clone();
        let FreeformOffsetOutput::Unlinked(curves) = out.offset_freeform(c, true, d).unwrap() else {
            panic!("d={d}: the offset must be trimmed, not linked");
        };
        let r = measure(&out, &source, &curves, d, false);
        assert!(r.worst_distance <= OFFSET_TOLERANCE, "d={d}: trimmed result is {} off the distance", r.worst_distance);
        assert!(r.worst_coverage <= OFFSET_TOLERANCE, "d={d}: trimmed result misses {} of its boundary", r.worst_coverage);
    }
}

// The nearness test and the sampling are sped up (a box tree over runs of samples, squared
// lengths for the clear cases, each sample direction taken once). These are the plain forms
// they replace, kept here to check that the fast ones give the same answers: the same
// samples bit for bit and the same verdict for every point, so the same offsets.

/// The plain sampling: every interval's directions evaluated afresh.
fn plain_samples(raw: &Raw) -> Vec<f64> {
    let per = (MAX_SAMPLES / 4 / raw.pieces.len().max(1)).clamp(16, 512);
    let mut out = Vec::new();
    let direction = |u: f64| raw.velocity(u).ok().and_then(Vec2::normalized);
    let mut budget = MAX_SAMPLES;
    for j in 0..raw.pieces.len() * per {
        let (a, b) = (j as f64 / per as f64, (j + 1) as f64 / per as f64);
        out.push(a);
        let mut stack = vec![(a, b, 0u8)];
        while let Some((lo, hi, depth)) = stack.pop() {
            let turn = match (direction(lo), direction(hi)) {
                (Some(p), Some(q)) => p.cross(q).atan2(p.dot(q)).abs(),
                _ => f64::INFINITY,
            };
            if turn <= 0.35 || depth >= 16 || budget == 0 {
                if lo > a {
                    out.push(lo);
                }
                continue;
            }
            budget -= 1;
            let mid = (lo + hi) / 2.0;
            stack.push((mid, hi, depth + 1));
            stack.push((lo, mid, depth + 1));
        }
    }
    out.push(raw.span());
    out.dedup();
    out
}

/// The plain nearness test: every sample, exact lengths.
fn plain_nearer(raw: &Raw, us: &[f64], src: &[Vec2], q: Vec2) -> Result<bool> {
    let spacing = src.windows(2).map(|w| w[0].dist(w[1])).fold(0.0_f64, f64::max);
    let limit = raw.d.abs() * (1.0 - 1e-9) - 1e-12;
    let at = |i: usize| src.get(i).map_or(f64::INFINITY, |p| p.dist(q));
    let on_piece = |i: usize| us.get(i).and_then(|u| raw.locate(*u).ok()).is_some_and(|(p, _)| matches!(raw.pieces.get(p), Some(Src::Seg(_))));
    let mut candidates = Vec::new();
    for i in 0..src.len() {
        let here = at(i);
        if here < limit {
            return Ok(true);
        }
        let before = if i == 0 { f64::INFINITY } else { at(i - 1) };
        if here < raw.d.abs() + spacing && here <= before && here <= at(i + 1) && on_piece(i) {
            candidates.push((here, i));
        }
    }
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
    candidates.truncate(64);
    for (_, i) in candidates {
        let (piece, t0) = raw.locate(us[i])?;
        let mut starts = vec![(piece, t0)];
        if t0 == 0.0 {
            if piece > 0 {
                starts.push((piece - 1, 1.0));
            } else if raw.closed {
                starts.push((raw.pieces.len() - 1, 1.0));
            }
        }
        for (piece, mut t) in starts {
            let Some(Src::Seg(seg)) = raw.pieces.get(piece) else { continue };
            for _ in 0..40 {
                let d = seg.derivatives(t, 2).ok_or_else(|| bad("nonfinite offset derivative"))?;
                let (v, a) = (d[0], d[1]);
                let h = seg.point_at(t) - q;
                let (f, df) = (h.dot(v), v.dot(v) + h.dot(a));
                if !(df.abs() > 1e-300) {
                    break;
                }
                let next = (t - f / df).clamp(0.0, 1.0);
                if (next - t).abs() < 1e-15 {
                    t = next;
                    break;
                }
                t = next;
            }
            if seg.point_at(t).dist(q) < limit {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// An open spline that curls tightly at one or both ends: short end steps turning by up to
/// about 150°, so the offsets there fold, run into the end caps or come back across the curve.
fn hook(rng: &mut Rng) -> (Sketch, usize) {
    let n = 4 + (rng.next() * 5.0) as usize;
    let curl = [rng.next() < 0.7, rng.next() < 0.7];
    let mut sk = Sketch::new();
    let mut p = Vec2::new(0.0, 0.0);
    let mut heading: f64 = 0.0;
    let mut pts = Vec::new();
    for i in 0..n {
        pts.push(sk.add_point(p, None).unwrap());
        let end = (i == 0 && curl[0]) || (i + 2 >= n && curl[1]);
        let (turn, step) = if end {
            (rng.range(1.2, 2.6) * if rng.next() < 0.5 { -1.0 } else { 1.0 }, rng.range(0.6, 2.5))
        } else {
            (rng.range(-1.0, 1.0), rng.range(4.0, 12.0))
        };
        heading += turn;
        p += Vec2::new(heading.cos(), heading.sin()) * step;
    }
    let c = sk.add_curve(CurveKind::Spline { pts, control: false, degree: 3, periodic: false }, None).unwrap();
    (sk, c)
}

/// Compare the fast sampling and nearness test with the plain ones on one plain offset: at
/// samples, at points between samples (where trimming bisects) and at points scattered
/// round the offset, nearer and farther than the distance.
fn same_verdicts(rng: &mut Rng, raw: &Raw, label: &str) -> usize {
    let us = samples(raw);
    let plain = plain_samples(raw);
    assert!(us.len() == plain.len() && us.iter().zip(&plain).all(|(a, b)| a.to_bits() == b.to_bits()), "{label}: samples differ");
    let src: Vec<Vec2> = us.iter().map(|u| raw.source(*u).unwrap()).collect();
    let index = NearIndex::new(raw, &src);
    let mut queries: Vec<Vec2> = us.iter().step_by(9).filter_map(|u| raw.point(*u).ok()).collect();
    for _ in 0..100 {
        let u = rng.range(0.0, raw.span());
        let Ok(p) = raw.point(u) else { continue };
        queries.push(p);
        let a = rng.range(0.0, std::f64::consts::TAU);
        queries.push(p + Vec2::new(a.cos(), a.sin()) * (raw.d.abs() * rng.range(0.0, 1.2)));
    }
    let mut nearer = 0;
    for q in queries {
        let (fast, slow) = (index.nearer(raw, &us, &src, q), plain_nearer(raw, &us, &src, q));
        match (&fast, &slow) {
            (Ok(a), Ok(b)) => assert_eq!(a, b, "{label}: verdict differs at {q:?}"),
            (Err(_), Err(_)) => {}
            _ => panic!("{label}: fast {fast:?} but plain {slow:?} at {q:?}"),
        }
        nearer += usize::from(slow.unwrap_or(false));
    }
    nearer
}

#[test]
fn fast_nearness_and_sampling_match_the_plain_forms() {
    let mut rng = Rng(0xFA57);
    let (mut cases, mut nearer) = (0, 0);
    for case in 0..6 {
        for (kind, (sk, c)) in [("wiggle", wiggle(&mut rng)), ("hook", hook(&mut rng)), ("blob", blob(&mut rng))] {
            for d in DISTANCES {
                let Ok(raw) = Raw::chain(&sk, &[(c, true)], d) else { continue };
                nearer += same_verdicts(&mut rng, &raw, &format!("{kind} {case} d={d}"));
                cases += 1;
            }
        }
        let (sk, order) = corner_chain(&mut rng);
        for d in DISTANCES {
            let Ok(raw) = Raw::chain(&sk, &order, d) else { continue };
            nearer += same_verdicts(&mut rng, &raw, &format!("chain {case} d={d}"));
            cases += 1;
        }
    }
    eprintln!("fast nearness: {cases} offsets, {nearer} nearer points, all verdicts the same");
    assert!(cases >= 150 && nearer > 1000, "the comparison must cover many offsets and nearer points ({cases}, {nearer})");
}

#[test]
fn random_hooked_open_splines_offset_at_the_distance_and_cover_the_boundary() {
    let mut rng = Rng(0x400C);
    let mut tally = Tally::default();
    let (mut linked, mut trimmed) = (0usize, 0usize);
    for case in 0..8 {
        let (sk, c) = hook(&mut rng);
        let Some(source) = sk.exact_segs(c) else { continue };
        if !simple(&source, false) {
            continue;
        }
        for d in DISTANCES {
            tally.cases += 1;
            let mut out = sk.clone();
            let Ok(result) = out.offset_freeform(c, true, d) else { continue };
            let curves = match result {
                FreeformOffsetOutput::Linked(i) => {
                    linked += 1;
                    vec![i]
                }
                FreeformOffsetOutput::Unlinked(v) => {
                    trimmed += 1;
                    v
                }
            };
            check(&mut tally, format!("hook {case} d={d}"), &out, &source, &curves, d, false);
        }
    }
    eprintln!("hooked splines: {linked} linked, {trimmed} trimmed");
    assert!(linked > 0 && trimmed > 0, "both kinds of result must be exercised");
    tally.finish("hooked open splines");
}
