//! Registry and branch-list dispatch for independent scientific design adapters.
use super::{finite, integer, list, output, setting};
use crate::engine::{cancelled, finite_point};
use crate::model::{NodeKind as K, NodeSpec, Value};

macro_rules! ext_spec {
    ($label:literal, $category:literal, $desc:literal, $words:literal, $out:ident, [$($input:expr),* $(,)?]) => {{
        static SPEC: NodeSpec = NodeSpec {
            label: $label,
            category: $category,
            description: $desc,
            keywords: $words,
            inputs: &[$($input),*],
            output: DataType::$out,
        };
        Some(&SPEC)
    }};
}

mod architecture;
mod fabrication;
mod imaging;
mod math;
mod robotics;

pub(super) fn spec(kind: K) -> Option<&'static NodeSpec> {
    math::spec(kind)
        .or_else(|| architecture::spec(kind))
        .or_else(|| robotics::spec(kind))
        .or_else(|| imaging::spec(kind))
        .or_else(|| fabrication::spec(kind))
}

pub(super) fn is_kind(kind: K) -> bool {
    spec(kind).is_some()
}

pub(super) fn input_is_list(kind: K, index: usize) -> bool {
    match kind {
        K::ScientificTapeGradient
        | K::ScientificTapeHessian
        | K::ScientificTensorAxisSum
        | K::ScientificOdeLinear
        | K::ScientificThermalResistance => index < 2,
        K::ScientificTapeJacobian => index < 3,
        K::ScientificTruss2d | K::ScientificTruss2dForces | K::ScientificRobotTrajectory => {
            index < 4
        }
        K::ScientificRobot2rClearance => matches!(index, 2 | 3),
        K::ScientificHeat1d
        | K::ScientificImageLuminance
        | K::ScientificImageContours
        | K::ScientificImageHeightMesh
        | K::ScientificImageResample => index == 0,
        _ => false,
    }
}

fn first<'a>(lists: &[&'a [Value]], index: usize) -> Result<&'a Value, String> {
    lists
        .get(index)
        .copied()
        .and_then(|v| v.first())
        .ok_or_else(|| "必要な入力がありません。".into())
}

fn scalar(lists: &[&[Value]], index: usize) -> Result<f64, String> {
    finite(first(lists, index)?.number()?)
}

fn point(lists: &[&[Value]], index: usize) -> Result<[f64; 3], String> {
    match first(lists, index)? {
        Value::Point(p) if finite_point(*p) => Ok(*p),
        _ => Err("有効な点を接続してください。".into()),
    }
}

pub(super) fn run(
    kind: K,
    lists: &[&[Value]],
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Value>, String> {
    cancelled(stop)?;
    if math::spec(kind).is_some() {
        math::run(kind, lists, stop)
    } else if architecture::spec(kind).is_some() {
        architecture::run(kind, lists, stop)
    } else if robotics::spec(kind).is_some() {
        robotics::run(kind, lists, stop)
    } else if imaging::spec(kind).is_some() {
        imaging::run(kind, lists, stop)
    } else if fabrication::spec(kind).is_some() {
        fabrication::run(kind, lists, stop)
    } else {
        Err("未知の拡張科学ノードです。".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_registry_names_and_access() {
        let kinds = [
            K::ScientificTapeGradient,
            K::ScientificTapeHessian,
            K::ScientificTapeJacobian,
            K::ScientificTensorAxisSum,
            K::ScientificOdeLinear,
            K::ScientificHeat1d,
            K::ScientificCantilever,
            K::ScientificTruss2d,
            K::ScientificTruss2dForces,
            K::ScientificThermalResistance,
            K::ScientificRobotYawFk,
            K::ScientificRobotYawIk,
            K::ScientificRobotTrajectory,
            K::ScientificRobot2rClearance,
            K::ScientificImageLuminance,
            K::ScientificImageContours,
            K::ScientificImageHeightMesh,
            K::ScientificImageResample,
            K::ScientificAssemblyConnections,
            K::ScientificAssemblyBlocks,
            K::ScientificCirclePacking,
            K::ScientificMeshFrameRods,
            K::ScientificLocalDeform,
        ];
        for kind in kinds {
            assert!(K::all().contains(&kind));
            assert!(K::library().contains(&kind));
            assert!(spec(kind).is_some());
            let saved = serde_json::to_string(&kind).unwrap();
            assert_eq!(serde_json::from_str::<K>(&saved).unwrap(), kind);
            for j in 0..kind.spec().inputs.len() {
                let expected = if input_is_list(kind, j) {
                    crate::node_access::InputAccess::List
                } else {
                    crate::node_access::InputAccess::FirstItem
                };
                assert_eq!(crate::node_access::for_input(kind, j), Some(expected));
            }
        }
    }

    #[test]
    fn registry_dispatches_grid_and_checks_settings() {
        let nx = [Value::Number(2.)];
        let ny = [Value::Number(2.)];
        let nz = [Value::Number(1.)];
        let lists: &[&[Value]] = &[&nx, &ny, &nz];
        assert_eq!(
            run(K::ScientificAssemblyConnections, lists, &|| false)
                .unwrap()
                .len(),
            12
        );
        assert!(run(K::ScientificAssemblyConnections, lists, &|| true).is_err());
        let bad = [Value::Number(1.5)];
        assert!(
            run(K::ScientificAssemblyConnections, &[&bad, &ny, &nz], &|| {
                false
            })
            .is_err()
        );
    }
}
