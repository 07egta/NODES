//! The same cubic-by-quadratic ribbon surfaces as the Grasshopper Loom definition,
//! sampled into closed, thin meshes for the native NODES pipeline.
use crate::model::Mesh;
use std::f64::consts::{PI, TAU};

type Point = [f64; 3];

fn add(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}
fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
fn scale(a: Point, factor: f64) -> Point {
    a.map(|value| value * factor)
}
fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn normal(a: Point, b: Point) -> Point {
    let n = cross(a, b);
    let length = n.iter().map(|v| v * v).sum::<f64>().sqrt();
    scale(n, 1. / length.max(1e-15))
}

// Seed stream adapted from IronPython's MIT-licensed RandomGen implementation.
// See licenses/ironpython-random.txt. Byte assembly matches IronPython 2's
// random(), keeping these forms in sync with the Rhino Grasshopper definition.
struct SeedStream {
    state: [i64; 56],
    index: usize,
    partner: usize,
}
impl SeedStream {
    fn new(seed: u32) -> Self {
        let mut state = [0i64; 56];
        let mut previous = 161803398 - seed as i64;
        let mut next = 1;
        state[55] = previous;
        for i in 1..55 {
            let index = (21 * i) % 55;
            state[index] = next;
            next = previous - next;
            if next < 0 {
                next += 2147483647;
            }
            previous = state[index];
        }
        for _ in 0..4 {
            for i in 1..56 {
                state[i] -= state[1 + (i + 30) % 55];
                if state[i] < 0 {
                    state[i] += 2147483647;
                }
            }
        }
        Self {
            state,
            index: 0,
            partner: 21,
        }
    }
    fn next_byte(&mut self) -> u8 {
        self.index = self.index % 55 + 1;
        self.partner = self.partner % 55 + 1;
        let mut value = self.state[self.index] - self.state[self.partner];
        if value == 2147483647 {
            value -= 1;
        }
        if value < 0 {
            value += 2147483647;
        }
        self.state[self.index] = value;
        value as u8
    }
    fn word(&mut self) -> u32 {
        u32::from_le_bytes(std::array::from_fn(|_| self.next_byte()))
    }
    fn fraction(&mut self) -> f64 {
        let hi = self.word() >> 5;
        let lo = self.word() >> 6;
        (hi as f64 * 67108864. + lo as f64) / 9007199254740992.
    }
}

struct Carrier {
    form: usize,
    angle: f64,
    phase: [f64; 3],
    lobes: f64,
    swell: f64,
}
impl Carrier {
    fn new(form: usize, twist: f64, seed: u32) -> Self {
        let mut rng = SeedStream::new(seed);
        let phase = std::array::from_fn(|_| TAU * rng.fraction());
        // IronPython's Python 2 choice uses int(random()*len(sequence)).
        let lobes = 3. + (rng.fraction() * 3.).floor();
        Self {
            form,
            angle: twist.to_radians(),
            phase,
            lobes,
            swell: 0.83 + 0.35 * rng.fraction(),
        }
    }
    fn at(&self, u: f64, v: f64) -> Point {
        let [p, q, r] = self.phase;
        match self.form {
            1 => {
                let t = TAU * u + self.angle * (v - 0.3) + 0.18 * (PI * v + p).sin();
                let petal = (self.lobes * t - 1.15 * v + p).cos();
                let radius = 6.8
                    + 1.3 * (TAU * v + 0.5).sin()
                    + 10.7 * v * v
                    + self.swell * (0.60 + 2.30 * v * v) * petal
                    + 0.53 * (2. * t + q).sin();
                [
                    radius * t.cos() + 1.8 * (PI * v + q).sin() * v,
                    radius * t.sin() + 1.65 * (PI * v + p).cos() * v,
                    25. * v + 4.5 * v * v * petal + 1.65 * v * (2. * t + r).sin(),
                ]
            }
            2 => {
                let a = 2. * u - 1.;
                let b = 2. * v - 1.;
                let t = 0.30 * self.angle * (0.55 * a + 0.80 * b);
                let x = 19. * a * (1. - 0.17 * b * b) + 1.8 * (PI * b + p).sin();
                let y = 15. * b * (1. - 0.11 * a * a) + 1.25 * (PI * a + q).sin();
                let z = 11.
                    + 9.8 * a * b
                    + 4.4 * (PI * (a + 0.31 * b) + p).sin()
                    + 4. * (PI * (0.42 * a - b) + q).cos()
                    + 2. * (2.3 * b + r).sin() * a * a;
                [x * t.cos() - y * t.sin(), x * t.sin() + y * t.cos(), z]
            }
            _ => {
                let t = TAU * u;
                let b = TAU * v + self.angle * (t + p).sin() + 1.05 * (2. * t + q).sin();
                let section = 4.1 + 1.15 * (3. * t + p).cos();
                let center = 13.4 + 2.25 * (2. * t + q).sin() + 0.80 * (self.lobes * t + r).cos();
                let radial = center + section * (1. + 0.11 * (3. * b + t).cos()) * b.cos();
                let y = radial * t.sin();
                let z =
                    2.9 * (3. * t + r).sin() + section * (1.05 + 0.19 * (t + p).cos()) * b.sin();
                [
                    radial * t.cos(),
                    0.48 * y - 0.87727 * z,
                    19. + 0.87727 * y + 0.48 * z,
                ]
            }
        }
    }
}

struct Ribbon {
    control: Vec<[Point; 3]>,
    knots: Vec<f64>,
    closed: bool,
}
impl Ribbon {
    fn new(
        field: &Carrier,
        warp: bool,
        index: usize,
        across: usize,
        crosses: usize,
        opening: f64,
        amplitude: f64,
    ) -> Self {
        let closed = field.form == 3 || (field.form == 1 && !warp);
        let steps = 6 * crosses;
        let rows = steps + if closed { 3 } else { 1 };
        let phase = if index.is_multiple_of(2) == warp {
            1.
        } else {
            -1.
        };
        let mut control = Vec::with_capacity(rows);
        for row in 0..rows {
            let along = (if closed { row % steps } else { row }) as f64 / steps as f64;
            let lift = amplitude * phase * (PI * (crosses as f64 * along - 0.5)).cos();
            let points = std::array::from_fn(|col| {
                let side = if warp {
                    0.5 - col as f64 * 0.5
                } else {
                    col as f64 * 0.5 - 0.5
                };
                let lateral = (index as f64 + 0.5 + side * (1. - opening)) / across as f64;
                let (u, v) = if warp {
                    (lateral, along)
                } else {
                    (along, lateral)
                };
                let at = field.at(u, v);
                let n = normal(
                    sub(field.at(u + 0.00008, v), at),
                    sub(field.at(u, v + 0.00008), at),
                );
                add(at, scale(n, lift + if col == 1 { 0.06 } else { 0. }))
            });
            control.push(points);
        }
        let knots = (0..rows + 4)
            .map(|i| {
                if closed {
                    i as f64 - 3.
                } else {
                    (i as f64 - 3.).clamp(0., (rows - 3) as f64)
                }
            })
            .collect();
        Self {
            control,
            knots,
            closed,
        }
    }

    fn at(&self, along: f64, across: f64) -> Point {
        // Local de Boor evaluation in the cubic direction and a quadratic
        // Bezier blend across the strip, matching the Rhino control net.
        let rows = self.control.len();
        let t = self.knots[3] + along * (self.knots[rows] - self.knots[3]);
        let span = (3..rows)
            .find(|&i| t < self.knots[i + 1])
            .unwrap_or(rows - 1);
        let weights = [
            (1. - across).powi(2),
            2. * across * (1. - across),
            across.powi(2),
        ];
        let mut points: [Point; 4] = std::array::from_fn(|i| {
            let row = &self.control[span - 3 + i];
            std::array::from_fn(|axis| (0..3).map(|j| row[j][axis] * weights[j]).sum())
        });
        for level in 1..=3 {
            for j in (level..=3).rev() {
                let k = span - 3 + j;
                let alpha = (t - self.knots[k]) / (self.knots[k + 4 - level] - self.knots[k]);
                points[j] = add(scale(points[j - 1], 1. - alpha), scale(points[j], alpha));
            }
        }
        points[3]
    }

    fn append_mesh(
        &self,
        mesh: &mut Mesh,
        steps: usize,
        cancel: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        let rows = steps + usize::from(!self.closed);
        let mut points = Vec::with_capacity(rows * 3);
        let mut normals = Vec::with_capacity(rows * 3);
        for i in 0..rows {
            if i % 16 == 0 && cancel() {
                return Err("計算を停止しました。".into());
            }
            let u = i as f64 / steps as f64;
            let before = if self.closed {
                (u - 0.0001).rem_euclid(1.)
            } else {
                (u - 0.0001).max(0.)
            };
            let after = if self.closed {
                (u + 0.0001).rem_euclid(1.)
            } else {
                (u + 0.0001).min(1.)
            };
            for j in 0..3 {
                let v = j as f64 * 0.5;
                points.push(self.at(u, v));
                normals.push(normal(
                    sub(self.at(after, v), self.at(before, v)),
                    sub(
                        self.at(u, (v + 0.0001).min(1.)),
                        self.at(u, (v - 0.0001).max(0.)),
                    ),
                ));
            }
        }
        let base = mesh.vertices.len() as u32;
        let layer = points.len() as u32;
        for direction in [-1., 1.] {
            mesh.vertices.extend(
                points
                    .iter()
                    .zip(&normals)
                    .map(|(&p, &n)| add(p, scale(n, direction * 0.05))),
            );
        }
        let first_triangle = mesh.triangles.len();
        let mut quad = |a, b, c, d| {
            mesh.triangles.push([base + a, base + b, base + c]);
            mesh.triangles.push([base + a, base + c, base + d]);
        };
        for i in 0..steps {
            let a = (i * 3) as u32;
            let b = (((i + 1) % rows) * 3) as u32;
            for j in 0..2 {
                quad(a + j, b + j, b + j + 1, a + j + 1);
                quad(
                    a + j + layer,
                    a + j + 1 + layer,
                    b + j + 1 + layer,
                    b + j + layer,
                );
            }
            quad(a, a + layer, b + layer, b);
            quad(a + 2, b + 2, b + 2 + layer, a + 2 + layer);
        }
        if !self.closed {
            let last = ((rows - 1) * 3) as u32;
            for j in 0..2 {
                quad(j, j + 1, j + 1 + layer, j + layer);
                quad(
                    last + j,
                    last + j + layer,
                    last + j + 1 + layer,
                    last + j + 1,
                );
            }
        }
        // Each disconnected ribbon must have a consistent outward orientation.
        let signed_volume: f64 = mesh.triangles[first_triangle..]
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| mesh.vertices[i as usize]);
                let n = cross(b, c);
                a.iter().zip(n).map(|(a, b)| a * b).sum::<f64>()
            })
            .sum();
        if signed_volume < 0. {
            for triangle in &mut mesh.triangles[first_triangle..] {
                triangle.swap(1, 2);
            }
        }
        Ok(())
    }
}

pub(crate) fn generate(
    form: usize,
    pairs: usize,
    twist: f64,
    opening: f64,
    seed: u32,
    family: usize,
    cancel: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    // Files and upstream nodes can reach the evaluator with values far outside
    // the editor ranges, so bound every input that divides or drives a loop.
    if !(1..=3).contains(&form) {
        return Err(
            "形は 1（花器）、2（シェル）、3（リング）のいずれかを指定してください。".into(),
        );
    }
    if !(1..=64).contains(&pairs) {
        return Err("帯の組数は 1 から 64 の範囲で指定してください。".into());
    }
    if !twist.is_finite() {
        return Err("ねじりは有限の数値で指定してください。".into());
    }
    if !opening.is_finite() {
        return Err("開口は有限の数値で指定してください。".into());
    }
    let field = Carrier::new(form, twist, seed);
    let warp = family == 0;
    let warp_count = if form == 2 { 2 * pairs } else { 4 * pairs };
    let weft_count = 2 * pairs;
    let (across, crosses) = if warp {
        (warp_count, weft_count)
    } else {
        (weft_count, warp_count)
    };
    let amplitude = (if form == 2 { 0.32 } else { 0.24 }) * 7. / pairs as f64;
    let mut mesh = Mesh::default();
    for index in 0..across {
        if cancel() {
            return Err("計算を停止しました。".into());
        }
        let strip = Ribbon::new(&field, warp, index, across, crosses, opening, amplitude);
        strip.append_mesh(&mut mesh, 3 * crosses, cancel)?;
    }
    Ok(mesh)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn expensive_ribbon_work_cooperates_with_cancellation() {
        let calls = std::cell::Cell::new(0);
        let stop = || {
            calls.set(calls.get() + 1);
            calls.get() > 4
        };
        assert!(
            generate(3, 10, 140., 0.22, 999, 0, &stop)
                .unwrap_err()
                .contains("停止")
        );
        assert!(calls.get() < 10);
    }

    #[test]
    fn hostile_inputs_return_bounded_errors_without_panicking() {
        let never = || false;
        for (form, pairs, twist, opening) in [
            (0, 7, 61., 0.43),
            (99, 7, 61., 0.43),
            (1, 0, 61., 0.43),
            (1, usize::MAX, 61., 0.43),
            (1, 65, 61., 0.43),
            (1, 7, f64::NAN, 0.43),
            (1, 7, f64::INFINITY, 0.43),
            (1, 7, 61., f64::NAN),
            (1, 7, 61., f64::NEG_INFINITY),
        ] {
            let result = generate(form, pairs, twist, opening, 17, 0, &never);
            let message = result.expect_err("hostile input must be rejected");
            assert!(!message.is_empty(), "{form} {pairs} {twist} {opening}");
        }
    }
}
