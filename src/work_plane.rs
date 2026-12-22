//! Construction-plane coordinates, independent of cameras and geometry editing.
//! All positions and offsets are in model millimetres, with f64 arithmetic.
use crate::surface_kernel::Surface;
use solidcraft_geom::{Plane, Vec3};
use std::collections::BTreeMap;

pub type Point = [f64; 3];
const ANGLE_EPS: f64 = 1e-12;
const MAX_INPUT_BYTES: usize = 256;
/// Byte limit for the trimmed name of a stored work plane.
pub const MAX_NAME_BYTES: usize = 128;
const MAX_NAMES: usize = 128;

fn vec(p: Point) -> Vec3 {
    Vec3::new(p[0], p[1], p[2])
}

fn array(v: Vec3) -> Point {
    [v.x, v.y, v.z]
}

fn finite(v: Vec3) -> Result<Vec3, String> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err("座標が有限値ではないか、計算範囲を超えています。".into())
    }
}

// A nonzero explicit offset may round away entirely when added to a remote
// origin. Do not turn such a coordinate command into an unnoticed no-op.
// Rotated local axes can leave roundoff-sized residual components; only
// meaningful components of a local displacement are tested for absorption.
fn translated(origin: Vec3, offset: Vec3, local: bool) -> Result<Point, String> {
    let origin = finite(origin)?;
    let offset = finite(offset)?;
    let result = finite(origin + offset)?;
    let scale = offset.x.abs().max(offset.y.abs()).max(offset.z.abs());
    let noise = if local {
        scale * (8.0 * f64::EPSILON)
    } else {
        0.0
    };
    for ((base, delta), value) in array(origin)
        .into_iter()
        .zip(array(offset))
        .zip(array(result))
    {
        if delta.abs() > noise && value == base {
            return Err("指定した移動量は世界座標の数値精度で表現できません。".into());
        }
    }
    Ok(array(result))
}

// Normalise magnitude before constructing the frame. The angular degeneracy
// threshold is independent of the units/length of either direction.
fn direction(v: Vec3) -> Result<Vec3, String> {
    let v = finite(v)?;
    let scale = v.x.abs().max(v.y.abs()).max(v.z.abs());
    if scale == 0.0 {
        return Err("作業平面の方向がゼロです。".into());
    }
    (v / scale)
        .normalized()
        .ok_or_else(|| "作業平面の方向を正規化できません。".into())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkPlane(Plane);

impl Default for WorkPlane {
    fn default() -> Self {
        Self(Plane::XY)
    }
}

impl WorkPlane {
    /// Uses the existing sketch conventions, including the XZ plane's -Z Y axis.
    pub fn world(name: &str) -> Option<Self> {
        Plane::named(name).map(Self)
    }

    pub fn plane(self) -> Plane {
        self.0
    }

    pub fn from_axes(origin: Point, x: Point, y: Point) -> Result<Self, String> {
        let origin = finite(vec(origin))?;
        let x = direction(vec(x))?;
        let y = direction(vec(y))?;
        let normal = x.cross(y);
        if normal.len() <= ANGLE_EPS {
            return Err("作業平面の二方向が平行またはほぼ平行です。".into());
        }
        // Supply already orthogonal unit axes to the shared Plane constructor;
        // its generic direction-length tolerance must not become our angle tolerance.
        let y = direction(normal)?.cross(x);
        Plane::new(origin, x, y)
            .map(Self)
            .ok_or_else(|| "作業平面を定義できません。".into())
    }

    pub fn from_three_points(
        origin: Point,
        x_point: Point,
        y_point: Point,
    ) -> Result<Self, String> {
        let x = finite(vec(x_point) - vec(origin))?;
        let y = finite(vec(y_point) - vec(origin))?;
        Self::from_axes(origin, array(x), array(y))
    }

    /// Tangent plane at normalized UV; U defines X and U x V defines +Z.
    /// Singular samples and invalid parameters fail instead of inventing axes.
    pub fn from_surface(surface: &Surface, u: f64, v: f64) -> Result<Self, String> {
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            return Err("UV は 0〜1 の有限値を指定してください。".into());
        }
        let sample = surface.evaluate(u, v)?;
        Self::from_axes(sample.point, sample.du, sample.dv)
    }

    /// Exact oriented planar B-rep face by current zero-based face index.
    /// Never infer a CAD face from tessellation or retain an unstable face ID.
    pub fn from_brep_planar_face(
        body: &solidcraft_kernel::Body,
        index: usize,
    ) -> Result<Self, String> {
        if body.is_mesh() || index >= body.face_count() {
            return Err("厳密B-repの有効な面番号を指定してください。".into());
        }
        let plane = body
            .planar_face(index)
            .ok_or("この面は厳密な平面ではありません。")?;
        Self::from_axes(array(plane.origin), array(plane.x), array(plane.y))
    }

    pub fn local_vector_to_world(self, p: Point) -> Result<Point, String> {
        finite(vec(p))?;
        let n = self.0.normal();
        let component = |x: f64, y: f64, z: f64| x.mul_add(p[0], y.mul_add(p[1], z * p[2]));
        finite(Vec3::new(
            component(self.0.x.x, self.0.y.x, n.x),
            component(self.0.x.y, self.0.y.y, n.y),
            component(self.0.x.z, self.0.y.z, n.z),
        ))
        .map(array)
    }

    pub fn local_to_world(self, p: Point) -> Result<Point, String> {
        let offset = self.local_vector_to_world(p)?;
        translated(self.0.origin, vec(offset), true)
    }

    pub fn world_to_local(self, p: Point) -> Result<Point, String> {
        let p = finite(vec(p))?;
        finite(p - self.0.origin)?;
        let uv = self.0.to_local(p);
        finite(Vec3::new(uv.x, uv.y, self.0.height(p))).map(array)
    }

    /// Resolve once, at the command boundary. Relative coordinates translate
    /// an explicit world reference, not the origin of the active frame.
    pub fn resolve(
        self,
        input: CoordinateInput,
        reference: Option<Point>,
    ) -> Result<Point, String> {
        if input.relative {
            let reference = reference.ok_or("相対入力の基準点が未設定です。")?;
            let offset = if input.world {
                array(finite(vec(input.xyz))?)
            } else {
                self.local_vector_to_world(input.xyz)?
            };
            translated(vec(reference), vec(offset), !input.world)
        } else if input.world {
            finite(vec(input.xyz)).map(array)
        } else {
            self.local_to_world(input.xyz)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoordinateInput {
    pub xyz: Point,
    pub world: bool,
    pub relative: bool,
}

/// Parse Cartesian pairs/triples only, with omitted Z = 0. Scientific notation
/// is accepted; NaN, infinity, extra fields and empty fields are rejected.
pub fn parse_xyz(text: &str) -> Result<Point, String> {
    if text.len() > MAX_INPUT_BYTES {
        return Err("座標入力が長すぎます。".into());
    }
    let mut parts = text.split(',');
    let parse = |s: &str| -> Result<f64, String> {
        let n = s
            .trim()
            .parse::<f64>()
            .map_err(|_| "座標を数値で指定してください。")?;
        if n.is_finite() {
            Ok(n)
        } else {
            Err("有限の座標を指定してください。".into())
        }
    };
    let x = parse(parts.next().unwrap_or_default())?;
    let y = parse(parts.next().ok_or("X,Y[,Z] を指定してください。")?)?;
    let z = parts.next().map(parse).transpose()?.unwrap_or(0.0);
    if parts.next().is_some() {
        return Err("座標は X,Y[,Z] の2〜3成分です。".into());
    }
    Ok([x, y, z])
}

impl CoordinateInput {
    /// Default = absolute local. w = world, r or @ = relative, rw/wr/w@
    /// = relative world. Prefixes are ASCII case-insensitive.
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.len() > MAX_INPUT_BYTES {
            return Err("座標入力が長すぎます。".into());
        }
        let text = text.trim().to_ascii_lowercase();
        let (xyz, world, relative) = if let Some(s) = text
            .strip_prefix("rw")
            .or_else(|| text.strip_prefix("wr"))
            .or_else(|| text.strip_prefix("w@"))
            .or_else(|| text.strip_prefix("@w"))
        {
            (s, true, true)
        } else if let Some(s) = text.strip_prefix('w') {
            (s, true, false)
        } else if let Some(s) = text.strip_prefix('r').or_else(|| text.strip_prefix('@')) {
            (s, false, true)
        } else {
            (text.as_str(), false, false)
        };
        Ok(Self {
            xyz: parse_xyz(xyz)?,
            world,
            relative,
        })
    }
}

/// Session-local snapshots. No reference to mutable source surfaces and no
/// changes to the project serialization format. Duplicate names are explicit errors.
#[derive(Default)]
pub struct WorkPlanes {
    active: WorkPlane,
    named: BTreeMap<String, WorkPlane>,
}

impl WorkPlanes {
    pub fn active(&self) -> WorkPlane {
        self.active
    }

    pub fn set(&mut self, plane: WorkPlane) {
        self.active = plane;
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.named.keys().map(String::as_str)
    }

    /// Validate a name's spelling and return the exact trimmed name used by storage.
    /// This does not check for a duplicate or the number of stored planes.
    pub fn validate_name(name: &str) -> Result<&str, &'static str> {
        let name = name.trim();
        if name.is_empty() || name.len() > MAX_NAME_BYTES || name.chars().any(char::is_control) {
            return Err("作業平面名は空でない128バイト以内の文字列です。");
        }
        Ok(name)
    }

    pub fn save(&mut self, name: &str) -> Result<(), String> {
        let name = Self::validate_name(name)?;
        if self.named.contains_key(name) {
            return Err("同名の作業平面があります。別の名前を指定してください。".into());
        }
        if self.named.len() >= MAX_NAMES {
            return Err("名前付き作業平面は128個までです。".into());
        }
        self.named.insert(name.to_owned(), self.active);
        Ok(())
    }

    pub fn recall(&mut self, name: &str) -> Result<(), String> {
        self.active = *self.named.get(name).ok_or("作業平面名が見つかりません。")?;
        Ok(())
    }

    pub fn remove(&mut self, name: &str) -> bool {
        self.named.remove(name).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_name_validation_uses_the_same_trimmed_utf8_limit() {
        let at_limit = format!("{}ab", "桜".repeat(42));
        let padded = format!("　{at_limit}　");
        let rejected = ["桜".repeat(43), "   ".into(), "作業\u{0000}平面".into()];
        let mut planes = WorkPlanes::default();
        for name in rejected {
            assert_eq!(
                planes.save(&name).unwrap_err(),
                WorkPlanes::validate_name(&name).unwrap_err()
            );
        }
        assert_eq!(planes.names().count(), 0);
        assert_eq!(WorkPlanes::validate_name(&padded), Ok(at_limit.as_str()));
        planes.save(&padded).unwrap();
        assert!(planes.save(&at_limit).unwrap_err().contains("同名"));
        assert_eq!(planes.names().collect::<Vec<_>>(), [at_limit.as_str()]);
    }

    fn near(a: Point, b: Point, tol: f64) {
        for (a, b) in a.into_iter().zip(b) {
            assert!((a - b).abs() <= tol, "{a} != {b}");
        }
    }

    #[test]
    fn rotated_translated_frame_roundtrips_all_three_components() {
        let p = WorkPlane::from_three_points([10., 20., 30.], [10., 21., 30.], [10., 20., 31.])
            .unwrap();
        let w = p.local_to_world([2., 3., 4.]).unwrap();
        near(w, [14., 22., 33.], 1e-12);
        near(p.world_to_local(w).unwrap(), [2., 3., 4.], 1e-12);
        near(array(p.plane().normal()), [1., 0., 0.], 1e-12);
    }

    #[test]
    fn relative_inputs_use_reference_and_not_frame_origin() {
        let p = WorkPlane::from_axes([100., 200., 300.], [0., 1., 0.], [-1., 0., 0.]).unwrap();
        let reference = Some([8., 9., 10.]);
        for (text, expected) in [
            ("2,3,4", [97., 202., 304.]),
            ("w2,3,4", [2., 3., 4.]),
            ("r2,3,4", [5., 11., 14.]),
            ("@2,3", [5., 11., 10.]),
            ("rw2,3,4", [10., 12., 14.]),
            ("w@2,3,4", [10., 12., 14.]),
        ] {
            near(
                p.resolve(CoordinateInput::parse(text).unwrap(), reference)
                    .unwrap(),
                expected,
                1e-12,
            );
        }
        assert!(
            p.resolve(CoordinateInput::parse("r1,2").unwrap(), None)
                .is_err()
        );
    }

    #[test]
    fn directions_are_scale_invariant_and_degenerate_frames_are_rejected() {
        for scale in [1e-300, 1e-20, 1., 1e20, 1e300] {
            let p = WorkPlane::from_axes([0.; 3], [scale, 0., 0.], [scale, scale, 0.]).unwrap();
            near(p.local_to_world([1., 2., 3.]).unwrap(), [1., 2., 3.], 1e-12);
        }
        for y in [[0.; 3], [1., 0., 0.], [1., 1e-14, 0.], [f64::NAN, 1., 0.]] {
            assert!(WorkPlane::from_axes([0.; 3], [1., 0., 0.], y).is_err());
        }
        assert!(WorkPlane::from_three_points([1.; 3], [1.; 3], [2.; 3]).is_err());
        assert!(WorkPlane::from_axes([0.; 3], [1., 0., 0.], [1., 1e-10, 0.]).is_ok());
    }

    #[test]
    fn large_translation_respects_f64_precision_and_overflow_is_rejected() {
        let p = WorkPlane::from_axes([1e14, -1e14, 1e14], [1., 1., 0.], [0., 0., 1.]).unwrap();
        let local = [3., 4., 5.];
        near(
            p.world_to_local(p.local_to_world(local).unwrap()).unwrap(),
            local,
            0.03,
        );
        let extreme = WorkPlane::from_axes([f64::MAX, 0., 0.], [1., 0., 0.], [0., 1., 0.]).unwrap();
        assert!(extreme.local_to_world([f64::MAX, 0., 0.]).is_err());
        assert!(extreme.world_to_local([-f64::MAX, 0., 0.]).is_err());
    }

    #[test]
    fn remote_origin_rejects_absorbed_offsets_but_keeps_orthogonal_tiny_values() {
        let p = WorkPlane::from_axes([1e14, 0., 0.], [1., 0., 0.], [0., 1., 0.]).unwrap();
        assert!(p.local_to_world([1e-6, 0., 0.]).is_err());
        assert_eq!(
            p.local_to_world([0., 1e-200, 0.]).unwrap(),
            [1e14, 1e-200, 0.]
        );
        assert_eq!(
            p.local_to_world([0.25, 0., 0.]).unwrap(),
            [1e14 + 0.25, 0., 0.]
        );

        let reference = Some([1e14, 0., 0.]);
        let lost = CoordinateInput::parse("rw1e-6,1,0").unwrap();
        assert!(p.resolve(lost, reference).is_err());
        let preserved = CoordinateInput::parse("rw0,1e-200,0").unwrap();
        assert_eq!(p.resolve(preserved, reference).unwrap(), [1e14, 1e-200, 0.]);
        let zero = CoordinateInput::parse("rw0,0,0").unwrap();
        assert_eq!(p.resolve(zero, reference).unwrap(), [1e14, 0., 0.]);
    }

    #[test]
    fn tangent_plane_uses_existing_surface_evaluation() {
        let s = Surface::sphere(10.).unwrap();
        let p = WorkPlane::from_surface(&s, 0., 0.5).unwrap();
        near(array(p.plane().origin), [10., 0., 0.], 1e-12);
        near(array(p.plane().normal()), [1., 0., 0.], 1e-12);
        assert!(WorkPlane::from_surface(&s, 0., 0.).is_err());
        assert!(WorkPlane::from_surface(&s, -0.1, 0.5).is_err());
    }

    #[test]
    fn exact_brep_plane_uses_current_face_and_rejects_nonplanar_faces() {
        let body = solidcraft_kernel::box_solid(Vec3::ZERO, Vec3::new(2., 3., 4.)).unwrap();
        for index in 0..body.face_count() {
            let source = body.planar_face(index).unwrap();
            let frame = WorkPlane::from_brep_planar_face(&body, index).unwrap();
            near(array(frame.plane().origin), array(source.origin), 1e-12);
            near(array(frame.plane().normal()), array(source.normal()), 1e-12);
        }
        assert!(WorkPlane::from_brep_planar_face(&body, body.face_count()).is_err());
        let cylinder = solidcraft_kernel::cylinder(Vec3::ZERO, Vec3::Z, 2., 3.).unwrap();
        assert!(
            (0..cylinder.face_count())
                .any(|i| WorkPlane::from_brep_planar_face(&cylinder, i).is_err())
        );
    }

    #[test]
    fn named_planes_are_snapshots_and_invalid_input_does_not_replace_them() {
        let mut planes = WorkPlanes::default();
        planes.set(WorkPlane::world("Front").unwrap());
        let saved = planes.active();
        planes.save(" 正面 ").unwrap();
        planes.set(WorkPlane::default());
        assert!(planes.save("正面").is_err());
        assert!(planes.recall("missing").is_err());
        assert_eq!(planes.active(), WorkPlane::default());
        planes.recall("正面").unwrap();
        assert_eq!(planes.active(), saved);
        near(
            saved.local_to_world([1., 2., 3.]).unwrap(),
            [1., 3., -2.],
            1e-12,
        );
        assert!(planes.remove("正面"));
        assert_eq!(planes.active(), saved);
    }

    #[test]
    fn invalid_coordinate_text_is_rejected() {
        for text in [
            "", "1", "1,2,", "1,,2", "1,2,3,4", "NaN,2", "1,inf", "1e309,2", "r", "w1,2,x",
        ] {
            assert!(CoordinateInput::parse(text).is_err(), "{text}");
        }
        assert_eq!(
            CoordinateInput::parse("W1e-3, -2E2").unwrap().xyz,
            [0.001, -200., 0.]
        );
        assert!(CoordinateInput::parse(&"0".repeat(257)).is_err());
    }
}
