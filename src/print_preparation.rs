//! Print preparation without modifying the slicer or inventing firmware commands.
use crate::gcode_job::{GcodeJob, MAX_COLOR_CHANGES, Op, PathKind, dist3};
use crate::mesh_fabrication::audit;
use crate::model::Mesh;
use crate::polygon_triangulation::triangulate;

fn checkpoint(stop: &dyn Fn() -> bool) -> Result<(), String> {
    if stop() {
        Err("計算を停止しました。".into())
    } else {
        Ok(())
    }
}
fn positive(x: f64) -> bool {
    x.is_finite() && x > 0.0 && x <= 1000.0
}

/// Time and extrusion material by the existing path classification. Travel,
/// retraction and dwell are separate, so their time is not double-counted.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Usage {
    pub seconds: f64,
    pub filament_mm: f64,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Breakdown {
    /// Outer, inner, infill, spiral; unclassified roles are NOT inferred.
    pub print: [Usage; 4],
    pub travel: Usage,
    pub retract: Usage,
    pub dwell: Usage,
}
impl Breakdown {
    pub fn buckets(&self) -> [Usage; 7] {
        [
            self.print[0],
            self.print[1],
            self.print[2],
            self.print[3],
            self.travel,
            self.retract,
            self.dwell,
        ]
    }
}
pub fn breakdown(job: &GcodeJob, stop: &dyn Fn() -> bool) -> Result<Breakdown, String> {
    checkpoint(stop)?;
    job.check_limits()?;
    job.printer.validate()?;
    job.profile.validate()?;
    let mut out = Breakdown::default();
    job.walk(stop, &mut |m| {
        let (bucket, distance, material) = match m.op {
            Op::Print => {
                let kind = match m.kind {
                    PathKind::Outer => 0,
                    PathKind::Inner => 1,
                    PathKind::Infill => 2,
                    PathKind::Spiral => 3,
                };
                (&mut out.print[kind], dist3(m.from, m.to), m.e)
            }
            Op::Travel => (&mut out.travel, dist3(m.from, m.to), 0.0),
            Op::Retract | Op::Unretract => (&mut out.retract, m.e.abs(), 0.0),
            Op::Dwell(ms) => {
                out.dwell.seconds += f64::from(ms) / 1000.0;
                return Ok(());
            }
            Op::Layer => return Ok(()),
        };
        if !distance.is_finite() || !material.is_finite() || !m.feed.is_finite() || m.feed <= 0.0 {
            return Err("経路の距離・押出量・速度が不正です。".into());
        }
        bucket.seconds += distance / m.feed;
        bucket.filament_mm += material;
        Ok(())
    })?;
    checkpoint(stop)?;
    Ok(out)
}

/// Height boundaries are measured from the design bed plane, not nozzle top.
/// A transition takes effect at the first layer whose bottom is >= boundary.
/// Packed RGB values are 0xRRGGBB; assignment is a plan, not an AMS command.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorPlan {
    pub changes: Vec<u32>,
    pub colors: Vec<u32>,
    pub starts_mm: Vec<f64>,
    pub enough_filaments: bool,
}
impl ColorPlan {
    pub fn report(&self) -> String {
        let mut s =
            String::from("色替え計画（層の開始高さへ切り上げ、層番号は0始まり。実機未確認）");
        for (i, ((layer, height), color)) in std::iter::once(0)
            .chain(self.changes.iter().copied())
            .zip(self.starts_mm.iter())
            .zip(self.colors.iter())
            .enumerate()
        {
            s.push_str(&format!(
                "\n層 {layer}: Z={height:.6} mm, #{color:06X}, フィラメント {}",
                i + 1
            ));
        }
        if !self.enough_filaments {
            s.push_str("\n警告: フィラメント本数不足。自動設定しません。");
        } else if let Ok(setting) = self.filament_colour_setting() {
            s.push_str(&format!("\n3MF の色割り当て（filament_colour）: {setting}"));
        }
        s
    }

    /// Bambu filament preset fragment for this plan: one `#RRGGBB` per colour, in slot
    /// order, so the 3MF colour list matches the M600 changes written from the same plan.
    /// Refused unless every colour has a filament slot. No AMS mapping is implied.
    pub fn filament_colour_setting(&self) -> Result<serde_json::Value, String> {
        if !self.enough_filaments {
            return Err(
                "フィラメント本数が色数に足りないため、3MF の色割り当てを作りません。".into(),
            );
        }
        if self.colors.is_empty() || self.colors.iter().any(|&c| c > 0xFF_FF_FF) {
            return Err("色が不正です。".into());
        }
        let list: Vec<String> = self.colors.iter().map(|c| format!("#{c:06X}")).collect();
        Ok(serde_json::json!({ "filament_colour": list }))
    }
}
pub fn color_plan(
    job: &GcodeJob,
    boundaries: &[f64],
    colors: &[u32],
    available: usize,
    stop: &dyn Fn() -> bool,
) -> Result<ColorPlan, String> {
    checkpoint(stop)?;
    job.check_limits()?;
    let count = job.layer_count() as usize;
    if !(2..=crate::gcode::MAX_LAYERS).contains(&count)
        || job.slices.len() != count
        || boundaries.len() > MAX_COLOR_CHANGES
        || colors.len() != boundaries.len() + 1
        || colors.iter().any(|&c| c > 0xFF_FF_FF)
    {
        return Err("平面スライスと境界数+1個のRGB色が必要です。".into());
    }
    let mut starts = vec![0.0];
    let mut prev = 0.0;
    for (i, slice) in job.slices.iter().enumerate() {
        if !slice.z_top.is_finite() || slice.z_top <= prev {
            return Err("スライス高さが単調増加ではありません。".into());
        }
        prev = slice.z_top;
        if i + 1 < count {
            starts.push(prev);
        }
    }
    let mut seen = vec![false; count];
    let mut last = 0;
    for path in &job.paths {
        checkpoint(stop)?;
        let i = path.layer as usize;
        if i >= count
            || i < last
            || path.kind == PathKind::Spiral
            || path.pts.len() < 2
            || path
                .pts
                .iter()
                .any(|p| !p[2].is_finite() || (p[2] - job.slices[i].z_top).abs() > 1e-6)
        {
            return Err(
                "連続した平面印刷層が必要です。非平面・らせん・欠損層は未対応です。".into(),
            );
        }
        last = i;
        seen[i] = true;
    }
    if seen.contains(&false) {
        return Err("空の印刷層があります。".into());
    }
    let mut changes = Vec::new();
    let mut heights = vec![0.0];
    let mut previous = 0.0;
    for &boundary in boundaries {
        if !boundary.is_finite() || boundary <= previous {
            return Err("色の境界高さは正で単調増加にしてください。".into());
        }
        previous = boundary;
        let layer = starts.partition_point(|z| *z + 1e-9 < boundary);
        if layer == 0 || layer >= count || changes.last() == Some(&(layer as u32)) {
            return Err("同じ層に複数の色境界があるか、最終層を超えています。".into());
        }
        changes.push(layer as u32);
        heights.push(starts[layer]);
    }
    Ok(ColorPlan {
        changes,
        colors: colors.to_vec(),
        starts_mm: heights,
        enough_filaments: available >= colors.len(),
    })
}

/// Positive independent scale factors around an explicit datum. The same
/// triangle indices are retained; this is not an arbitrary shell offset.
pub fn scale_mesh(
    mesh: &Mesh,
    factors: [f64; 3],
    datum: [f64; 3],
    stop: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    checkpoint(stop)?;
    if !factors.iter().all(|&s| positive(s) && s >= 0.001) || !datum.iter().all(|v| v.is_finite()) {
        return Err("倍率または基準点が不正です。".into());
    }
    if !audit(mesh, stop)?.closed_oriented() {
        return Err("閉じた向きの揃ったメッシュが必要です。".into());
    }
    let mut out = mesh.clone();
    if factors != [1.0; 3] {
        for (i, p) in out.vertices.iter_mut().enumerate() {
            if i % 256 == 0 {
                checkpoint(stop)?;
            }
            for a in 0..3 {
                p[a] = datum[a] + (p[a] - datum[a]) * factors[a];
            }
            if !p.iter().all(|v| v.is_finite()) {
                return Err("補正後の座標が不正です。".into());
            }
        }
    }
    if !audit(&out, stop)?.closed_oriented() {
        return Err("補正後のトポロジーが不正です。".into());
    }
    Ok(out)
}

/// Nominal circular through-hole coupon. Diameter correction is diametric,
/// not radial; the polygon has exact specified diameter along X and Y.
pub fn hole_coupon(
    diameter: f64,
    delta: f64,
    outer: f64,
    height: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    checkpoint(stop)?;
    let d = diameter + delta;
    if !positive(diameter) || !positive(d) || !positive(outer) || !positive(height) || d >= outer {
        return Err("補正後の穴径・外径・高さが不正です。".into());
    }
    const N: usize = 128;
    let mut mesh = Mesh {
        vertices: Vec::with_capacity(N * 4),
        triangles: Vec::with_capacity(N * 8),
    };
    for (radius, z) in [
        (outer / 2.0, 0.0),
        (d / 2.0, 0.0),
        (outer / 2.0, height),
        (d / 2.0, height),
    ] {
        for i in 0..N {
            let a = std::f64::consts::TAU * i as f64 / N as f64;
            mesh.vertices.push([radius * a.cos(), radius * a.sin(), z]);
        }
    }
    for i in 0..N {
        let j = (i + 1) % N;
        let [a, b, c, e] = [i, i + N, i + 2 * N, i + 3 * N].map(|x| x as u32);
        let [aa, bb, cc, ee] = [j, j + N, j + 2 * N, j + 3 * N].map(|x| x as u32);
        mesh.triangles.extend([
            [a, b, bb],
            [a, bb, aa],
            [c, ee, e],
            [c, cc, ee],
            [a, aa, cc],
            [a, cc, c],
            [b, ee, bb],
            [b, e, ee],
        ]);
    }
    checked_mesh(mesh, stop)
}

fn checked_mesh(mesh: Mesh, stop: &dyn Fn() -> bool) -> Result<Mesh, String> {
    if !audit(&mesh, stop)?.closed_oriented() {
        return Err("試験体が水密ではありません。".into());
    }
    Ok(mesh)
}

/// Extrude a counterclockwise X/Z profile along +Y; reuse the bounded planar
/// triangulator rather than a triangle fan on concave calibration shapes.
fn prism(profile: &[[f64; 2]], width: f64, stop: &dyn Fn() -> bool) -> Result<Mesh, String> {
    checkpoint(stop)?;
    if !positive(width) || profile.iter().flatten().any(|x| !x.is_finite()) {
        return Err("試験体の寸法が不正です。".into());
    }
    let mut vertices: Vec<_> = profile.iter().map(|p| [p[0], 0.0, p[1]]).collect();
    let base = triangulate(&vertices, stop)?;
    let n = vertices.len() as u32;
    vertices.extend(profile.iter().map(|p| [p[0], width, p[1]]));
    let mut triangles = Vec::new();
    for t in base {
        let [a, b, c] = t.map(|x| x as u32);
        triangles.extend([[a, b, c], [a + n, c + n, b + n]]);
    }
    for a in 0..n {
        let b = (a + 1) % n;
        triangles.extend([[a, a + n, b + n], [a, b + n, b]]);
    }
    checked_mesh(
        Mesh {
            vertices,
            triangles,
        },
        stop,
    )
}

/// Single watertight bridge coupon with independently specified clear span.
pub fn bridge(
    span: f64,
    wall: f64,
    clear_height: f64,
    width: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    if ![span, wall, clear_height, width].into_iter().all(positive) {
        return Err("ブリッジ寸法が不正です。".into());
    }
    let x = span + 2.0 * wall;
    let z = clear_height + wall;
    prism(
        &[
            [0., 0.],
            [wall, 0.],
            [wall, clear_height],
            [wall + span, clear_height],
            [wall + span, 0.],
            [x, 0.],
            [x, z],
            [0., z],
        ],
        width,
        stop,
    )
}

/// Temperature-tower geometry only; the operator configures temperatures in
/// their slicer. Each step is height mm, with a progressively reduced width.
pub fn stepped_tower(
    base: f64,
    width: f64,
    height: f64,
    step: f64,
    count: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    if ![base, width, height, step].into_iter().all(positive)
        || !(2..=32).contains(&count)
        || base <= step * (count - 1) as f64
    {
        return Err("段の寸法または数が不正です。".into());
    }
    let mut p = vec![[0., 0.], [base, 0.]];
    for i in 0..count {
        let x = base - step * i as f64;
        let z = height * (i + 1) as f64;
        p.push([x, z]);
        if i + 1 < count {
            p.push([x - step, z]);
        }
    }
    p.push([0., height * count as f64]);
    prism(&p, width, stop)
}

/// Stepped wall thickness, smallest at the uppermost segment.
pub fn wall_coupon(
    min_wall: f64,
    increment: f64,
    step_height: f64,
    width: f64,
    count: usize,
    stop: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    if !positive(min_wall) || !(2..=32).contains(&count) || !positive(increment) {
        return Err("壁厚の寸法または数が不正です。".into());
    }
    stepped_tower(
        min_wall + increment * (count - 1) as f64,
        width,
        step_height,
        increment,
        count,
        stop,
    )
}

/// Sloped underside, angle measured from the vertical (0=vertical wall).
pub fn overhang(
    angle: f64,
    rise: f64,
    wall: f64,
    width: f64,
    stop: &dyn Fn() -> bool,
) -> Result<Mesh, String> {
    if !angle.is_finite()
        || !(0.0..=80.0).contains(&angle)
        || ![rise, wall, width].into_iter().all(positive)
    {
        return Err("張り出し角または寸法が不正です。".into());
    }
    let shift = rise * angle.to_radians().tan();
    prism(
        &[[0., 0.], [wall, 0.], [wall + shift, rise], [shift, rise]],
        width,
        stop,
    )
}
/// Nominal bounding size check, not printer clearance/collision certification.
pub fn fit(mesh: &Mesh, bed: [f64; 3]) -> Result<(), String> {
    if mesh.vertices.is_empty() || !bed.into_iter().all(positive) {
        return Err("造形範囲が不正です。".into());
    }
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in &mesh.vertices {
        for a in 0..3 {
            if !p[a].is_finite() {
                return Err("座標が不正です。".into());
            }
            lo[a] = lo[a].min(p[a]);
            hi[a] = hi[a].max(p[a]);
        }
    }
    if (0..3).any(|a| hi[a] - lo[a] > bed[a] + 1e-9) {
        return Err("試験体がベッド寸法を超えています。".into());
    }
    Ok(())
}

/// Small-deflection linear elastic cantilever approximation, epsilon=1.5*t*y/L².
/// User supplies allowable strain as a fraction; no generic material guarantee.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SnapFit {
    pub strain: f64,
    pub minimum_length: f64,
    pub exceeds_limit: bool,
}
pub fn snap_fit(
    length: f64,
    thickness: f64,
    width: f64,
    hook: f64,
    allowable: f64,
    stop: &dyn Fn() -> bool,
) -> Result<(Mesh, SnapFit), String> {
    if ![length, thickness, width, hook].into_iter().all(positive)
        || !allowable.is_finite()
        || allowable <= 0.0
        || allowable >= 1.0
        || hook > length / 4.0
    {
        return Err("爪寸法・許容ひずみが不正です。".into());
    }
    let strain = 1.5 * thickness * hook / length.powi(2);
    let minimum_length = (1.5 * thickness * hook / allowable).sqrt();
    let h = thickness.min(length / 4.0);
    let mesh = prism(
        &[
            [0., 0.],
            [length, 0.],
            [length, thickness + hook],
            [length - h, thickness + hook],
            [length - h, thickness],
            [0., thickness],
        ],
        width,
        stop,
    )?;
    Ok((
        mesh,
        SnapFit {
            strain,
            minimum_length,
            exceeds_limit: strain > allowable,
        },
    ))
}

/// ISO metric coarse tap-drill reference (major diameter minus pitch).
/// Heat-set inserts are product-specific: caller must supply the manufacturer's
/// recommended pilot diameter rather than silently using the metal tap size.
pub fn screw_hole(nominal: f64, depth: f64, insert_pilot: Option<f64>) -> Result<[f64; 2], String> {
    let pitch = match nominal {
        2.0 => 0.4,
        2.5 => 0.45,
        3.0 => 0.5,
        4.0 => 0.7,
        5.0 => 0.8,
        6.0 => 1.0,
        _ => return Err("M2、M2.5、M3、M4、M5、M6 を選択してください。".into()),
    };
    let d = insert_pilot.unwrap_or(nominal - pitch);
    if !positive(depth) || !positive(d) || insert_pilot.is_some_and(|v| v <= nominal) {
        return Err("下穴寸法が不正です。インサートはメーカー指定径を入力してください。".into());
    }
    Ok([d, depth])
}

/** Manufacturer-specific reference holes, not universal fit or strength guarantees.
 * Heat-set: CNC Kitchen Dimensions & Design Guidelines, metric standard-length
 * products. Wire: OSG Technical Data 14-3, cutting tap pilot diameter.
 * The specified depth is the hole depth, not the effective thread engagement.
 */
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertReference {
    CncKitchenStandardBlind,
    OsgWireInsert,
}

pub fn reference_insert_hole(
    nominal: f64,
    depth: f64,
    reference: InsertReference,
) -> Result<[f64; 2], String> {
    let (heat_diameter, length, wire_diameter) = match nominal {
        2.0 => (3.2, 3.0, 2.15),
        2.5 => (4.0, 4.0, 2.65),
        3.0 => (4.0, 5.7, 3.15),
        4.0 => (5.7, 8.1, 4.25),
        5.0 => (6.5, 9.5, 5.25),
        6.0 => (8.1, 12.7, 6.3),
        _ => return Err("M2、M2.5、M3、M4、M5、M6 を選択してください。".into()),
    };
    if !positive(depth) {
        return Err("下穴深さが不正です。".into());
    }
    match reference {
        InsertReference::CncKitchenStandardBlind => {
            let minimum = length + 1.0;
            if depth < minimum {
                return Err(format!(
                    "止まり穴には少なくとも {minimum:.1} mm の深さが必要です。"
                ));
            }
            Ok([heat_diameter, depth])
        }
        InsertReference::OsgWireInsert => Ok([wire_diameter, depth]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gcode_job::{PathSeg, Preset, Printer, Slice};
    #[test]
    fn color_heights_round_up_and_do_not_enable_firmware() {
        let mut job = GcodeJob::new(Printer::from_preset(Preset::BambuA1MiniCorner));
        for i in 0..60 {
            let z = (i + 1) as f64 * 0.2;
            job.slices.push(Slice {
                z_top: z,
                loops: vec![],
            });
            job.paths.push(PathSeg {
                pts: vec![[20., 20., z], [25., 20., z]],
                kind: PathKind::Outer,
                layer: i,
                rank: 0,
                closed: false,
            });
        }
        let p = color_plan(
            &job,
            &[5., 10.01],
            &[0xFF0000, 0x00FF00, 0x0000FF],
            2,
            &|| false,
        )
        .unwrap();
        assert_eq!(p.changes, vec![25, 51]);
        assert!(!p.enough_filaments);
        assert!(!job.printer.can_emit_m600());
        // Too few filaments: no 3MF colour list is produced, and the M600 plan is not applied.
        assert!(p.filament_colour_setting().is_err());
        assert!(!p.report().contains("3MF の色割り当て"));
        // With one slot per colour, the 3MF colour list follows the plan's colour order.
        let ready = color_plan(
            &job,
            &[5., 10.01],
            &[0xFF0000, 0x00FF00, 0x0000FF],
            3,
            &|| false,
        )
        .unwrap();
        assert_eq!(ready.changes, p.changes);
        assert_eq!(
            ready.filament_colour_setting().unwrap(),
            serde_json::json!({ "filament_colour": ["#FF0000", "#00FF00", "#0000FF"] })
        );
        assert!(ready.report().contains("#00FF00"));
        assert!(color_plan(&job, &[5., 5.01, 5.02], &[0, 1, 2, 3], 4, &|| false).is_err());
        assert!(color_plan(&job, &[5.], &[0, 1], 2, &|| true).is_err());
    }
    #[test]
    fn totals_match_existing_estimate_and_hand_calculation() {
        let mut job = GcodeJob::new(Printer::from_preset(Preset::GenericMarlin));
        job.paths.push(PathSeg {
            pts: vec![[20., 20., 0.2], [30., 20., 0.2]],
            kind: PathKind::Outer,
            layer: 0,
            rank: 0,
            closed: false,
        });
        let b = breakdown(&job, &|| false).unwrap();
        let s = job.stats(&|| false).unwrap();
        let sum: f64 = b.buckets().iter().map(|x| x.seconds).sum();
        let material: f64 = b.buckets().iter().map(|x| x.filament_mm).sum();
        assert!((sum - s.seconds).abs() < 1e-9);
        assert!((material - s.filament_mm).abs() < 1e-9);
        assert!(
            (b.print[0].seconds - 10.0 / job.profile.speed_outer.min(job.profile.speed_first))
                .abs()
                < 1e-9
        );
        assert_eq!(b.print[1], Usage::default());
        assert_eq!(b.print[2], Usage::default());
        assert!(breakdown(&job, &|| true).is_err());
    }
    #[test]
    fn reference_insert_sizes_and_minimum_blind_depth() {
        use InsertReference::{CncKitchenStandardBlind, OsgWireInsert};
        for (nominal, heat, minimum, wire) in [
            (2.0, 3.2, 4.0, 2.15),
            (2.5, 4.0, 5.0, 2.65),
            (3.0, 4.0, 6.7, 3.15),
            (4.0, 5.7, 9.1, 4.25),
            (5.0, 6.5, 10.5, 5.25),
            (6.0, 8.1, 13.7, 6.3),
        ] {
            assert_eq!(
                reference_insert_hole(nominal, minimum, CncKitchenStandardBlind).unwrap(),
                [heat, minimum]
            );
            assert!(
                reference_insert_hole(nominal, minimum - 0.01, CncKitchenStandardBlind).is_err()
            );
            assert_eq!(
                reference_insert_hole(nominal, 20.0, OsgWireInsert).unwrap(),
                [wire, 20.0]
            );
        }
        assert!(reference_insert_hole(7.0, 20.0, OsgWireInsert).is_err());
        assert!(reference_insert_hole(3.0, f64::NAN, CncKitchenStandardBlind).is_err());
        assert_eq!(screw_hole(3.0, 8.0, None).unwrap(), [2.5, 8.0]);
    }

    #[test]
    fn coupons_are_watertight_and_dimensioned() {
        let stop = || false;
        let hole = hole_coupon(10., 0.2, 20., 4., &stop).unwrap();
        assert!((hole.vertices[128][0] - hole.vertices[192][0] - 10.2).abs() < 1e-9);
        let scaled = scale_mesh(&hole, [1.01, 1., 1.], [0.; 3], &stop).unwrap();
        assert!((scaled.vertices[0][0] - 10.1).abs() < 1e-9);
        assert_eq!(scale_mesh(&hole, [1.; 3], [0.; 3], &stop).unwrap(), hole);
        assert!(fit(&hole, [19., 20., 4.]).is_err());
        assert!(fit(&hole, [20., 20., 4.]).is_ok());
        for m in [
            bridge(10., 2., 5., 8., &stop).unwrap(),
            stepped_tower(12., 10., 5., 1., 4, &stop).unwrap(),
            wall_coupon(0.4, 0.2, 3., 10., 4, &stop).unwrap(),
            overhang(45., 5., 2., 10., &stop).unwrap(),
        ] {
            assert!(audit(&m, &stop).unwrap().closed_oriented());
            assert!(crate::mesh_fabrication::signed_volume(&m, &stop).unwrap() > 0.0);
        }
        let (m, s) = snap_fit(20., 2., 5., 1., 0.005, &stop).unwrap();
        assert!(audit(&m, &stop).unwrap().closed_oriented());
        assert!((s.strain - 0.0075).abs() < 1e-12 && s.exceeds_limit);
        assert_eq!(screw_hole(3., 8., None).unwrap(), [2.5, 8.]);
        assert_eq!(screw_hole(3., 8., Some(4.2)).unwrap(), [4.2, 8.]);
        assert!(screw_hole(7., 8., None).is_err());
    }
}
