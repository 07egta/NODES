//! Convert static SVG outlines to native NURBS without tessellation.
//! Rational quadratic spans represent elliptical arcs (up to rounding in f64).

use super::path::{Command, MAX_COMMANDS, Point, Res, finite};
use super::{Affine, Aspect, Geometry, Node, Style, SvgDocument, length_px};
use crate::curve_geometry::NurbsCurve;

#[derive(Clone, Debug, PartialEq)]
pub struct CurveSubpath {
    pub start_mm: Point,
    pub closed: bool,
    pub spans: Vec<NurbsCurve>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CurvePath {
    pub id: Option<String>,
    pub subpaths: Vec<CurveSubpath>,
}

fn point3(matrix: Affine, p: Point) -> Res<[f64; 3]> {
    let [x, y] = matrix.apply(p)?;
    Ok([x, y, 0.])
}

fn bezier(matrix: Affine, points: &[Point]) -> Res<NurbsCurve> {
    let controls = points
        .iter()
        .map(|&p| point3(matrix, p))
        .collect::<Res<Vec<_>>>()?;
    NurbsCurve::bezier(controls)
}

fn line(matrix: Affine, a: Point, b: Point, out: &mut Vec<NurbsCurve>) -> Res<()> {
    if a != b {
        out.push(bezier(matrix, &[a, b])?);
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct ArcData {
    radii: Point,
    rotation: f64,
    large: bool,
    sweep: bool,
    end: Point,
}

// SVG 2 endpoint-to-center conversion, followed by rational quadratic pieces
// of at most 90 degrees. The affine transform applies to the control points,
// including shear/reflection, so the conic remains a conic.
fn arc(matrix: Affine, start: Point, data: ArcData, out: &mut Vec<NurbsCurve>) -> Res<()> {
    let ArcData {
        radii: [mut rx, mut ry],
        rotation,
        large,
        sweep,
        end,
    } = data;
    if start == end {
        return Ok(());
    }
    if rx == 0. || ry == 0. {
        return line(matrix, start, end, out);
    }
    let (sin, cos) = rotation.rem_euclid(360.).to_radians().sin_cos();
    let dx = (start[0] - end[0]) / 2.;
    let dy = (start[1] - end[1]) / 2.;
    let px = cos * dx + sin * dy;
    let py = -sin * dx + cos * dy;
    let mut ux = px / rx;
    let mut uy = py / ry;
    let mut length = ux.hypot(uy);
    if !length.is_finite() || length == 0. {
        return Err("SVG: elliptical arc is outside the resolvable numeric range".into());
    }
    if length > 1. {
        rx = finite(rx * length)?;
        ry = finite(ry * length)?;
        ux /= length;
        uy /= length;
        length = 1.;
    }
    let side = if large == sweep { -1. } else { 1. };
    let offset = side * (1. - length * length).max(0.).sqrt();
    let cx = offset * (uy / length);
    let cy = -offset * (ux / length);
    let center = [
        (start[0] + end[0]) / 2. + cos * rx * cx - sin * ry * cy,
        (start[1] + end[1]) / 2. + sin * rx * cx + cos * ry * cy,
    ];
    let (ax, ay) = (ux - cx, uy - cy);
    let angle = ay.atan2(ax);
    let short = 2. * length.asin();
    let magnitude = if large {
        std::f64::consts::TAU - short
    } else {
        short
    };
    let delta = if sweep { magnitude } else { -magnitude };
    if delta == 0. || !delta.is_finite() {
        return Err("SVG: unresolved arc angle".into());
    }
    let count = ((delta.abs() / (std::f64::consts::FRAC_PI_2 + 1e-14)).ceil() as usize).clamp(1, 4);
    let step = delta / count as f64;
    let ellipse = |t: f64, w: f64| -> Point {
        let (s, c) = t.sin_cos();
        [
            center[0] + (cos * rx * c - sin * ry * s) / w,
            center[1] + (sin * rx * c + cos * ry * s) / w,
        ]
    };
    let mut a = start;
    for i in 0..count {
        let t = angle + i as f64 * step;
        let w = (step / 2.).cos();
        let control = ellipse(t + step / 2., w);
        let b = if i + 1 == count {
            end
        } else {
            ellipse(t + step, 1.)
        };
        let controls = vec![
            point3(matrix, a)?,
            point3(matrix, control)?,
            point3(matrix, b)?,
        ];
        out.push(NurbsCurve::new(
            2,
            controls,
            vec![1., w, 1.],
            vec![0., 0., 0., 1., 1., 1.],
        )?);
        a = b;
    }
    Ok(())
}

fn subpath(matrix: Affine, start: Point) -> Res<CurveSubpath> {
    Ok(CurveSubpath {
        start_mm: matrix.apply(start)?,
        closed: false,
        spans: Vec::new(),
    })
}

fn curves(commands: &[Command], matrix: Affine, stop: &dyn Fn() -> bool) -> Res<Vec<CurveSubpath>> {
    let [a, b, c, d, _, _] = matrix.coefficients();
    if a * d - b * c == 0. {
        return Err("SVG: singular transform cannot produce a CAD outline".into());
    }
    let mut result = Vec::new();
    let mut current = [0.; 2];
    let mut initial = current;
    let mut active: Option<CurveSubpath> = None;
    for command in commands {
        if stop() {
            return Err("SVG: cancelled".into());
        }
        if let Command::Move(p) = *command {
            if let Some(previous) = active.take() {
                result.push(previous);
            }
            current = p;
            initial = p;
            active = Some(subpath(matrix, p)?);
            continue;
        }
        if active.is_none() {
            active = Some(subpath(matrix, current)?);
            initial = current;
        }
        let item = active.as_mut().ok_or("SVG: missing subpath")?;
        match *command {
            Command::Move(_) => unreachable!("moveto handled above"),
            Command::Line(p) => {
                line(matrix, current, p, &mut item.spans)?;
                current = p;
            }
            Command::Quadratic(c, p) => {
                item.spans.push(bezier(matrix, &[current, c, p])?);
                current = p;
            }
            Command::Cubic(c, d, p) => {
                item.spans.push(bezier(matrix, &[current, c, d, p])?);
                current = p;
            }
            Command::Arc {
                radii,
                rotation,
                large,
                sweep,
                end,
            } => {
                arc(
                    matrix,
                    current,
                    ArcData {
                        radii,
                        rotation,
                        large,
                        sweep,
                        end,
                    },
                    &mut item.spans,
                )?;
                current = end;
            }
            Command::Close => {
                line(matrix, current, initial, &mut item.spans)?;
                current = initial;
                item.closed = true;
                if let Some(closed) = active.take() {
                    result.push(closed);
                }
            }
        }
    }
    if let Some(last) = active {
        result.push(last);
    }
    Ok(result)
}

fn visit(
    node: &Node,
    parent: Affine,
    stop: &dyn Fn() -> bool,
    out: &mut Vec<CurvePath>,
) -> Res<()> {
    if stop() {
        return Err("SVG: cancelled".into());
    }
    let matrix = parent.then(node.transform)?;
    match &node.geometry {
        Geometry::Group(children) => {
            for child in children {
                visit(child, matrix, stop, out)?;
            }
        }
        Geometry::Path(commands) => out.push(CurvePath {
            id: node.id.clone(),
            subpaths: curves(commands, matrix, stop)?,
        }),
    }
    Ok(())
}

impl SvgDocument {
    /// CAD centerlines in mm, with y increasing upward. Fill and stroke styling
    /// remain in the document; this does not compute filled areas or stroke meshes.
    /// Viewport clipping is not performed, so coordinates may extend outside the page.
    pub fn curves_mm(&self, stop: &dyn Fn() -> bool) -> Res<Vec<CurvePath>> {
        let mut out = Vec::new();
        let matrix = self.root_mm()?;
        if let Geometry::Group(children) = &self.root.geometry {
            for child in children {
                visit(child, matrix, stop, &mut out)?;
            }
        }
        Ok(out)
    }

    /// Export native planar polynomial NURBS, preserving exact degree 1-3
    /// Bézier spans. Clamped multispan curves are split by existing homogeneous
    /// knot insertion, never by polyline sampling.
    ///
    /// Rational, periodic, unclamped, higher-degree and non-planar curves are
    /// rejected. Each curve is emitted as one open SVG path, even if endpoints
    /// coincide; closure semantics must not be inferred from position alone.
    pub fn from_polynomial_nurbs_mm(
        width: f64,
        height: f64,
        curves: &[NurbsCurve],
        stop: &dyn Fn() -> bool,
    ) -> Res<Self> {
        if finite(width)? <= 0. || finite(height)? <= 0. || curves.len() >= super::MAX_ELEMENTS {
            return Err("SVG: invalid page dimensions or too many curves".into());
        }
        let mut children = Vec::with_capacity(curves.len());
        let mut remaining_commands = MAX_COMMANDS;
        // Repeated insertion copies the control net. Bound total control work
        // across all curves instead of silently exhausting memory or CPU.
        let mut insertion_work = 8_000_000usize;
        for curve in curves {
            if stop() {
                return Err("SVG: cancelled".into());
            }
            let degree = curve.degree();
            let k = curve.knots();
            let w = curve.weights();
            let [a, b] = curve.domain();
            if curve.periodic()
                || !(1..=3).contains(&degree)
                || w.iter().any(|x| *x != w[0])
                || k[..=degree].iter().any(|x| *x != a)
                || k[k.len() - degree - 1..].iter().any(|x| *x != b)
            {
                return Err(
                    "SVG: native curve is not a clamped polynomial NURBS of degree 1-3".into(),
                );
            }
            let mut refined = curve.clone();
            let mut i = degree + 1;
            let end = k.len() - degree - 1;
            while i < end {
                let mut j = i + 1;
                while j < end && k[j] == k[i] {
                    j += 1;
                }
                for _ in (j - i)..degree {
                    if stop() {
                        return Err("SVG: cancelled".into());
                    }
                    insertion_work = insertion_work
                        .checked_sub(refined.knots().len())
                        .ok_or("SVG: native Bézier decomposition work limit")?;
                    refined = refined.insert_knot(k[i])?;
                }
                i = j;
            }
            let points = refined
                .control_points()
                .into_iter()
                .map(|[x, y, z]| {
                    if z != 0. {
                        return Err("SVG: non-planar curve".into());
                    }
                    Ok([finite(x)?, finite(height - y)?])
                })
                .collect::<Res<Vec<_>>>()?;
            if (points.len() - 1) % degree != 0 {
                return Err("SVG: inconsistent Bézier decomposition".into());
            }
            let count = (points.len() - 1) / degree;
            remaining_commands = remaining_commands
                .checked_sub(count + 1)
                .ok_or("SVG: path command limit")?;
            let mut commands = Vec::with_capacity(count + 1);
            commands.push(Command::Move(points[0]));
            for controls in points[1..].chunks_exact(degree) {
                if stop() {
                    return Err("SVG: cancelled".into());
                }
                commands.push(match controls {
                    [b] => Command::Line(*b),
                    [b, c] => Command::Quadratic(*b, *c),
                    [b, c, d] => Command::Cubic(*b, *c, *d),
                    _ => return Err("SVG: invalid control count".into()),
                });
            }
            let mut style = Style::default();
            style.set("fill", "none")?;
            style.set("stroke", "black")?;
            children.push(Node {
                id: None,
                transform: Affine::IDENTITY,
                style,
                geometry: Geometry::Path(commands),
            });
        }
        let width_attr = format!("{width:e}mm");
        let height_attr = format!("{height:e}mm");
        Ok(Self {
            width_px: length_px(&width_attr)?,
            height_px: length_px(&height_attr)?,
            width_attr,
            height_attr,
            view_box: Some([0., 0., width, height]),
            aspect: Aspect::None,
            root: Node {
                id: None,
                transform: Affine::IDENTITY,
                style: Style::default(),
                geometry: Geometry::Group(children),
            },
        })
    }

    /// Convenience entry point for existing Bézier curves.
    pub fn from_beziers_mm(width: f64, height: f64, curves: &[NurbsCurve]) -> Res<Self> {
        Self::from_polynomial_nurbs_mm(width, height, curves, &|| false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::svg_io::{encode_svg, parse_svg};

    #[test]
    fn quadratic_cubic_and_close_are_native_spans() {
        let src = r#"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="10mm" viewBox="0 0 20 10"><g transform="translate(2 1)"><path d="M0 0 Q1 2 3 0 C4 1 5 2 6 0 Z M8 0 L9 0"/></g></svg>"#;
        let paths = parse_svg(src.as_bytes(), &|| false)
            .unwrap()
            .curves_mm(&|| false)
            .unwrap();
        let sub = &paths[0].subpaths[0];
        assert!(sub.closed);
        assert_eq!(
            sub.spans.iter().map(NurbsCurve::degree).collect::<Vec<_>>(),
            [2, 3, 1]
        );
        let controls = sub.spans[0].control_points();
        for (a, b) in controls[1].iter().zip([3., 7., 0.]) {
            assert!((a - b).abs() < 1e-12);
        }
        assert!(!paths[0].subpaths[1].closed);
    }

    #[test]
    fn circle_quarter_is_rational_not_sampled() {
        let mut out = Vec::new();
        arc(
            Affine::IDENTITY,
            [1., 0.],
            ArcData {
                radii: [1., 1.],
                rotation: 0.,
                large: false,
                sweep: true,
                end: [0., 1.],
            },
            &mut out,
        )
        .unwrap();
        assert_eq!(out.len(), 1);
        let c = &out[0];
        assert_eq!(c.degree(), 2);
        let w = c.weights();
        assert!((w[1] - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12);
        let p = c.control_points();
        assert!((p[1][0] - 1.).abs() < 1e-12 && (p[1][1] - 1.).abs() < 1e-12);
        // Independent rational midpoint oracle.
        let midpoint = (p[0][0] + 2. * w[1] * p[1][0] + p[2][0]) / (2. + 2. * w[1]);
        assert!((midpoint - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12);
    }

    #[test]
    fn native_bezier_export_and_reimport_keeps_controls() {
        let curve = NurbsCurve::bezier(vec![[1., 2., 0.], [3., 4., 0.], [5., 2., 0.]]).unwrap();
        let doc = SvgDocument::from_beziers_mm(20., 10., std::slice::from_ref(&curve)).unwrap();
        let output = encode_svg(&doc, &|| false).unwrap();
        let restored = parse_svg(output.as_bytes(), &|| false)
            .unwrap()
            .curves_mm(&|| false)
            .unwrap();
        let actual = restored[0].subpaths[0].spans[0].control_points();
        for (a, b) in actual.iter().zip(curve.control_points()) {
            for (x, y) in a.iter().zip(b) {
                assert!((x - y).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn multispan_polynomial_export_preserves_exact_locus() {
        let original = NurbsCurve::bezier(vec![[0., 0., 0.], [2., 4., 0.], [4., 0., 0.]]).unwrap();
        let split = original.insert_knot(0.5).unwrap();
        let doc = SvgDocument::from_polynomial_nurbs_mm(10., 10., &[split], &|| false).unwrap();
        let restored = doc.curves_mm(&|| false).unwrap();
        let spans = &restored[0].subpaths[0].spans;
        assert_eq!(spans.len(), 2);
        for (i, span) in spans.iter().enumerate() {
            assert_eq!(span.degree(), 2);
            for t in [0., 0.25, 0.5, 0.75, 1.] {
                let expected = original.point((i as f64 + t) / 2.).unwrap();
                let actual = span.point(t).unwrap();
                for (a, b) in actual.iter().zip(expected) {
                    assert!((a - b).abs() < 1e-12);
                }
            }
        }
    }

    #[test]
    fn known_ellipse_geometry_all_arc_flags_and_radii_correction() {
        let center = [3.0, -2.0];
        let radii = [8.0, 2.0];
        let phi: f64 = 0.37;
        let (sin, cos) = phi.sin_cos();
        let at = |angle: f64| {
            [
                center[0] + cos * radii[0] * angle.cos() - sin * radii[1] * angle.sin(),
                center[1] + sin * radii[0] * angle.cos() + cos * radii[1] * angle.sin(),
            ]
        };
        for sweep in [false, true] {
            for large in [false, true] {
                let start_angle = 0.83;
                let magnitude = if large { 4.7 } else { 1.1 };
                let delta = if sweep { magnitude } else { -magnitude };
                let mut out = Vec::new();
                arc(
                    Affine::IDENTITY,
                    at(start_angle),
                    ArcData {
                        radii,
                        rotation: phi.to_degrees(),
                        large,
                        sweep,
                        end: at(start_angle + delta),
                    },
                    &mut out,
                )
                .unwrap();
                assert!(!out.is_empty() && out.len() <= 4);
                for (i, piece) in out.iter().enumerate() {
                    let midpoint = piece.point(0.5).unwrap();
                    let expected = at(start_angle + (i as f64 + 0.5) * delta / out.len() as f64);
                    assert!((midpoint[0] - expected[0]).abs() < 1e-11);
                    assert!((midpoint[1] - expected[1]).abs() < 1e-11);
                }
            }
        }
        let mut corrected = Vec::new();
        arc(
            Affine::IDENTITY,
            [-2., 0.],
            ArcData {
                radii: [1., 1.],
                rotation: 0.,
                large: false,
                sweep: true,
                end: [2., 0.],
            },
            &mut corrected,
        )
        .unwrap();
        assert_eq!(corrected.len(), 2);
        for piece in corrected {
            let p = piece.point(0.5).unwrap();
            assert!((p[0].hypot(p[1]) - 2.).abs() < 1e-12);
        }
    }
}
