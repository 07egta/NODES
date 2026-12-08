//! Curve | Plane (PCX) event-to-output conversion only.
//! No root finding, resampling, closest-point lookup or graph port registration.
//! SPDX-License-Identifier: MIT OR Apache-2.0

use super::{dot, finite_point, sub};
use crate::model::Value;

/// Adapter input: parameters must already be in the original curve domain,
/// not a normalized traversal or a Bezier-piece-local parameter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PcxEvent {
    Point {
        point: [f64; 3],
        parameter: f64,
    },
    Overlap {
        curve_interval: [f64; 2],
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PcxOutputError {
    InvalidFrame,
    InvalidEvent,
    /// GH's overlap-to-three-list policy has not been captured.
    OverlapPolicyUnverified,
}

/// Convert already-computed events into the ordered GH PCX output payloads
/// [P: Point, t: Number, uv: Point]. All three lists share event indices.
///
/// Axes must be the plane's existing orthonormal frame, in its original
/// orientation. UV is in model units relative to origin, with Z = 0. A point
/// within the solver's tolerance retains its original world position in P.
/// The solver is responsible for residuals, event validity and ordering;
/// this adapter neither merges coincident points nor sorts by parameter.
///
/// Overlap is an explicit unsupported result until GH runtime evidence
/// establishes flattening semantics. Never return a partial point-only success.
/// This helper is not yet wired to the legacy axis-based point-only node.
pub fn convert_pcx_outputs(
    events: &[PcxEvent],
    origin: [f64; 3],
    u_axis: [f64; 3],
    v_axis: [f64; 3],
) -> Result<[Vec<Value>; 3], PcxOutputError> {
    const FRAME_EPS: f64 = 1e-10;
    if !finite_point(origin)
        || !finite_point(u_axis)
        || !finite_point(v_axis)
        || (dot(u_axis, u_axis) - 1.).abs() > FRAME_EPS
        || (dot(v_axis, v_axis) - 1.).abs() > FRAME_EPS
        || dot(u_axis, v_axis).abs() > FRAME_EPS
    {
        return Err(PcxOutputError::InvalidFrame);
    }

    let mut points = Vec::with_capacity(events.len());
    let mut parameters = Vec::with_capacity(events.len());
    let mut uv = Vec::with_capacity(events.len());
    for &event in events {
        let PcxEvent::Point { point, parameter } = event else {
            return Err(PcxOutputError::OverlapPolicyUnverified);
        };
        if !finite_point(point) || !parameter.is_finite() {
            return Err(PcxOutputError::InvalidEvent);
        }
        let offset = sub(point, origin);
        let local = [dot(offset, u_axis), dot(offset, v_axis), 0.];
        if !finite_point(local) {
            return Err(PcxOutputError::InvalidEvent);
        }
        points.push(Value::Point(point));
        parameters.push(Value::Number(parameter));
        uv.push(Value::Point(local));
    }
    Ok([points, parameters, uv])
}

#[cfg(test)]
mod tests {
    use super::*;

    const XY: [[f64; 3]; 3] = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];

    fn point(p: [f64; 3], parameter: f64) -> PcxEvent {
        PcxEvent::Point {
            point: p,
            parameter,
        }
    }

    fn xy(events: &[PcxEvent]) -> Result<[Vec<Value>; 3], PcxOutputError> {
        convert_pcx_outputs(events, XY[0], XY[1], XY[2])
    }

    #[test]
    fn transverse_crossings_keep_native_parameters_and_event_order() {
        // C(t) = (t, 1, (t-2)(t-5)), t in [1,7]. Feed solver order 5,2.
        let events = [point([5., 1., 0.], 5.), point([2., 1., 0.], 2.)];
        assert_eq!(
            xy(&events).unwrap(),
            [
                vec![Value::Point([5., 1., 0.]), Value::Point([2., 1., 0.])],
                vec![Value::Number(5.), Value::Number(2.)],
                vec![Value::Point([5., 1., 0.]), Value::Point([2., 1., 0.])],
            ]
        );
    }

    #[test]
    fn translated_rotated_plane_uses_its_local_uv_coordinates() {
        // C(t) = (t+4, -1, 11), t in [4,12]. Plane x=10:
        // origin (10,-3,7), U along +Y, V along +Z. At t=6, UV=(2,4).
        let events = [point([10., -1., 11.], 6.)];
        assert_eq!(
            convert_pcx_outputs(&events, [10., -3., 7.], [0., 1., 0.], [0., 0., 1.])
                .unwrap(),
            [
                vec![Value::Point([10., -1., 11.])],
                vec![Value::Number(6.)],
                vec![Value::Point([2., 4., 0.])],
            ]
        );
    }

    #[test]
    fn oblique_uv_basis_and_negative_parameter_are_not_normalized() {
        // A point 2 units along U and -3 along V in a rotated XY frame.
        // U=(0.6,0.8,0), V=(-0.8,0.6,0), origin=(10,20,30).
        let events = [point([13.6, 19.8, 30.], -4.)];
        let [p, t, uv] =
            convert_pcx_outputs(&events, [10., 20., 30.], [0.6, 0.8, 0.], [-0.8, 0.6, 0.])
                .unwrap();
        assert_eq!(p, vec![Value::Point([13.6, 19.8, 30.])]);
        assert_eq!(t, vec![Value::Number(-4.)]);
        let [Value::Point(actual)] = uv.as_slice() else {
            panic!("expected one UV point");
        };
        assert!((actual[0] - 2.).abs() < 1e-12);
        assert!((actual[1] + 3.).abs() < 1e-12);
        assert_eq!(actual[2].to_bits(), 0_f64.to_bits());
    }

    #[test]
    fn quadratic_tangent_is_one_corresponding_event() {
        // C(t) = (t-4, 3, (t-4)^2), t in [2,6], tangent at t=4.
        assert_eq!(
            xy(&[point([0., 3., 0.], 4.)]).unwrap(),
            [
                vec![Value::Point([0., 3., 0.])],
                vec![Value::Number(4.)],
                vec![Value::Point([0., 3., 0.])],
            ]
        );
    }

    #[test]
    fn distinct_parameters_at_same_point_are_not_deduplicated() {
        // C(t) = (f(t), 1, f(t)), f(t)=(t-2)(t-5). Both roots visit
        // the same world point, but are different curve events.
        let p = [0., 1., 0.];
        assert_eq!(
            xy(&[point(p, 2.), point(p, 5.)]).unwrap(),
            [
                vec![Value::Point(p), Value::Point(p)],
                vec![Value::Number(2.), Value::Number(5.)],
                vec![Value::Point(p), Value::Point(p)],
            ]
        );
    }

    #[test]
    fn no_intersection_returns_three_empty_lists() {
        // C(t) = (t, 0, (t-4)^2+1) has no XY intersection.
        assert_eq!(xy(&[]).unwrap(), [vec![], vec![], vec![]]);
    }

    #[test]
    fn coplanar_curve_or_mixed_overlap_is_not_empty_or_partial_success() {
        // C(t)=(t,0,0), t in [2,6], is entirely coplanar.
        let overlap = PcxEvent::Overlap {
            curve_interval: [2., 6.],
        };
        assert_eq!(
            xy(&[overlap]),
            Err(PcxOutputError::OverlapPolicyUnverified)
        );
        assert_eq!(
            xy(&[point([1., 0., 0.], 1.), overlap]),
            Err(PcxOutputError::OverlapPolicyUnverified)
        );
    }

    #[test]
    fn invalid_frame_and_nonfinite_event_fail_without_partial_output() {
        assert_eq!(
            convert_pcx_outputs(&[], XY[0], XY[1], XY[1]),
            Err(PcxOutputError::InvalidFrame)
        );
        assert_eq!(
            convert_pcx_outputs(&[], XY[0], [2., 0., 0.], XY[2]),
            Err(PcxOutputError::InvalidFrame)
        );
        assert_eq!(
            xy(&[point([0., 0., 0.], 2.), point([0., 0., 0.], f64::NAN)]),
            Err(PcxOutputError::InvalidEvent)
        );
        assert_eq!(
            xy(&[point([f64::INFINITY, 0., 0.], 2.)]),
            Err(PcxOutputError::InvalidEvent)
        );
    }
}
