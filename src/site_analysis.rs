//! Offline, bounded terrain and architectural site analysis. No network, GIS
//! service, datum guessing, or modification to project/node serialization.
//! SPDX-License-Identifier: MIT OR Apache-2.0

use crate::engine::{cancelled, validate_mesh};
use crate::mesh_geometry_checks::ray_triangle;
use crate::mesh_tools::{edge_map, raw_check};
use crate::model::{Curve, Mesh, NodeKind, Value};
use crate::stl_export::{OutputFormat, write_bodies};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const MAX_BYTES: usize = 1024 * 1024;
const MAX_CELLS: usize = 65_536;
const MAX_SEGMENTS: usize = 65_536;
const MAX_RADIUS_M: f64 = 100_000.;
const A: f64 = 6_378_137.;
const E2: f64 = 0.006_694_379_990_141_316_5;
const WEB_LIMIT: f64 = 85.051_128_779_806_6;
type P = [f64; 3];
type Stop<'a> = &'a dyn Fn() -> bool;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum Crs {
    /// Explicit engineering grid, east/north in metres, not a geodetic datum.
    LocalMetres,
    /// WGS84 longitude, latitude in degrees (OGC CRS84 axis order).
    Crs84,
    /// Spherical Web Mercator XY in metres (limited to the square tile domain).
    WebMercator,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub crs: Crs,
    /// LocalMetres: XY metres; geographic CRSs: longitude/latitude degrees.
    pub origin: [f64; 2],
    pub elevation_origin_m: f64,
    /// Model millimetres per real metre, e.g. 1 for a 1:1000 model.
    pub mm_per_m: f64,
}

fn finite(x: f64, bound: f64) -> bool {
    x.is_finite() && x.abs() <= bound
}

fn lon_lat(p: [f64; 2]) -> Result<(), String> {
    if finite(p[0], 180.) && finite(p[1], 90.) {
        Ok(())
    } else {
        Err("経度・緯度が範囲外です。".into())
    }
}

fn ecef(p: [f64; 2]) -> P {
    let (sl, cl) = p[0].to_radians().sin_cos();
    let (sf, cf) = p[1].to_radians().sin_cos();
    let n = A / (1. - E2 * sf * sf).sqrt();
    [n * cf * cl, n * cf * sl, n * (1. - E2) * sf]
}

fn mercator_inverse(p: [f64; 2]) -> Result<[f64; 2], String> {
    let bound = A * std::f64::consts::PI;
    if !p.iter().all(|&v| finite(v, bound)) {
        return Err("Web Mercatorのタイル範囲外です。".into());
    }
    Ok([
        (p[0] / A).to_degrees(),
        (p[1] / A).sinh().atan().to_degrees(),
    ])
}

fn mercator_forward(p: [f64; 2]) -> Result<[f64; 2], String> {
    lon_lat(p)?;
    if p[1].abs() > WEB_LIMIT {
        return Err("Web Mercatorの緯度範囲外です。".into());
    }
    Ok([A * p[0].to_radians(), A * p[1].to_radians().tan().asinh()])
}

impl Frame {
    pub fn validate(&self) -> Result<(), String> {
        if !finite(self.elevation_origin_m, 100_000.) || !(0.001..=1000.).contains(&self.mm_per_m) {
            return Err("標高原点または模型倍率が範囲外です。".into());
        }
        match self.crs {
            Crs::LocalMetres if self.origin.iter().all(|&v| finite(v, 1e9)) => Ok(()),
            Crs::LocalMetres => Err("平面座標原点が範囲外です。".into()),
            Crs::Crs84 => {
                lon_lat(self.origin)?;
                if self.origin[1].abs() == 90. {
                    return Err("極点を局所座標原点にはできません。".into());
                }
                Ok(())
            }
            Crs::WebMercator => mercator_forward(self.origin).map(|_| ()),
        }
    }

    fn horizontal(&self, p: [f64; 2]) -> Result<[f64; 2], String> {
        self.validate()?;
        if self.crs == Crs::LocalMetres {
            if !p.iter().all(|&v| finite(v, 1e9)) {
                return Err("平面座標が範囲外です。".into());
            }
            let d = [p[0] - self.origin[0], p[1] - self.origin[1]];
            if d[0].hypot(d[1]) > MAX_RADIUS_M {
                return Err("局所範囲100 kmを超えています。".into());
            }
            return Ok(d);
        }
        let p = if self.crs == Crs::WebMercator {
            mercator_inverse(p)?
        } else {
            lon_lat(p)?;
            p
        };
        let a = ecef(self.origin);
        let b = ecef(p);
        let d: P = std::array::from_fn(|i| b[i] - a[i]);
        // Check the full chord, not merely XY (which aliases antipodes).
        if d[0].hypot(d[1]).hypot(d[2]) > MAX_RADIUS_M {
            return Err("局所範囲100 kmを超えています。".into());
        }
        let (sl, cl) = self.origin[0].to_radians().sin_cos();
        let (sf, cf) = self.origin[1].to_radians().sin_cos();
        Ok([
            -sl * d[0] + cl * d[1],
            -sf * cl * d[0] - sf * sl * d[1] + cf * d[2],
        ])
    }

    /// Horizontal WGS84 tangent-plane projection at zero ellipsoid height.
    /// Vertical is the supplied DEM datum, not ECEF Up or a geoid conversion.
    pub fn project(&self, xy: [f64; 2], elevation_m: f64) -> Result<P, String> {
        let [x, y] = self.horizontal(xy)?;
        if !finite(elevation_m, 100_000.) {
            return Err("標高が範囲外です。".into());
        }
        let p = [
            x * self.mm_per_m,
            y * self.mm_per_m,
            (elevation_m - self.elevation_origin_m) * self.mm_per_m,
        ];
        if p.iter().all(|&v| finite(v, 1e9)) {
            Ok(p)
        } else {
            Err("模型座標が範囲外です。".into())
        }
    }
}

#[derive(Debug)]
pub struct Dem {
    cols: usize,
    rows: usize,
    lower_center: [f64; 2],
    cell: f64,
    // North row first. Missing cells are not zero.
    heights: Vec<Option<f64>>,
}

fn header_number(headers: &BTreeMap<String, String>, key: &str) -> Result<f64, String> {
    headers
        .get(key)
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("DEMヘッダーが無効です: {key}"))
}

impl Dem {
    /// Esri ASCII raster subset: finite scalar samples, explicit center/corner,
    /// case-insensitive header, north-first rows and optional NODATA_VALUE.
    pub fn parse(text: &str, stop: Stop<'_>) -> Result<Self, String> {
        cancelled(stop)?;
        if text.len() > MAX_BYTES {
            return Err("DEM入力が1 MiBを超えています。".into());
        }
        let mut tokens = text
            .trim_start_matches('\u{feff}')
            .split_whitespace()
            .peekable();
        let mut headers = BTreeMap::new();
        while let Some(key) = tokens.peek() {
            let key = key.to_ascii_lowercase();
            if !matches!(
                key.as_str(),
                "ncols"
                    | "nrows"
                    | "xllcorner"
                    | "yllcorner"
                    | "xllcenter"
                    | "yllcenter"
                    | "cellsize"
                    | "nodata_value"
            ) {
                break;
            }
            tokens.next();
            let value = tokens.next().ok_or("DEMヘッダーの値がありません。")?;
            if headers.insert(key, value.to_owned()).is_some() {
                return Err("DEMヘッダーが重複しています。".into());
            }
        }
        let size = |key| -> Result<usize, String> {
            let v = header_number(&headers, key)?;
            if !(2.0..=MAX_CELLS as f64).contains(&v) || v.fract() != 0. {
                return Err("DEMの行列サイズが範囲外です（最低2×2）。".into());
            }
            Ok(v as usize)
        };
        let (cols, rows) = (size("ncols")?, size("nrows")?);
        let count = cols
            .checked_mul(rows)
            .filter(|&n| n <= MAX_CELLS)
            .ok_or("DEMセル数上限65536を超えています。")?;
        let cell = header_number(&headers, "cellsize")?;
        if !(1e-9..=100_000.).contains(&cell) {
            return Err("DEMセル間隔が範囲外です。".into());
        }
        let corner = headers.contains_key("xllcorner") && headers.contains_key("yllcorner");
        let center = headers.contains_key("xllcenter") && headers.contains_key("yllcenter");
        if corner == center
            || (corner && (headers.contains_key("xllcenter") || headers.contains_key("yllcenter")))
            || (center && (headers.contains_key("xllcorner") || headers.contains_key("yllcorner")))
        {
            return Err("DEMの中心・角原点が混在または欠落しています。".into());
        }
        let lower_center = if corner {
            [
                header_number(&headers, "xllcorner")? + cell / 2.,
                header_number(&headers, "yllcorner")? + cell / 2.,
            ]
        } else {
            [
                header_number(&headers, "xllcenter")?,
                header_number(&headers, "yllcenter")?,
            ]
        };
        if !lower_center.iter().all(|&v| finite(v, 1e9))
            || lower_center.iter().any(|&v| (v + cell) - v == 0.0)
        {
            return Err("DEM原点または座標分解能が範囲外です。".into());
        }
        let nodata = if headers.contains_key("nodata_value") {
            header_number(&headers, "nodata_value")?
        } else {
            -9999.
        };
        let mut heights = Vec::with_capacity(count);
        for i in 0..count {
            if i.is_multiple_of(256) {
                cancelled(stop)?;
            }
            let h = tokens
                .next()
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|v| v.is_finite())
                .ok_or("DEMのセル値が不足または無効です。")?;
            if h == nodata {
                heights.push(None);
            } else if finite(h, 100_000.) {
                heights.push(Some(h));
            } else {
                return Err("DEMの標高が範囲外です。".into());
            }
        }
        if tokens.next().is_some() {
            return Err("DEMのセル値が宣言数より多くあります。".into());
        }
        Ok(Self {
            cols,
            rows,
            lower_center,
            cell,
            heights,
        })
    }

    pub fn dimensions(&self) -> [usize; 2] {
        [self.cols, self.rows]
    }

    pub fn missing(&self) -> usize {
        self.heights.iter().filter(|v| v.is_none()).count()
    }

    fn xy(&self, i: usize) -> [f64; 2] {
        [
            self.lower_center[0] + (i % self.cols) as f64 * self.cell,
            self.lower_center[1] + (self.rows - 1 - i / self.cols) as f64 * self.cell,
        ]
    }

    /// Piecewise linear elevation in source XY. The same NW-SE diagonal is
    /// used by the mesh. Outside the sample centers and incomplete quads fail.
    pub fn sample(&self, xy: [f64; 2]) -> Result<f64, String> {
        let u = (xy[0] - self.lower_center[0]) / self.cell;
        let v = (self.xy(0)[1] - xy[1]) / self.cell;
        if !(0.0..=(self.cols - 1) as f64).contains(&u)
            || !(0.0..=(self.rows - 1) as f64).contains(&v)
        {
            return Err("地形の標本中心範囲外です。".into());
        }
        let col = (u.floor() as usize).min(self.cols - 2);
        let row = (v.floor() as usize).min(self.rows - 2);
        let u = u - col as f64;
        let v = v - row as f64;
        let i = row * self.cols + col;
        let [Some(nw), Some(ne), Some(sw), Some(se)] =
            [i, i + 1, i + self.cols, i + self.cols + 1].map(|j| self.heights[j])
        else {
            return Err("地形に欠損セルがあります。".into());
        };
        Ok(if u <= v {
            nw + (sw - nw) * v + (se - sw) * u
        } else {
            nw + (ne - nw) * u + (se - ne) * v
        })
    }

    pub fn surface(&self, frame: &Frame, stop: Stop<'_>) -> Result<Mesh, String> {
        frame.validate()?;
        cancelled(stop)?;
        // Validate even missing positions: CRS mistakes may not be hidden by NoData.
        let mut positions = Vec::with_capacity(self.heights.len());
        for (i, h) in self.heights.iter().enumerate() {
            if i.is_multiple_of(256) {
                cancelled(stop)?;
            }
            let p = frame.project(self.xy(i), h.unwrap_or(frame.elevation_origin_m))?;
            positions.push(h.map(|_| p));
        }
        let mut mesh = Mesh::default();
        let mut ids = vec![None; positions.len()];
        for row in 0..self.rows - 1 {
            for col in 0..self.cols - 1 {
                let i = row * self.cols + col;
                if i.is_multiple_of(256) {
                    cancelled(stop)?;
                }
                let corners = [i, i + self.cols, i + self.cols + 1, i + 1];
                let [Some(a), Some(b), Some(c), Some(d)] = corners.map(|j| positions[j]) else {
                    continue;
                };
                // Require positive XY area for both upward-wound triangles;
                // reject folded or numerically collapsed projected cells.
                let area = |p: P, q: P, s: P| {
                    (q[0] - p[0]) * (s[1] - p[1]) - (q[1] - p[1]) * (s[0] - p[0])
                };
                if area(a, b, c) <= 1e-12 || area(a, c, d) <= 1e-12 {
                    return Err("投影したDEMセルが退化または反転しています。".into());
                }
                let points = [a, b, c, d];
                let [a, b, c, d] = std::array::from_fn(|k| {
                    *ids[corners[k]].get_or_insert_with(|| {
                        let id = mesh.vertices.len() as u32;
                        mesh.vertices.push(points[k]);
                        id
                    })
                });
                mesh.triangles.extend([[a, b, c], [a, c, d]]);
            }
        }
        if mesh.triangles.is_empty() {
            return Err("地形を作れる完全なセルがありません。".into());
        }
        raw_check(&mesh, stop)?;
        Ok(mesh)
    }
}

/// Close only complete, upward-wound terrain generated by Dem::surface.
/// Missing cells must be resolved by the caller, never silently infilled.
fn close_surface(mut mesh: Mesh, base_z: f64, stop: Stop<'_>) -> Result<Mesh, String> {
    if !finite(base_z, 1e9) || mesh.vertices.iter().any(|p| p[2] - base_z < 0.001) {
        return Err("模型底面は全頂点より0.001 mm以上低くしてください。".into());
    }
    let edges = edge_map(&mesh.triangles, stop)?;
    let n = mesh.vertices.len() as u32;
    let bottom: Vec<_> = mesh.vertices.iter().map(|p| [p[0], p[1], base_z]).collect();
    mesh.vertices.extend(bottom);
    let faces: Vec<_> = mesh
        .triangles
        .iter()
        .map(|t| [t[2] + n, t[1] + n, t[0] + n])
        .collect();
    mesh.triangles.extend(faces);
    for (i, uses) in edges.values().enumerate() {
        if i.is_multiple_of(256) {
            cancelled(stop)?;
        }
        if let [edge] = uses.as_slice() {
            let (a, b) = (edge.from, edge.to);
            mesh.triangles.extend([[b, a, a + n], [b, a + n, b + n]]);
        }
    }
    validate_mesh(&mesh, stop)?;
    if crate::mesh_fabrication::signed_volume(&mesh, stop)? <= 0. {
        return Err("閉じた地形模型の体積が正ではありません。".into());
    }
    Ok(mesh)
}

#[derive(Debug, Serialize)]
pub struct Contour {
    pub elevation_m: f64,
    /// Unjoined segments on the actual top mesh, not on the model base.
    pub segments_mm: Vec<[P; 2]>,
}

/// Intersect the exact rendered triangles with horizontal planes. Shared-edge
/// intersections use canonical vertex IDs, and equal-height duplicate edges are
/// removed. Flat plateaus have no unique contour interior.
pub fn contours(
    mesh: &Mesh,
    frame: &Frame,
    levels: &[f64],
    stop: Stop<'_>,
) -> Result<Vec<Contour>, String> {
    frame.validate()?;
    cancelled(stop)?;
    validate_mesh(mesh, stop)?;
    if levels.len() > 16 || mesh.triangles.len().saturating_mul(levels.len()) > 2_100_000 {
        return Err("等高線の計算量上限です。".into());
    }
    let mut result = Vec::new();
    let mut total = 0;
    for &level in levels {
        if !finite(level, 100_000.) {
            return Err("等高線標高が範囲外です。".into());
        }
        let z = (level - frame.elevation_origin_m) * frame.mm_per_m;
        let mut keys = BTreeSet::new();
        let mut segments = Vec::new();
        for (i, t) in mesh.triangles.iter().enumerate() {
            if i.is_multiple_of(256) {
                cancelled(stop)?;
            }
            let mut hits = BTreeMap::new();
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let (a, b) = (a.min(b), a.max(b));
                let p = mesh.vertices[a as usize];
                let q = mesh.vertices[b as usize];
                if (p[2] < z) == (q[2] < z) {
                    continue;
                }
                let (key, hit) = if p[2] == z {
                    ((a, a), p)
                } else if q[2] == z {
                    ((b, b), q)
                } else {
                    let f = (z - p[2]) / (q[2] - p[2]);
                    (
                        (a, b),
                        [p[0] + f * (q[0] - p[0]), p[1] + f * (q[1] - p[1]), z],
                    )
                };
                hits.insert(key, hit);
            }
            let mut it = hits.into_iter();
            if let (Some((a, p)), Some((b, q))) = (it.next(), it.next())
                && p != q
                && keys.insert((a, b))
            {
                total += 1;
                if total > MAX_SEGMENTS {
                    return Err("等高線の出力上限です。".into());
                }
                segments.push([p, q]);
            }
        }
        result.push(Contour {
            elevation_m: level,
            segments_mm: segments,
        });
    }
    Ok(result)
}

#[derive(Debug, Serialize)]
pub struct FeaturePath {
    pub feature: usize,
    pub role: &'static str,
    pub closed: bool,
    pub points_mm: Vec<P>,
}

impl FeaturePath {
    /// Convert the sampled path to the existing runtime polyline representation.
    pub fn curve(&self) -> Curve {
        Curve {
            points: self.points_mm.clone(),
            closed: self.closed,
            geometry: None,
        }
    }
}

fn path_points(
    coordinates: &Json,
    frame: &Frame,
    dem: &Dem,
    feature: usize,
    role: &'static str,
    stop: Stop<'_>,
) -> Result<FeaturePath, String> {
    let positions = coordinates
        .as_array()
        .ok_or("GeoJSON座標配列がありません。")?;
    let closed = role != "line";
    if positions.len() < if closed { 4 } else { 2 } {
        return Err("GeoJSONの線または環が短すぎます。".into());
    }
    if closed && positions.first() != positions.last() {
        return Err("GeoJSONポリゴンの環が閉じていません。".into());
    }
    let mut points = Vec::new();
    let mut previous: Option<f64> = None;
    for pos in positions {
        cancelled(stop)?;
        let p = pos
            .as_array()
            .filter(|p| p.len() == 2)
            .ok_or("GeoJSONは2Dのみ対応します（標高datumを混同しません）。")?;
        let ll = [
            p[0].as_f64().ok_or("経度が無効です。")?,
            p[1].as_f64().ok_or("緯度が無効です。")?,
        ];
        lon_lat(ll)?;
        if previous.is_some_and(|v| (v - ll[0]).abs() > 180.) {
            return Err("日付変更線を横切る地物は分割してください。".into());
        }
        previous = Some(ll[0]);
        let xy = match frame.crs {
            Crs::Crs84 => ll,
            Crs::WebMercator => mercator_forward(ll)?,
            Crs::LocalMetres => return Err("GeoJSONには地理参照されたDEMが必要です。".into()),
        };
        points.push(frame.project(xy, dem.sample(xy)?)?);
    }
    if closed {
        points.pop();
    }
    Ok(FeaturePath {
        feature,
        role,
        closed,
        points_mm: points,
    })
}

/// RFC 7946 2D lines and polygon boundaries (including holes). Drape only
/// vertices; segments are straight, not continuously terrain-conforming.
pub fn geojson_paths(
    text: &str,
    frame: &Frame,
    dem: &Dem,
    stop: Stop<'_>,
) -> Result<Vec<FeaturePath>, String> {
    cancelled(stop)?;
    frame.validate()?;
    if frame.crs == Crs::LocalMetres || text.len() > MAX_BYTES {
        return Err("GeoJSONのCRSまたは入力サイズが非対応です。".into());
    }
    let root: Json = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if root.get("crs").is_some() {
        return Err("GeoJSONの旧crs指定は非対応です。".into());
    }
    let features: Vec<&Json> = match root["type"].as_str() {
        Some("FeatureCollection") => {
            let a = root["features"]
                .as_array()
                .ok_or("featuresがありません。")?;
            if a.len() > 1024 {
                return Err("GeoJSON地物数上限1024です。".into());
            }
            if a.iter().any(|f| f["type"] != "Feature") {
                return Err("FeatureCollectionにはFeatureだけを指定してください。".into());
            }
            a.iter().collect()
        }
        _ => vec![&root],
    };
    let mut paths = Vec::new();
    let mut count = 0usize;
    for (index, feature) in features.into_iter().enumerate() {
        cancelled(stop)?;
        if feature.get("crs").is_some() {
            return Err("GeoJSONの旧crs指定は非対応です。".into());
        }
        let geometry = if feature["type"] == "Feature" {
            &feature["geometry"]
        } else {
            feature
        };
        if geometry.get("crs").is_some() {
            return Err("GeoJSONの旧crs指定は非対応です。".into());
        }
        let c = &geometry["coordinates"];
        let mut add = |coordinates: &Json, role: &'static str| -> Result<(), String> {
            let n = coordinates
                .as_array()
                .ok_or("GeoJSON座標配列がありません。")?
                .len();
            count = count
                .checked_add(n)
                .filter(|&n| n <= 4096)
                .ok_or("GeoJSON座標数上限4096です。")?;
            paths.push(path_points(coordinates, frame, dem, index, role, stop)?);
            Ok(())
        };
        match geometry["type"].as_str() {
            Some("LineString") => add(c, "line")?,
            Some("MultiLineString") => {
                for line in c
                    .as_array()
                    .filter(|a| !a.is_empty())
                    .ok_or("空の線です。")?
                {
                    add(line, "line")?;
                }
            }
            Some("Polygon") | Some("MultiPolygon") => {
                let polygons: Vec<&Json> = if geometry["type"] == "Polygon" {
                    vec![c]
                } else {
                    c.as_array()
                        .filter(|a| !a.is_empty())
                        .ok_or("空の面です。")?
                        .iter()
                        .collect()
                };
                for polygon in polygons {
                    for (j, ring) in polygon
                        .as_array()
                        .filter(|a| !a.is_empty())
                        .ok_or("空の環です。")?
                        .iter()
                        .enumerate()
                    {
                        add(ring, if j == 0 { "outer" } else { "hole" })?;
                    }
                }
            }
            _ => return Err("GeoJSONの形状型が非対応です（線・面境界のみ）。".into()),
        }
    }
    Ok(paths)
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SolarRequest {
    pub latitude_deg: f64,
    pub longitude_deg: f64,
    pub start_utc: i64,
    pub step_seconds: u32,
    pub samples: u32,
    /// East, north, up model millimetres. Start of ray, not a surface normal.
    pub point_mm: P,
}

#[derive(Debug, Serialize)]
pub struct Exposure {
    pub geometric_daylight_hours: f64,
    pub unoccluded_hours_in_mesh: f64,
    pub daylight_samples: u32,
    pub unoccluded_samples: u32,
    pub first_direction_enu: P,
}

/// Reuse the existing NOAA-style SolarDirection node and triangle ray predicate.
/// Midpoint sampling; no refraction, irradiance, weather, or certification.
pub fn solar_exposure(
    mesh: &Mesh,
    request: &SolarRequest,
    stop: Stop<'_>,
) -> Result<Exposure, String> {
    validate_mesh(mesh, stop)?;
    cancelled(stop)?;
    lon_lat([request.longitude_deg, request.latitude_deg])?;
    if !(2..=3600).contains(&request.step_seconds)
        || !request.step_seconds.is_multiple_of(2)
        || !(1..=1440).contains(&request.samples)
        || u64::from(request.step_seconds) * u64::from(request.samples) > 86_400
        || mesh
            .triangles
            .len()
            .saturating_mul(request.samples as usize)
            > 4_000_000
        || !request.point_mm.iter().all(|&v| finite(v, 1e9))
    {
        return Err("日照サンプル数・時間・点または計算量が範囲外です。".into());
    }
    let mut result = Exposure {
        geometric_daylight_hours: 0.,
        unoccluded_hours_in_mesh: 0.,
        daylight_samples: 0,
        unoccluded_samples: 0,
        first_direction_enu: [0.; 3],
    };
    for k in 0..request.samples {
        cancelled(stop)?;
        let step = i64::from(request.step_seconds);
        let utc = request
            .start_utc
            .checked_add(i64::from(k) * step + step / 2)
            .filter(|&v| (-62_135_596_800..=253_402_300_799).contains(&v))
            .ok_or("UTC時刻が範囲外です。")?;
        let args = [
            Value::Number(utc as f64),
            Value::Number(request.latitude_deg),
            Value::Number(request.longitude_deg),
        ];
        let [time, lat, lon] = &args;
        let values =
            crate::time_view_nodes::run(NodeKind::SolarDirection, &[time, lat, lon], stop)?;
        let [Value::Point(direction)] = values.as_slice() else {
            return Err("太陽方向の出力契約が変わりました。".into());
        };
        if k == 0 {
            result.first_direction_enu = *direction;
        }
        if direction[2] <= 0. {
            continue;
        }
        result.daylight_samples += 1;
        let mut blocked = false;
        for (j, face) in mesh.triangles.iter().enumerate() {
            if j.is_multiple_of(256) {
                cancelled(stop)?;
            }
            let triangle = face.map(|v| mesh.vertices[v as usize]);
            if ray_triangle(request.point_mm, *direction, triangle).is_some() {
                blocked = true;
                break;
            }
        }
        if !blocked {
            result.unoccluded_samples += 1;
        }
    }
    let hours = f64::from(request.step_seconds) / 3600.;
    result.geometric_daylight_hours = f64::from(result.daylight_samples) * hours;
    result.unoccluded_hours_in_mesh = f64::from(result.unoccluded_samples) * hours;
    Ok(result)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    frame: Frame,
    dem_ascii: String,
    vertical_datum: String,
    source_terms: String,
    #[serde(default)]
    contour_levels_m: Vec<f64>,
    geojson: Option<String>,
    base_elevation_m: Option<f64>,
    solar: Option<SolarRequest>,
}

/// Export an explicit local request to existing OBJ/STL writer; no implicit
/// file paths or downloads inside data. Result includes coordinate metadata.
pub fn export_request(bytes: &[u8], destination: &Path, stop: Stop<'_>) -> Result<Json, String> {
    cancelled(stop)?;
    if bytes.len() > MAX_BYTES {
        return Err("地形リクエストが1 MiBを超えています。".into());
    }
    let r: Request = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if [&r.vertical_datum, &r.source_terms]
        .iter()
        .any(|s| s.trim().is_empty() || s.len() > 4096)
    {
        return Err("標高基準・データ利用条件を明示してください。".into());
    }
    let format = match destination.extension().and_then(|v| v.to_str()) {
        Some(s) if s.eq_ignore_ascii_case("obj") => OutputFormat::Obj,
        Some(s) if s.eq_ignore_ascii_case("stl") && r.base_elevation_m.is_some() => {
            OutputFormat::StlBinary
        }
        _ => return Err("OBJ、または底面を指定したSTLを選択してください。".into()),
    };
    let dem = Dem::parse(&r.dem_ascii, stop)?;
    let surface = dem.surface(&r.frame, stop)?;
    let contours = contours(&surface, &r.frame, &r.contour_levels_m, stop)?;
    let features = r
        .geojson
        .as_deref()
        .map(|s| geojson_paths(s, &r.frame, &dem, stop))
        .transpose()?;
    let solar = if let Some(s) = &r.solar {
        if dem.missing() != 0 {
            return Err("欠損DEMの日照を評価できません。".into());
        }
        if r.frame.crs != Crs::LocalMetres && ([s.longitude_deg, s.latitude_deg] != r.frame.origin)
        {
            return Err("日照の地理座標は局所座標原点と一致させてください。".into());
        }
        Some(solar_exposure(&surface, s, stop)?)
    } else {
        None
    };
    let closed = r.base_elevation_m.is_some();
    let mesh = if let Some(base) = r.base_elevation_m {
        if dem.missing() != 0 {
            return Err("欠損DEMを閉じた模型に変換できません。".into());
        }
        if !finite(base, 100_000.) {
            return Err("底面標高が範囲外です。".into());
        }
        close_surface(
            surface,
            (base - r.frame.elevation_origin_m) * r.frame.mm_per_m,
            stop,
        )?
    } else {
        surface
    };
    // Binary STL narrows coordinates to f32. Refuse topology collapse in
    // those actual stored coordinates before replacing the destination.
    let mut stl_vertex_error_mm = None;
    let mut stl_volume_mm3 = None;
    if format == OutputFormat::StlBinary {
        let mut quantized = mesh.clone();
        let mut max_error: f64 = 0.;
        for (i, p) in quantized.vertices.iter_mut().enumerate() {
            if i.is_multiple_of(256) {
                cancelled(stop)?;
            }
            let q = p.map(|x| f64::from(x as f32));
            let error = (q[0] - p[0]).hypot(q[1] - p[1]).hypot(q[2] - p[2]);
            max_error = max_error.max(error);
            *p = q;
        }
        let audit = crate::mesh_fabrication::audit(&quantized, stop)?;
        if !audit.closed_oriented() || audit.duplicate_vertices != 0 {
            return Err(
                "STLの32bit座標丸めで地形模型の位相が破損します。OBJを使用してください。".into(),
            );
        }
        let volume = crate::mesh_fabrication::signed_volume(&quantized, stop)?;
        if volume <= 0. {
            return Err("STLの32bit座標で正の体積を保持できません。".into());
        }
        stl_vertex_error_mm = Some(max_error);
        stl_volume_mm3 = Some(volume);
    }
    let report = json!({
        "frame": r.frame,
        "model_unit": "mm",
        "elevation_unit": "m",
        "vertical_datum": r.vertical_datum,
        "source_terms": r.source_terms,
        "dimensions": dem.dimensions(),
        "missing_cells": dem.missing(),
        "vertices": mesh.vertices.len(),
        "triangles": mesh.triangles.len(),
        "base_requested": closed,
        "stl_max_vertex_rounding_mm": stl_vertex_error_mm,
        "stl_signed_volume_mm3": stl_volume_mm3,
        "printability_verified": false,
        "contours": contours,
        "feature_paths": features,
        "solar": solar,
        "solar_scene_complete": false,
        "destination": destination.to_string_lossy()
    });
    cancelled(stop)?;
    write_bodies(format, destination, &[mesh], false)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RASTER: &str =
        "ncols 3\nnrows 2\nxllcorner 0\nyllcorner 0\ncellsize 10\n20 30 40\n0 10 20";
    fn local() -> Frame {
        Frame {
            crs: Crs::LocalMetres,
            origin: [5., 5.],
            elevation_origin_m: 0.,
            mm_per_m: 1.,
        }
    }

    #[test]
    fn terrain_plane_and_contours() {
        let d = Dem::parse(RASTER, &|| false).unwrap();
        assert_eq!(d.dimensions(), [3, 2]);
        assert_eq!(d.sample([10., 10.]).unwrap(), 15.);
        assert!(d.sample([4., 10.]).is_err());
        let m = d.surface(&local(), &|| false).unwrap();
        assert_eq!(m.vertices.len(), 6);
        assert_eq!(m.triangles.len(), 4);
        let lines = contours(&m, &local(), &[15.], &|| false).unwrap();
        assert!(!lines[0].segments_mm.is_empty());
        let mut length = 0.;
        for [p, q] in &lines[0].segments_mm {
            for v in [p, q] {
                assert!((v[0] + 2. * v[1] - 15.).abs() < 1e-10);
                assert_eq!(v[2], 15.);
            }
            length += (p[0] - q[0]).hypot(p[1] - q[1]);
        }
        assert!((length - 15. * 1.25_f64.sqrt()).abs() < 1e-10);
        let closed = close_surface(m, -5., &|| false).unwrap();
        assert_eq!(closed.vertices.len(), 12);
        assert_eq!(closed.triangles.len(), 20);
        assert!(
            edge_map(&closed.triangles, &|| false)
                .unwrap()
                .values()
                .all(|e| { e.len() == 2 && e[0].from == e[1].to && e[0].to == e[1].from })
        );
    }

    #[test]
    fn missing_limits_and_cancellation() {
        let d = Dem::parse(&RASTER.replace("40", "-9999"), &|| false).unwrap();
        assert_eq!(d.missing(), 1);
        assert_eq!(d.surface(&local(), &|| false).unwrap().triangles.len(), 2);
        assert!(d.sample([22., 10.]).is_err());
        assert!(Dem::parse(&RASTER.replace("ncols 3", "ncols 65536"), &|| false).is_err());
        assert!(Dem::parse(&format!("{RASTER} 1"), &|| false).is_err());
        assert!(Dem::parse(&RASTER.replace("20 30", "NaN 30"), &|| false).is_err());
        assert!(Dem::parse(RASTER, &|| true).is_err());
        assert!(d.surface(&local(), &|| true).is_err());
    }

    #[test]
    fn geographic_reference_and_mercator() {
        let mut frame = Frame {
            crs: Crs::Crs84,
            origin: [139., 35.],
            elevation_origin_m: 100.,
            mm_per_m: 1.,
        };
        // Independent PROJ WGS84 cart -> topocentric reference, height=0.
        let p = frame.project([139.01, 35.01], 123.).unwrap();
        assert!((p[0] - 912.770_617_534).abs() < 1e-6);
        assert!((p[1] - 1_109.452_342_821).abs() < 1e-6);
        assert_eq!(p[2], 23.);
        assert!(frame.project([-41., -35.], 123.).is_err());
        let xy = mercator_forward([139.01, 35.01]).unwrap();
        frame.crs = Crs::WebMercator;
        let q = frame.project(xy, 123.).unwrap();
        assert!((q[0] - p[0]).abs() < 1e-6 && (q[1] - p[1]).abs() < 1e-6);
        assert!(mercator_forward([0., 90.]).is_err());
    }

    #[test]
    fn geojson_drape_and_unsupported() {
        let d = Dem::parse(
            "ncols 2 nrows 2 xllcenter 139 yllcenter 35 cellsize .01 10 10 10 10",
            &|| false,
        )
        .unwrap();
        let frame = Frame {
            crs: Crs::Crs84,
            origin: [139., 35.],
            elevation_origin_m: 0.,
            mm_per_m: 1.,
        };
        let line = r#"{"type":"LineString","coordinates":[[139.001,35.001],[139.009,35.009]]}"#;
        let paths = geojson_paths(line, &frame, &d, &|| false).unwrap();
        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0].points_mm[0][2], 10.);
        assert!(paths[0].points_mm[1][0] > paths[0].points_mm[0][0]);
        assert!(!paths[0].curve().closed);
        let polygon = r#"{"type":"Polygon","coordinates":[[[139.001,35.001],[139.009,35.001],[139.009,35.009],[139.001,35.009],[139.001,35.001]],[[139.003,35.003],[139.003,35.007],[139.007,35.007],[139.007,35.003],[139.003,35.003]]]}"#;
        let rings = geojson_paths(polygon, &frame, &d, &|| false).unwrap();
        assert_eq!(rings.len(), 2);
        assert_eq!(rings[0].role, "outer");
        assert_eq!(rings[1].role, "hole");
        assert!(rings[1].curve().closed);
        assert_eq!(rings[1].points_mm.len(), 4);
        assert!(
            geojson_paths(
                r#"{"type":"Point","coordinates":[139,35]}"#,
                &frame,
                &d,
                &|| false
            )
            .is_err()
        );
        assert!(
            geojson_paths(
                r#"{"type":"LineString","coordinates":[[139,35,1],[139.005,35.005,1]]}"#,
                &frame,
                &d,
                &|| false
            )
            .is_err()
        );
    }

    #[test]
    fn solar_reference_and_blocked_ray() {
        // NREL SPA appendix A.5 reference at 2003-10-17 19:30:30 UTC.
        let r = SolarRequest {
            latitude_deg: 39.742476,
            longitude_deg: -105.1786,
            start_utc: 1_066_419_029,
            step_seconds: 2,
            samples: 1,
            point_mm: [0.; 3],
        };
        let result = solar_exposure(&Mesh::default(), &r, &|| false).unwrap();
        let [e, n, u] = result.first_direction_enu;
        assert!((e.atan2(n).to_degrees().rem_euclid(360.) - 194.34024).abs() < 0.5);
        assert!((u.asin().to_degrees() - 39.88838).abs() < 0.5);
        assert_eq!(result.unoccluded_samples, 1);
        let roof = Mesh {
            vertices: vec![
                [-10., -10., 1.],
                [10., -10., 1.],
                [10., 10., 1.],
                [-10., 10., 1.],
            ],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        };
        let blocked = solar_exposure(&roof, &r, &|| false).unwrap();
        assert_eq!(blocked.daylight_samples, 1);
        assert_eq!(blocked.unoccluded_samples, 0);
        assert_eq!(blocked.unoccluded_hours_in_mesh, 0.);
        assert!(solar_exposure(&roof, &r, &|| true).is_err());
        let degenerate = Mesh {
            vertices: vec![[0.; 3]],
            triangles: vec![[0, 0, 0]],
        };
        assert!(solar_exposure(&degenerate, &r, &|| false).is_err());
        let mut night = r.clone();
        night.start_utc -= 43_200;
        assert_eq!(
            solar_exposure(&roof, &night, &|| false)
                .unwrap()
                .daylight_samples,
            0
        );
    }
}
