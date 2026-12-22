use nodes::robust_geometry::{SignMethod, orient2d, orient3d};
use std::cmp::Ordering;
use std::hint::black_box;
use std::time::Instant;

fn det2(a: [i128; 3], b: [i128; 3], c: [i128; 3]) -> Ordering {
    ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).cmp(&0)
}

fn det3(a: [i128; 3], b: [i128; 3], c: [i128; 3], d: [i128; 3]) -> Ordering {
    let u: [i128; 3] = std::array::from_fn(|i| b[i] - a[i]);
    let v: [i128; 3] = std::array::from_fn(|i| c[i] - a[i]);
    let w: [i128; 3] = std::array::from_fn(|i| d[i] - a[i]);
    (u[0] * (v[1] * w[2] - v[2] * w[1])
        + u[1] * (v[2] * w[0] - v[0] * w[2])
        + u[2] * (v[0] * w[1] - v[1] * w[0]))
        .cmp(&0)
}

type Case = ([[f64; 3]; 4], Ordering, Ordering);

fn cases(count: usize) -> Vec<Case> {
    let mut state = 83_u64;
    let mut point = || -> [i128; 3] {
        std::array::from_fn(|_| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            i128::from((state >> 32) % 2001) - 1000
        })
    };
    (0..count)
        .map(|i| {
            let (a, b, mut c, mut d) = (point(), point(), point(), point());
            if i % 8 == 0 {
                c = b;
            }
            if i % 8 == 1 {
                d = std::array::from_fn(|j| b[j] + c[j] - a[j]);
            }
            let scale = [1., 2_f64.powi(-400), 2_f64.powi(400), 2_f64.powi(30)][i % 4];
            let offset = if i % 4 == 3 { 2_f64.powi(45) } else { 0. };
            // Integer fixtures and dyadic transforms are exactly representable.
            let p = |x: [i128; 3]| x.map(|v| (v as f64 + offset) * scale);
            ([p(a), p(b), p(c), p(d)], det2(a, b, c), det3(a, b, c, d))
        })
        .collect()
}

fn check(cases: &[Case]) -> usize {
    let mut exact = 0;
    for &([a, b, c, d], want2, want3) in cases {
        let xy = |p: [f64; 3]| [p[0], p[1]];
        let s2 = black_box(orient2d(xy(a), xy(b), xy(c))).unwrap();
        let s3 = black_box(orient3d(a, b, c, d)).unwrap();
        assert_eq!(s2.sign, want2);
        assert_eq!(s3.sign, want3);
        exact += usize::from(s2.method != SignMethod::IntervalFilter);
        exact += usize::from(s3.method != SignMethod::IntervalFilter);
    }
    exact
}

#[test]
fn spatial_predicate_independent_oracle() {
    check(&cases(4096));
    let n = 134_217_728.;
    assert_eq!(
        orient2d([0., 0.], [n, n - 1.], [n + 1., n]).unwrap().sign,
        Ordering::Greater
    );
    assert!(orient3d([0.; 3], [1.; 3], [2.; 3], [f64::INFINITY; 3]).is_none());
}

#[test]
#[ignore = "release benchmark"]
fn spatial_predicate_release_benchmark() {
    let cases = cases(16_384);
    let exact = check(&cases);
    let mut samples = Vec::new();
    for _ in 0..11 {
        let time = Instant::now();
        assert_eq!(check(black_box(&cases)), exact);
        samples.push(time.elapsed().as_secs_f64());
    }
    samples.sort_by(f64::total_cmp);
    println!(
        "predicates_per_sample={} exact_fallbacks={} samples={} p50_s={:.9} p95_s={:.9} all_s={samples:?}",
        cases.len() * 2,
        exact,
        samples.len(),
        samples[5],
        samples[10]
    );
}
