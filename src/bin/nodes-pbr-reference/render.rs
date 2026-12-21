//! Opt-in, deterministic CPU reference renderer. Not a viewport backend.
use nodes::model::Mesh;
use nodes::visual_color::{linear_to_srgb, srgb_to_linear};
use serde::Deserialize;
use std::f64::consts::{PI, TAU};

type V = [f64; 3];
const MAX_TRIANGLES: usize = 4096;
const MAX_AXIS: usize = 2048;
const MAX_TESTS: u64 = 250_000_000;
const COORD_LIMIT: f64 = 1.0e6;

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SurfaceFactors {
    pub base_color: V,
    pub roughness: f64,
    pub metallic: f64,
    pub ior: f64,
    pub emission_color: V,
    pub emission_strength: f64,
}

impl Default for SurfaceFactors {
    fn default() -> Self {
        Self {
            base_color: [0.8; 3],
            roughness: 0.5,
            metallic: 0.0,
            ior: 1.5,
            emission_color: [0.0; 3],
            emission_strength: 0.0,
        }
    }
}

#[derive(Clone, Copy)]
struct Material {
    base: V,
    rough: f64,
    metal: f64,
    f0: V,
    emission: V,
}

fn range(x: f64, lo: f64, hi: f64) -> bool {
    x.is_finite() && (lo..=hi).contains(&x)
}

fn color_ok(rgb: V) -> bool {
    rgb.into_iter().all(|x| range(x, 0.0, 1.0))
}

fn coordinate_ok(p: V) -> bool {
    p.into_iter().all(|x| range(x, -COORD_LIMIT, COORD_LIMIT))
}

impl SurfaceFactors {
    pub fn validate(self) -> Result<(), String> {
        self.compile().map(|_| ())
    }

    fn compile(self) -> Result<Material, String> {
        if !color_ok(self.base_color)
            || !color_ok(self.emission_color)
            || !range(self.roughness, 0.0, 1.0)
            || !range(self.metallic, 0.0, 1.0)
            || !range(self.ior, 1.0, 4.0)
            || !range(self.emission_strength, 0.0, 1000.0)
        {
            return Err("Invalid or out-of-range PBR surface factors.".into());
        }
        let base = self.base_color.map(srgb_to_linear);
        let dielectric = ((self.ior - 1.0) / (self.ior + 1.0)).powi(2);
        Ok(Material {
            base,
            rough: self.roughness.max(0.045),
            metal: self.metallic,
            f0: base.map(|c| dielectric * (1.0 - self.metallic) + c * self.metallic),
            emission: scale(
                self.emission_color.map(srgb_to_linear),
                self.emission_strength,
            ),
        })
    }
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    pub width: usize,
    pub height: usize,
    pub samples: usize,
    pub eye: V,
    pub target: V,
    pub up: V,
    pub vertical_span: f64,
    pub toward_light: V,
    pub light_color: V,
    pub light_strength: f64,
    pub environment_color: V,
    pub environment_strength: f64,
    pub exposure_ev: f64,
    pub transparent: bool,
    pub indirect: bool,
    pub reflection: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            width: 320,
            height: 240,
            samples: 2,
            eye: [4.0, -6.0, 4.0],
            target: [0.0, 0.0, 0.5],
            up: [0.0, 0.0, 1.0],
            vertical_span: 4.5,
            toward_light: [-1.0, -2.0, 3.0],
            light_color: [1.0; 3],
            light_strength: 3.0,
            environment_color: [0.8, 0.9, 1.0],
            environment_strength: 0.15,
            exposure_ev: 0.0,
            transparent: false,
            indirect: true,
            reflection: true,
        }
    }
}

fn add(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] + b[i])
}

fn sub(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] - b[i])
}

fn scale(a: V, s: f64) -> V {
    a.map(|x| x * s)
}

fn mul(a: V, b: V) -> V {
    std::array::from_fn(|i| a[i] * b[i])
}

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(a: V) -> Option<V> {
    let length = dot(a, a).sqrt();
    (length.is_finite() && length > 1.0e-12).then(|| scale(a, length.recip()))
}

#[derive(Clone, Copy)]
struct Ray {
    origin: V,
    dir: V,
}

#[derive(Clone, Copy)]
struct Triangle {
    a: V,
    e1: V,
    e2: V,
    normal: V,
    area_twice: f64,
    material: Material,
}

#[derive(Default)]
pub struct Scene {
    triangles: Vec<Triangle>,
}

impl Scene {
    /// All positions are in the same explicit local coordinate system (mm for
    /// graph meshes). Validate before committing an entire mesh to the scene.
    pub fn add_mesh(&mut self, mesh: &Mesh, factors: SurfaceFactors) -> Result<(), String> {
        let material = factors.compile()?;
        if mesh.triangles.is_empty()
            || mesh.triangles.len() > MAX_TRIANGLES - self.triangles.len()
            || mesh.vertices.len() > MAX_TRIANGLES * 3
        {
            return Err("Empty mesh or reference triangle/vertex limit exceeded.".into());
        }
        if !mesh.vertices.iter().copied().all(coordinate_ok) {
            return Err("Mesh coordinates must be finite and within the local range.".into());
        }
        let mut staged = Vec::new();
        staged
            .try_reserve_exact(mesh.triangles.len())
            .map_err(|e| e.to_string())?;
        for indices in &mesh.triangles {
            let [a, b, c] = indices.map(|i| mesh.vertices.get(i as usize).copied());
            let (Some(a), Some(b), Some(c)) = (a, b, c) else {
                return Err("Invalid triangle index.".into());
            };
            let e1 = sub(b, a);
            let e2 = sub(c, a);
            let cross_product = cross(e1, e2);
            let normal = unit(cross_product).ok_or("Degenerate triangle.")?;
            staged.push(Triangle {
                a,
                e1,
                e2,
                normal,
                area_twice: dot(cross_product, cross_product).sqrt(),
                material,
            });
        }
        self.triangles
            .try_reserve_exact(staged.len())
            .map_err(|e| e.to_string())?;
        self.triangles.extend(staged);
        Ok(())
    }

    pub fn triangle_count(&self) -> usize {
        self.triangles.len()
    }

    pub fn scene_payload_bytes(&self) -> usize {
        self.triangles.capacity() * std::mem::size_of::<Triangle>()
    }

    fn hit(&self, ray: Ray, skip: Option<usize>) -> Option<Hit> {
        let mut nearest = f64::INFINITY;
        let mut hit = None;
        for (index, tri) in self.triangles.iter().enumerate() {
            if skip == Some(index) {
                continue;
            }
            let p = cross(ray.dir, tri.e2);
            let det = dot(tri.e1, p);
            if det.abs() <= 1.0e-12 * tri.area_twice {
                continue;
            }
            let offset = sub(ray.origin, tri.a);
            let u = dot(offset, p) / det;
            if !(0.0..=1.0).contains(&u) {
                continue;
            }
            let q = cross(offset, tri.e1);
            let v = dot(ray.dir, q) / det;
            if v < 0.0 || u + v > 1.0 {
                continue;
            }
            let t = dot(tri.e2, q) / det;
            if t > 1.0e-7 && t < nearest {
                nearest = t;
                let normal = if dot(tri.normal, ray.dir) > 0.0 {
                    scale(tri.normal, -1.0)
                } else {
                    tri.normal
                };
                hit = Some(Hit {
                    index,
                    position: add(ray.origin, scale(ray.dir, t)),
                    normal,
                    view: scale(ray.dir, -1.0),
                    material: tri.material,
                });
            }
        }
        hit
    }
}

#[derive(Clone, Copy)]
struct Hit {
    index: usize,
    position: V,
    normal: V,
    view: V,
    material: Material,
}

impl Hit {
    fn ray(self, dir: V) -> Ray {
        // Bounded local coordinates, scaled offset, skip the source triangle.
        let size = self.position.map(f64::abs).into_iter().fold(1.0, f64::max);
        let offset = (size * 1.0e-12).max(1.0e-7);
        Ray {
            origin: add(self.position, scale(self.normal, offset)),
            dir,
        }
    }
}

struct Setup {
    forward: V,
    right: V,
    up: V,
    light: V,
    light_rgb: V,
    environment: V,
}

impl Options {
    pub fn validate(self) -> Result<(), String> {
        self.setup(1).map(|_| ())
    }

    fn setup(self, triangles: usize) -> Result<Setup, String> {
        if self.width == 0
            || self.height == 0
            || self.width > MAX_AXIS
            || self.height > MAX_AXIS
            || !matches!(self.samples, 1 | 2 | 4)
            || !coordinate_ok(self.eye)
            || !coordinate_ok(self.target)
            || !coordinate_ok(self.up)
            || !coordinate_ok(self.toward_light)
            || !range(self.vertical_span, 1.0e-4, COORD_LIMIT)
            || !color_ok(self.light_color)
            || !color_ok(self.environment_color)
            || !range(self.light_strength, 0.0, 1000.0)
            || !range(self.environment_strength, 0.0, 1000.0)
            || !range(self.exposure_ev, -8.0, 8.0)
        {
            return Err("Invalid render options or reference image limit exceeded.".into());
        }
        // Primary + shadow + two scans per enabled bounce. Worst case, not
        // an estimate based on actual intersections or a wall-clock claim.
        let passes = 2 + 2 * u64::from(self.indirect) + 2 * u64::from(self.reflection);
        let tests = self.width as u64
            * self.height as u64
            * (self.samples * self.samples) as u64
            * triangles as u64
            * passes;
        if tests > MAX_TESTS {
            return Err(
                "Reference intersection work limit exceeded; reduce scene or samples.".into(),
            );
        }
        let forward = unit(sub(self.target, self.eye)).ok_or("Camera eye equals target.")?;
        let up_hint = unit(self.up).ok_or("Invalid camera up vector.")?;
        let right = unit(cross(forward, up_hint)).ok_or("Camera up is parallel to view.")?;
        Ok(Setup {
            forward,
            right,
            up: cross(right, forward),
            light: unit(self.toward_light).ok_or("Invalid direction to light.")?,
            light_rgb: scale(self.light_color.map(srgb_to_linear), self.light_strength),
            environment: scale(
                self.environment_color.map(srgb_to_linear),
                self.environment_strength,
            ),
        })
    }
}

fn fresnel(f0: V, cos: f64) -> V {
    f0.map(|f| f + (1.0 - f) * (1.0 - cos.clamp(0.0, 1.0)).powi(5))
}

fn ggx(hit: Hit, light: V) -> V {
    let n = hit.normal;
    let v = hit.view;
    let m = hit.material;
    let nl = dot(n, light).max(0.0);
    let nv = dot(n, v).max(0.0);
    if nl <= 1.0e-8 || nv <= 1.0e-8 {
        return [0.0; 3];
    }
    let Some(h) = unit(add(light, v)) else {
        return [0.0; 3];
    };
    let nh = dot(n, h).clamp(0.0, 1.0);
    let a2 = m.rough.powi(4);
    let d = a2 / (PI * (nh * nh * (a2 - 1.0) + 1.0).powi(2));
    let g1 = |x: f64| 2.0 * x / (x + (a2 + (1.0 - a2) * x * x).sqrt());
    let f = fresnel(m.f0, dot(v, h));
    let specular = scale(f, d * g1(nl) * g1(nv) / (4.0 * nl * nv));
    let diffuse = scale(mul(m.base, f.map(|c| 1.0 - c)), (1.0 - m.metal) / PI);
    scale(add(diffuse, specular), nl)
}

fn direct(scene: &Scene, hit: Hit, setup: &Setup) -> V {
    if dot(hit.normal, setup.light) <= 0.0
        || setup.light_rgb == [0.0; 3]
        || scene.hit(hit.ray(setup.light), Some(hit.index)).is_some()
    {
        [0.0; 3]
    } else {
        mul(ggx(hit, setup.light), setup.light_rgb)
    }
}

fn incoming(scene: &Scene, hit: Hit, dir: V, setup: &Setup) -> V {
    match scene.hit(hit.ray(dir), Some(hit.index)) {
        Some(other) => add(other.material.emission, direct(scene, other, setup)),
        None => setup.environment,
    }
}

// Fixed integer hash. No thread scheduling, time, OS RNG, or GPU dependency.
fn random(seed: u64) -> f64 {
    let mut x = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((x ^ (x >> 31)) >> 11) as f64 * (1.0 / 9007199254740992.0)
}

fn cosine_direction(n: V, seed: u64) -> V {
    let u = random(seed);
    let phi = TAU * random(seed ^ 0xa1b2_c3d4_e5f6_0718);
    let tangent_hint = if n[2].abs() < 0.9 {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let t = cross(tangent_hint, n);
    // The hint cannot be parallel to n by construction.
    let t = scale(t, dot(t, t).sqrt().recip());
    let b = cross(n, t);
    add(
        scale(n, (1.0 - u).sqrt()),
        add(
            scale(t, u.sqrt() * phi.cos()),
            scale(b, u.sqrt() * phi.sin()),
        ),
    )
}

fn shade(scene: &Scene, hit: Hit, setup: &Setup, options: Options, seed: u64) -> V {
    let m = hit.material;
    let mut result = add(m.emission, direct(scene, hit, setup));
    if options.indirect && m.metal < 1.0 {
        // One cosine-weighted Lambertian bounce. This omits secondary indirect
        // light, rough specular paths and BRDF importance sampling.
        let incoming = incoming(scene, hit, cosine_direction(hit.normal, seed), setup);
        let weight = scale(mul(m.base, m.f0.map(|x| 1.0 - x)), 1.0 - m.metal);
        result = add(result, mul(weight, incoming));
    }
    if options.reflection && m.rough < 1.0 {
        // Intentionally approximate single mirror ray with roughness fade;
        // not a GGX indirect integral or a physically exact glossy reflection.
        let nv = dot(hit.normal, hit.view).clamp(0.0, 1.0);
        let dir = sub(scale(hit.normal, 2.0 * nv), hit.view);
        let incoming = incoming(scene, hit, dir, setup);
        let weight = scale(fresnel(m.f0, nv), (1.0 - m.rough).powi(2));
        result = add(result, mul(weight, incoming));
    }
    result
}

fn encode(x: f64, exposure: f64) -> u8 {
    let exposed = x.max(0.0) * exposure;
    (255.0 * linear_to_srgb(exposed / (1.0 + exposed))).round() as u8
}

pub fn render(
    scene: &Scene,
    options: Options,
    cancel: impl Fn() -> bool,
) -> Result<Vec<u8>, String> {
    if scene.triangles.is_empty() {
        return Err("No renderable triangles.".into());
    }
    let setup = options.setup(scene.triangle_count())?;
    if cancel() {
        return Err("Rendering cancelled.".into());
    }
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(options.width * options.height * 4)
        .map_err(|e| e.to_string())?;
    let aspect = options.width as f64 / options.height as f64;
    let total = options.samples * options.samples;
    let exposure = 2.0_f64.powf(options.exposure_ev);
    for y in 0..options.height {
        for x in 0..options.width {
            if cancel() {
                return Err("Rendering cancelled.".into());
            }
            let mut color = [0.0; 3];
            let mut coverage = 0usize;
            for sy in 0..options.samples {
                for sx in 0..options.samples {
                    if cancel() {
                        return Err("Rendering cancelled.".into());
                    }
                    let fx = (x as f64 + (sx as f64 + 0.5) / options.samples as f64)
                        / options.width as f64
                        - 0.5;
                    let fy = 0.5
                        - (y as f64 + (sy as f64 + 0.5) / options.samples as f64)
                            / options.height as f64;
                    let ray = Ray {
                        origin: add(
                            options.eye,
                            add(
                                scale(setup.right, fx * options.vertical_span * aspect),
                                scale(setup.up, fy * options.vertical_span),
                            ),
                        ),
                        dir: setup.forward,
                    };
                    if let Some(hit) = scene.hit(ray, None) {
                        let seed =
                            ((y * options.width + x) * total + sy * options.samples + sx) as u64;
                        color = add(color, shade(scene, hit, &setup, options, seed));
                        coverage += 1;
                    } else if !options.transparent {
                        color = add(color, setup.environment);
                        coverage += 1;
                    }
                }
            }
            if coverage == 0 {
                pixels.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                // Resolve in linear light, unpremultiply before tone mapping.
                let rgb = scale(color, 1.0 / coverage as f64).map(|c| encode(c, exposure));
                pixels.extend_from_slice(&rgb);
                pixels.push(((coverage * 255 + total / 2) / total) as u8);
            }
        }
    }
    if cancel() {
        return Err("Rendering cancelled.".into());
    }
    Ok(pixels)
}

fn quad(a: V, b: V, c: V, d: V) -> Mesh {
    Mesh {
        vertices: vec![a, b, c, d],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
    }
}

pub fn reference_scene() -> Result<Scene, String> {
    let mut scene = Scene::default();
    scene.add_mesh(
        &quad(
            [-2.0, -2.0, 0.0],
            [2.0, -2.0, 0.0],
            [2.0, 2.0, 0.0],
            [-2.0, 2.0, 0.0],
        ),
        SurfaceFactors {
            base_color: [0.65; 3],
            ..SurfaceFactors::default()
        },
    )?;
    // Two vertical cards on a floor, one rough dielectric and one metal.
    for (x, factors) in [
        (
            -1.2,
            SurfaceFactors {
                base_color: [0.85, 0.15, 0.07],
                roughness: 0.8,
                ..SurfaceFactors::default()
            },
        ),
        (
            0.2,
            SurfaceFactors {
                base_color: [0.9, 0.7, 0.3],
                roughness: 0.12,
                metallic: 1.0,
                ..SurfaceFactors::default()
            },
        ),
    ] {
        scene.add_mesh(
            &quad(
                [x, 0.0, 0.0],
                [x + 1.0, 0.0, 0.0],
                [x + 1.0, 0.0, 1.4],
                [x, 0.0, 1.4],
            ),
            factors,
        )?;
    }
    scene.add_mesh(
        &quad(
            [-1.5, 1.2, 0.0],
            [1.5, 1.2, 0.0],
            [1.5, 1.2, 1.8],
            [-1.5, 1.2, 1.8],
        ),
        SurfaceFactors {
            emission_color: [0.1, 0.5, 1.0],
            emission_strength: 1.5,
            ..SurfaceFactors::default()
        },
    )?;
    Ok(scene)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn options() -> Options {
        Options {
            width: 2,
            height: 1,
            samples: 1,
            eye: [0.0, 0.0, 1.0],
            target: [0.0; 3],
            up: [0.0, 1.0, 0.0],
            vertical_span: 1.0,
            toward_light: [0.0, 0.0, 1.0],
            light_strength: 0.0,
            environment_strength: 0.0,
            indirect: false,
            reflection: false,
            transparent: true,
            ..Options::default()
        }
    }

    fn emission() -> SurfaceFactors {
        SurfaceFactors {
            emission_color: [1.0, 0.0, 0.0],
            emission_strength: 1.0,
            ..SurfaceFactors::default()
        }
    }

    fn left_half() -> Scene {
        let mut scene = Scene::default();
        scene
            .add_mesh(
                &quad(
                    [-1.0, -1.0, 0.0],
                    [0.0, -1.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [-1.0, 1.0, 0.0],
                ),
                emission(),
            )
            .unwrap();
        scene
    }

    #[test]
    fn independent_pixel_oracle_and_alpha() {
        // 1 linear red -> Reinhard 1/2 -> sRGB 0.735356... -> 188.
        let scene = left_half();
        assert_eq!(
            render(&scene, options(), || false).unwrap(),
            [188, 0, 0, 255, 0, 0, 0, 0]
        );
        let mut opt = options();
        opt.width = 1;
        opt.samples = 2;
        assert_eq!(render(&scene, opt, || false).unwrap(), [188, 0, 0, 128]);
        opt.exposure_ev = 1.0;
        assert_eq!(render(&scene, opt, || false).unwrap(), [213, 0, 0, 128]);
    }

    fn surface_hit(factors: SurfaceFactors) -> Hit {
        Hit {
            index: usize::MAX,
            position: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            view: [0.0, 0.0, 1.0],
            material: factors.compile().unwrap(),
        }
    }

    #[test]
    fn normal_incidence_ggx_and_shadow() {
        let hit = surface_hit(SurfaceFactors {
            base_color: [1.0; 3],
            roughness: 1.0,
            ..SurfaceFactors::default()
        });
        let mut opt = options();
        opt.light_strength = 1.0;
        let setup = opt.setup(2).unwrap();
        // At N=V=L, alpha=1: D=1/pi, G=1, F=0.04.
        let expected = 0.97 / PI;
        let empty = Scene::default();
        for channel in direct(&empty, hit, &setup) {
            assert!((channel - expected).abs() < 1.0e-12);
        }
        let mut occluded = Scene::default();
        occluded
            .add_mesh(
                &quad(
                    [-1.0, -1.0, 0.5],
                    [1.0, -1.0, 0.5],
                    [1.0, 1.0, 0.5],
                    [-1.0, 1.0, 0.5],
                ),
                SurfaceFactors::default(),
            )
            .unwrap();
        assert_eq!(direct(&occluded, hit, &setup), [0.0; 3]);
    }

    #[test]
    fn constant_environment_and_reflected_emitter() {
        let mut opt = options();
        opt.indirect = true;
        opt.environment_color = [1.0; 3];
        opt.environment_strength = 0.25;
        let setup = opt.setup(2).unwrap();
        let white = surface_hit(SurfaceFactors {
            base_color: [1.0; 3],
            ..SurfaceFactors::default()
        });
        for channel in shade(&Scene::default(), white, &setup, opt, 42) {
            assert!((channel - 0.24).abs() < 1.0e-12);
        }
        let mut scene = Scene::default();
        scene
            .add_mesh(
                &quad(
                    [-1.0, -1.0, 0.5],
                    [1.0, -1.0, 0.5],
                    [1.0, 1.0, 0.5],
                    [-1.0, 1.0, 0.5],
                ),
                emission(),
            )
            .unwrap();
        let metal = surface_hit(SurfaceFactors {
            base_color: [1.0; 3],
            roughness: 0.1,
            metallic: 1.0,
            ..SurfaceFactors::default()
        });
        opt.reflection = true;
        let reflected = shade(&scene, metal, &setup, opt, 42);
        assert!((reflected[0] - 0.81).abs() < 1.0e-12);
        assert_eq!(reflected[1..], [0.0, 0.0]);
    }

    #[test]
    fn repeat_reference_pixels_and_cancellation() {
        let scene = reference_scene().unwrap();
        let opt = Options {
            width: 32,
            height: 24,
            ..Options::default()
        };
        let image = render(&scene, opt, || false).unwrap();
        assert_eq!(image.len(), 32 * 24 * 4);
        assert!(image.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        assert!(
            image
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[..3] != image[..3])
        );
        assert_eq!(image, render(&scene, opt, || false).unwrap());
        let polls = Cell::new(0);
        assert!(
            render(&scene, opt, || {
                polls.set(polls.get() + 1);
                polls.get() > 20
            })
            .is_err()
        );
        assert!(polls.get() <= 22);
    }

    #[test]
    fn rejects_invalid_geometry_and_options_without_partial_mesh() {
        let mut scene = left_half();
        let before = scene.triangle_count();
        let mesh = Mesh {
            vertices: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            triangles: vec![[0, 1, 2], [0, 1, 3]],
        };
        assert!(scene.add_mesh(&mesh, SurfaceFactors::default()).is_err());
        assert_eq!(scene.triangle_count(), before);
        let mut opt = options();
        opt.width = usize::MAX;
        assert!(render(&scene, opt, || false).is_err());
        opt = options();
        opt.eye = opt.target;
        assert!(render(&scene, opt, || false).is_err());
        opt = options();
        opt.samples = 3;
        assert!(render(&scene, opt, || false).is_err());
        opt = options();
        opt.width = 2048;
        opt.height = 2048;
        opt.samples = 4;
        assert!(opt.setup(MAX_TRIANGLES).is_err());
        assert!(
            SurfaceFactors {
                metallic: f64::NAN,
                ..SurfaceFactors::default()
            }
            .compile()
            .is_err()
        );
        assert!(serde_json::from_str::<SurfaceFactors>(r#"{"transmission":0.5}"#).is_err());
    }
}
