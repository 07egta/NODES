//! Staged Grasshopper Box analysis kernels. Not registered as graph nodes yet:
//! the native Value/DataType model cannot represent Box, Plane or Domain.
//! Never infer an authored orientation plane or domains from a mesh.

use crate::data_tree::{Path, path_text, validate_path};
use crate::model::MAX_ITEMS;
use solidcraft_geom::{Plane, Vec2, Vec3};
use std::collections::BTreeMap;

/// Temporary typed boundary until native Box/Plane/Domain values are available.
pub type BoxTree<T> = BTreeMap<Path, Vec<T>>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AxisDomain {
    pub start: f64,
    pub end: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxInput {
    pub plane: Plane,
    pub x: AxisDomain,
    pub y: AxisDomain,
    pub z: AxisDomain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputType {
    Plane,
    Domain,
    Point,
    Vector,
    Number,
    Integer,
    Boolean,
}

/// Public GH port labels in declaration order; not native persistent port IDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputSpec {
    pub nickname: &'static str,
    pub label: &'static str,
    pub kind: OutputType,
}

const fn port(nickname: &'static str, label: &'static str, kind: OutputType) -> OutputSpec {
    OutputSpec {
        nickname,
        label,
        kind,
    }
}

pub const DECONSTRUCT_BOX_PORTS: [OutputSpec; 4] = [
    port("P", "Plane", OutputType::Plane),
    port("X", "X", OutputType::Domain),
    port("Y", "Y", OutputType::Domain),
    port("Z", "Z", OutputType::Domain),
];

pub const BOX_CORNERS_PORTS: [OutputSpec; 8] = [
    port("A", "Corner A", OutputType::Point),
    port("B", "Corner B", OutputType::Point),
    port("C", "Corner C", OutputType::Point),
    port("D", "Corner D", OutputType::Point),
    port("E", "Corner E", OutputType::Point),
    port("F", "Corner F", OutputType::Point),
    port("G", "Corner G", OutputType::Point),
    port("H", "Corner H", OutputType::Point),
];

pub const BOX_PROPERTIES_PORTS: [OutputSpec; 5] = [
    port("C", "Center", OutputType::Point),
    port("D", "Diagonal", OutputType::Vector),
    port("A", "Area", OutputType::Number),
    port("V", "Volume", OutputType::Number),
    port("d", "Degeneracy", OutputType::Integer),
];

pub const EVALUATE_BOX_PORTS: [OutputSpec; 3] = [
    port("Pl", "Plane", OutputType::Plane),
    port("Pt", "Point", OutputType::Point),
    port("I", "Include", OutputType::Boolean),
];

#[derive(Debug, PartialEq)]
pub struct DeconstructBoxOutputs {
    pub plane: BoxTree<Plane>,
    pub x: BoxTree<AxisDomain>,
    pub y: BoxTree<AxisDomain>,
    pub z: BoxTree<AxisDomain>,
}

#[derive(Debug, PartialEq)]
pub struct BoxCornersOutputs {
    /// Eight independent trees, in A..H order; never a single list of corners.
    pub ports: [BoxTree<Vec3>; 8],
}

#[derive(Debug, PartialEq)]
pub struct BoxPropertiesOutputs {
    pub center: BoxTree<Vec3>,
    pub diagonal: BoxTree<Vec3>,
    pub area: BoxTree<f64>,
    pub volume: BoxTree<f64>,
    pub degeneracy: BoxTree<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxSample {
    pub box_input: BoxInput,
    /// Already matched normalized U, V and W inputs. General GH data matching
    /// is the responsibility of the eventual native node adapter.
    pub uvw: [f64; 3],
}

#[derive(Debug, PartialEq)]
pub struct EvaluateBoxOutputs {
    pub plane: BoxTree<Plane>,
    pub point: BoxTree<Vec3>,
    pub include: BoxTree<bool>,
}

impl AxisDomain {
    fn validate(self) -> Result<(), String> {
        if !self.start.is_finite() || !self.end.is_finite() || self.start > self.end {
            return Err("invalid or decreasing box domain".into());
        }
        Ok(())
    }

    fn at(self, t: f64) -> f64 {
        if t == 0.0 || self.start == self.end {
            self.start
        } else if t == 1.0 {
            self.end
        } else if (0.0..=1.0).contains(&t) {
            (self.start * (1.0 - t) + self.end * t).clamp(self.start, self.end)
        } else {
            self.start + (self.end - self.start) * t
        }
    }

    fn contains(self, value: f64) -> bool {
        (self.start..=self.end).contains(&value)
    }
}

impl BoxInput {
    fn validate(self) -> Result<Self, String> {
        // Plane has public fields. Validate without normalizing or silently
        // changing authored axes. This tolerance is a NODES boundary policy.
        let p = self.plane;
        const TOL: f64 = 1e-9;
        if !p.origin.is_finite()
            || !p.x.is_finite()
            || !p.y.is_finite()
            || (p.x.len2() - 1.0).abs() > TOL
            || (p.y.len2() - 1.0).abs() > TOL
            || p.x.dot(p.y).abs() > TOL
        {
            return Err("invalid box orientation plane".into());
        }
        for domain in [self.x, self.y, self.z] {
            domain.validate()?;
        }
        Ok(self)
    }

    fn world_point(self, [x, y, z]: [f64; 3]) -> Result<Vec3, String> {
        let point = self.plane.to_world(Vec2::new(x, y)) + self.plane.normal() * z;
        if point.is_finite() {
            Ok(point)
        } else {
            Err("box point is not finite".into())
        }
    }
}

// The same path validation and item budget as the current Data Tree model.
// Each output has exactly the same branch paths and per-branch cardinalities.
// Invalid inputs fail atomically with a path and index, rather than silently
// dropping items or substituting zero. Empty branches stay empty.
fn map_tree<T, U>(
    input: &BoxTree<T>,
    f: impl Fn(&T) -> Result<U, String>,
) -> Result<BoxTree<U>, String> {
    if input.len() > MAX_ITEMS {
        return Err("box tree branch limit exceeded".into());
    }
    let mut count = 0usize;
    for (path, items) in input {
        validate_path(path)?;
        count = count.saturating_add(items.len());
        if count > MAX_ITEMS {
            return Err("box tree item limit exceeded".into());
        }
    }
    input
        .iter()
        .map(|(path, items)| {
            let values = items
                .iter()
                .enumerate()
                .map(|(i, item)| f(item).map_err(|e| format!("{}[{i}]: {e}", path_text(path))))
                .collect::<Result<Vec<_>, _>>()?;
            Ok((path.clone(), values))
        })
        .collect()
}

fn project<T, U>(tree: &BoxTree<T>, get: impl Fn(&T) -> U) -> BoxTree<U> {
    tree.iter()
        .map(|(path, items)| (path.clone(), items.iter().map(&get).collect()))
        .collect()
}

pub fn deconstruct_boxes(input: &BoxTree<BoxInput>) -> Result<DeconstructBoxOutputs, String> {
    let parts = map_tree(input, |b| b.validate())?;
    Ok(DeconstructBoxOutputs {
        plane: project(&parts, |b| b.plane),
        x: project(&parts, |b| b.x),
        y: project(&parts, |b| b.y),
        z: project(&parts, |b| b.z),
    })
}

fn corners(b: BoxInput) -> Result<[Vec3; 8], String> {
    let b = b.validate()?;
    let AxisDomain { start: x0, end: x1 } = b.x;
    let AxisDomain { start: y0, end: y1 } = b.y;
    let AxisDomain { start: z0, end: z1 } = b.z;
    Ok([
        b.world_point([x0, y0, z0])?,
        b.world_point([x1, y0, z0])?,
        b.world_point([x1, y1, z0])?,
        b.world_point([x0, y1, z0])?,
        b.world_point([x0, y0, z1])?,
        b.world_point([x1, y0, z1])?,
        b.world_point([x1, y1, z1])?,
        b.world_point([x0, y1, z1])?,
    ])
}

pub fn box_corners(input: &BoxTree<BoxInput>) -> Result<BoxCornersOutputs, String> {
    let grouped = map_tree(input, |b| corners(*b))?;
    Ok(BoxCornersOutputs {
        ports: std::array::from_fn(|i| project(&grouped, |points| points[i])),
    })
}

#[derive(Clone, Copy)]
struct Properties {
    center: Vec3,
    diagonal: Vec3,
    area: f64,
    volume: f64,
    degeneracy: u8,
}

fn properties(b: BoxInput) -> Result<Properties, String> {
    let b = b.validate()?;
    let [dx, dy, dz] = [b.x, b.y, b.z].map(|d| d.end - d.start);
    let center = b.world_point([b.x.at(0.5), b.y.at(0.5), b.z.at(0.5)])?;
    // Vector from local minimum to local maximum, independent of world origin.
    let diagonal = b.plane.dir_to_world(Vec2::new(dx, dy)) + b.plane.normal() * dz;
    let area = 2.0 * (dx * dy + dy * dz + dz * dx);
    let volume = dx * dy * dz;
    if !diagonal.is_finite() || !area.is_finite() || !volume.is_finite() {
        return Err("box properties are not finite".into());
    }
    // Exact-zero policy for this staged contract. GH's tolerance and its
    // treatment of collapsed-face area still require a runtime oracle.
    let degeneracy = u8::from(dx == 0.0) + u8::from(dy == 0.0) + u8::from(dz == 0.0);
    Ok(Properties {
        center,
        diagonal,
        area,
        volume,
        degeneracy,
    })
}

pub fn box_properties(input: &BoxTree<BoxInput>) -> Result<BoxPropertiesOutputs, String> {
    let grouped = map_tree(input, |b| properties(*b))?;
    Ok(BoxPropertiesOutputs {
        center: project(&grouped, |p| p.center),
        diagonal: project(&grouped, |p| p.diagonal),
        area: project(&grouped, |p| p.area),
        volume: project(&grouped, |p| p.volume),
        degeneracy: project(&grouped, |p| p.degeneracy),
    })
}

pub fn evaluate_boxes(input: &BoxTree<BoxSample>) -> Result<EvaluateBoxOutputs, String> {
    let grouped = map_tree(input, |sample| {
        let b = sample.box_input.validate()?;
        let [u, v, w] = sample.uvw;
        if ![u, v, w].into_iter().all(f64::is_finite) {
            return Err("box UVW is not finite".into());
        }
        let [x, y, z] = [b.x.at(u), b.y.at(v), b.z.at(w)];
        let point = b.world_point([x, y, z])?;
        let plane = Plane {
            origin: point,
            ..b.plane
        };
        let include = b.x.contains(x) && b.y.contains(y) && b.z.contains(z);
        Ok((plane, point, include))
    })?;
    Ok(EvaluateBoxOutputs {
        plane: project(&grouped, |(plane, _, _)| *plane),
        point: project(&grouped, |(_, point, _)| *point),
        include: project(&grouped, |(_, _, include)| *include),
    })
}
