//! Shared typed-port contracts. Runtime storage remains the existing Value/Tree model.
//! Advanced descriptors are migration vocabulary, not a claim that new Value variants exist.
use crate::model::{DataType, Tree};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Ordered by the amount of work/risk required. Checked never authorizes silent rounding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Compatibility {
    Exact,
    Lossless,
    Checked,
    Explicit,
    Incompatible,
}
impl Compatibility {
    pub const fn allows_connection(self) -> bool {
        matches!(self, Self::Exact | Self::Lossless | Self::Checked)
    }
}

/// Keep the existing wire acceptance matrix, including dynamic narrowing of Any
/// and geometry unions. Distinguish narrowing from genuinely safe widening.
pub fn legacy_compatibility(target: DataType, source: DataType) -> Compatibility {
    use Compatibility::*;
    use DataType::*;
    if target == source {
        Exact
    } else if target == Any {
        Lossless
    } else if source == Any {
        Checked
    } else if target == Geometry && matches!(source, Point | Curve | Mesh) {
        Lossless
    } else if source == Geometry && matches!(target, Point | Curve | Mesh) {
        Checked
    } else if target == DisplayGeometry
        && matches!(
            source,
            Geometry | Point | Curve | Mesh | Surface | Solid | Brep | Cage
        )
    {
        Lossless
    } else if source == DisplayGeometry
        && matches!(
            target,
            Geometry | Point | Curve | Mesh | Surface | Solid | Brep | Cage
        )
    {
        Checked
    } else {
        Incompatible
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Millimeter,
    Centimeter,
    Meter,
    Inch,
    Radian,
    Degree,
    Second,
    Millisecond,
}
impl Unit {
    fn dimension(self) -> u8 {
        match self {
            Self::Millimeter | Self::Centimeter | Self::Meter | Self::Inch => 0,
            Self::Radian | Self::Degree => 1,
            Self::Second | Self::Millisecond => 2,
        }
    }

    fn scale(self) -> f64 {
        match self {
            Self::Millimeter => 0.001,
            Self::Centimeter => 0.01,
            Self::Meter | Self::Radian | Self::Second => 1.0,
            Self::Inch => 0.0254,
            Self::Degree => std::f64::consts::PI / 180.0,
            Self::Millisecond => 0.001,
        }
    }
}

/// Use Atom for all existing types: Number = f64, Cage = SubD, Any = wildcard.
/// Integer is an exact-integral contract; it does not change legacy Value storage.
/// List/DataTree describe collection shape, not the evaluator's independent access modes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortType {
    Atom(DataType),
    Boolean,
    Integer,
    String,
    Vector,
    Plane,
    Domain,
    Matrix,
    Quaternion,
    Transform,
    Field,
    Graph,
    Function,
    Color,
    List(Box<PortType>),
    DataTree(Box<PortType>),
    Tuple(Vec<PortType>),
    Union(Vec<PortType>),
    Optional(Box<PortType>),
    Quantity(Unit),
    Generic(String),
}
impl PortType {
    /// Direction matters: self is the target. The advanced vocabulary is not
    /// plugged into legacy evaluation until corresponding runtime values exist.
    pub fn compatibility(&self, source: &Self) -> Compatibility {
        use Compatibility::*;
        use PortType::*;
        if matches!(self, Union(xs) if xs.is_empty())
            || matches!(source, Union(xs) if xs.is_empty())
        {
            return Incompatible;
        }
        if self == source {
            return Exact;
        }
        match (self, source) {
            (Atom(DataType::Any), _) => Lossless,
            (_, Atom(DataType::Any)) => Checked,
            // Every possible source alternative must be acceptable. Each can
            // independently choose a target alternative.
            (target, Union(sources)) => sources
                .iter()
                .map(|source| target.compatibility(source))
                .max()
                .unwrap_or(Incompatible),
            (Union(targets), source) => targets
                .iter()
                .map(|target| target.compatibility(source))
                .min()
                .unwrap_or(Incompatible),
            (Optional(target), Optional(source))
            | (List(target), List(source))
            | (DataTree(target), DataTree(source)) => target.compatibility(source),
            (Optional(target), source) => target.compatibility(source).max(Lossless),
            (target, Optional(source)) => target.compatibility(source).max(Explicit),
            (Tuple(targets), Tuple(sources)) if targets.len() == sources.len() => targets
                .iter()
                .zip(sources)
                .map(|(target, source)| target.compatibility(source))
                .max()
                .unwrap_or(Exact),
            (Atom(target), Atom(source)) => legacy_compatibility(*target, *source),
            (Atom(DataType::Number), Integer) | (Integer, Atom(DataType::Number)) => Checked,
            (Vector, Atom(DataType::Point)) | (Atom(DataType::Point), Vector) => Explicit,
            (Quantity(target), Quantity(source)) if target.dimension() == source.dimension() => {
                Explicit
            }
            // An unbound generic has no conversion plan. Bind before use.
            (Generic(_), _) | (_, Generic(_)) => Explicit,
            _ => Incompatible,
        }
    }
}

/// Structural generic inference. Repeated names must agree exactly. A failed
/// inference does not change prior bindings; ambiguous union inference is not supported.
pub fn infer_generics(
    pattern: &PortType,
    actual: &PortType,
    bindings: &mut BTreeMap<String, PortType>,
) -> bool {
    fn concrete(ty: &PortType) -> bool {
        match ty {
            PortType::Generic(_) | PortType::Atom(DataType::Any) => false,
            PortType::List(inner) | PortType::DataTree(inner) | PortType::Optional(inner) => {
                concrete(inner)
            }
            PortType::Tuple(items) => items.iter().all(concrete),
            PortType::Union(items) => !items.is_empty() && items.iter().all(concrete),
            _ => true,
        }
    }

    fn bind(pattern: &PortType, actual: &PortType, env: &mut BTreeMap<String, PortType>) -> bool {
        use PortType::*;
        match (pattern, actual) {
            (Generic(name), ty) if !name.is_empty() && concrete(ty) => {
                if let Some(bound) = env.get(name) {
                    bound == ty
                } else {
                    env.insert(name.clone(), ty.clone());
                    true
                }
            }
            (Generic(_), _) => false,
            (List(a), List(b)) | (DataTree(a), DataTree(b)) | (Optional(a), Optional(b)) => {
                bind(a, b, env)
            }
            (Tuple(a), Tuple(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(a, b)| bind(a, b, env))
            }
            _ => pattern == actual && concrete(actual),
        }
    }

    let mut candidate = bindings.clone();
    if bind(pattern, actual, &mut candidate) {
        *bindings = candidate;
        true
    } else {
        false
    }
}

/// Inspect actual item types without flattening or mutating the tree.
/// Empty trees cannot prove an item type; mixed trees return a stable union.
pub fn infer_tree_type(tree: &Tree) -> PortType {
    let mut kinds = Vec::new();
    for value in tree.branches.values().flatten() {
        let kind = value.kind();
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    // DataType's stable labels determine union order independently of path order.
    kinds.sort_by_key(|kind| kind.label());
    let item = match kinds.as_slice() {
        [] => PortType::Atom(DataType::Any),
        [kind] => PortType::Atom(*kind),
        _ => PortType::Union(kinds.into_iter().map(PortType::Atom).collect()),
    };
    PortType::DataTree(Box::new(item))
}

pub fn is_integral_number(value: f64) -> bool {
    value.is_finite() && value.fract() == 0.0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConversionError {
    NonFinite,
    OutOfRange,
    PrecisionLoss,
    UnitMismatch,
}

/// Conversion of future i64 ports into the current f64 storage is exact or fails.
pub fn integer_to_float(value: i64) -> Result<f64, ConversionError> {
    let converted = value as f64;
    if converted as i128 == i128::from(value) {
        Ok(converted)
    } else {
        Err(ConversionError::PrecisionLoss)
    }
}

/// No truncation, saturation or wrapping. The upper bound is exclusive because
/// i64::MAX rounds to 2^63 as f64.
pub fn float_to_integer(value: f64) -> Result<i64, ConversionError> {
    if !value.is_finite() {
        return Err(ConversionError::NonFinite);
    }
    let limit = 9_223_372_036_854_775_808.0_f64;
    if value < -limit || value >= limit {
        return Err(ConversionError::OutOfRange);
    }
    if !is_integral_number(value) || (value == 0.0 && value.is_sign_negative()) {
        return Err(ConversionError::PrecisionLoss);
    }
    Ok(value as i64)
}

/// Explicit unit conversion; no cross-dimension or implicit unit stripping.
/// Floating-point rounding is possible for different scales; callers must warn
/// before applying it. Reject overflow and nonzero-to-zero underflow.
pub fn convert_quantity(value: f64, source: Unit, target: Unit) -> Result<f64, ConversionError> {
    if !value.is_finite() {
        return Err(ConversionError::NonFinite);
    }
    if source.dimension() != target.dimension() {
        return Err(ConversionError::UnitMismatch);
    }
    if source == target {
        return Ok(value);
    }
    let converted = value * (source.scale() / target.scale());
    if !converted.is_finite() {
        return Err(ConversionError::OutOfRange);
    }
    if value != 0.0 && converted == 0.0 {
        return Err(ConversionError::PrecisionLoss);
    }
    Ok(converted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Graph, NodeKind, Value};

    #[test]
    fn legacy_matrix_keeps_old_connections() {
        use DataType::*;
        let types = [
            Number,
            Point,
            Curve,
            Mesh,
            Geometry,
            Any,
            Surface,
            Solid,
            DisplayGeometry,
            Brep,
            Cage,
            Gcode,
        ];
        for target in types {
            for source in types {
                let before = target == source
                    || target == Any
                    || source == Any
                    || (target == Geometry && matches!(source, Point | Curve | Mesh))
                    || (source == Geometry && matches!(target, Point | Curve | Mesh))
                    || (target == DisplayGeometry
                        && matches!(
                            source,
                            Geometry | Point | Curve | Mesh | Surface | Solid | Brep | Cage
                        ))
                    || (source == DisplayGeometry
                        && matches!(
                            target,
                            Geometry | Point | Curve | Mesh | Surface | Solid | Brep | Cage
                        ));
                assert_eq!(target.accepts(source), before, "{target:?} <- {source:?}");
            }
        }
        assert_eq!(Point.compatibility(Geometry), Compatibility::Checked);
        assert_eq!(Geometry.compatibility(Point), Compatibility::Lossless);
        assert_eq!(Point.compatibility(Any), Compatibility::Checked);
    }

    #[test]
    fn numeric_conversions_never_round_silently() {
        assert_eq!(integer_to_float(1_i64 << 53), Ok(9_007_199_254_740_992.0));
        assert_eq!(
            integer_to_float((1_i64 << 53) + 1),
            Err(ConversionError::PrecisionLoss)
        );
        assert_eq!(
            integer_to_float(i64::MAX),
            Err(ConversionError::PrecisionLoss)
        );
        assert_eq!(float_to_integer(i64::MIN as f64), Ok(i64::MIN));
        assert_eq!(
            float_to_integer(i64::MAX as f64),
            Err(ConversionError::OutOfRange)
        );
        assert_eq!(float_to_integer(1.25), Err(ConversionError::PrecisionLoss));
        assert_eq!(float_to_integer(-0.0), Err(ConversionError::PrecisionLoss));
        assert_eq!(float_to_integer(f64::NAN), Err(ConversionError::NonFinite));
        assert_eq!(
            float_to_integer(f64::INFINITY),
            Err(ConversionError::NonFinite)
        );
    }

    #[test]
    fn composite_direction_and_generic_binding() {
        use PortType::*;
        let point = Atom(DataType::Point);
        let float = Atom(DataType::Number);
        let union = Union(vec![point.clone(), float.clone()]);
        assert_eq!(union.compatibility(&point), Compatibility::Exact);
        assert_eq!(point.compatibility(&union), Compatibility::Incompatible);
        assert_eq!(Vector.compatibility(&point), Compatibility::Explicit);
        assert_eq!(float.compatibility(&Integer), Compatibility::Checked);
        assert_eq!(
            Optional(Box::new(point.clone())).compatibility(&point),
            Compatibility::Lossless
        );
        assert_eq!(
            point.compatibility(&Optional(Box::new(point.clone()))),
            Compatibility::Explicit
        );
        assert_eq!(
            List(Box::new(point.clone())).compatibility(&DataTree(Box::new(point.clone()))),
            Compatibility::Incompatible
        );
        let t = Generic("T".into());
        let pattern = Tuple(vec![t.clone(), t]);
        let mut bindings = BTreeMap::new();
        assert!(!infer_generics(
            &pattern,
            &Tuple(vec![point.clone(), float]),
            &mut bindings
        ));
        assert!(bindings.is_empty());
        assert!(infer_generics(
            &pattern,
            &Tuple(vec![point.clone(), point.clone()]),
            &mut bindings
        ));
        assert_eq!(bindings.get("T"), Some(&point));
        assert!(!infer_generics(
            &Generic("U".into()),
            &Atom(DataType::Any),
            &mut bindings
        ));
        assert!(!bindings.contains_key("U"));
    }

    #[test]
    fn unit_rules_and_tree_inference() {
        assert_eq!(
            PortType::Quantity(Unit::Meter).compatibility(&PortType::Quantity(Unit::Millimeter)),
            Compatibility::Explicit
        );
        assert_eq!(
            PortType::Quantity(Unit::Meter).compatibility(&PortType::Quantity(Unit::Second)),
            Compatibility::Incompatible
        );
        assert_eq!(
            convert_quantity(1_000.0, Unit::Millimeter, Unit::Meter),
            Ok(1.0)
        );
        assert_eq!(
            convert_quantity(1.0, Unit::Meter, Unit::Second),
            Err(ConversionError::UnitMismatch)
        );
        assert_eq!(
            convert_quantity(f64::MAX, Unit::Meter, Unit::Millimeter),
            Err(ConversionError::OutOfRange)
        );
        let tree = Tree::single(Value::Point([1.0, 2.0, 3.0]));
        assert_eq!(
            infer_tree_type(&tree),
            PortType::DataTree(Box::new(PortType::Atom(DataType::Point)))
        );
        assert_eq!(
            infer_tree_type(&Tree::default()),
            PortType::DataTree(Box::new(PortType::Atom(DataType::Any)))
        );
    }

    #[test]
    fn registry_integer_constraints_and_transactional_graph() {
        let integer_spec = NodeKind::all()
            .iter()
            .flat_map(|k| k.spec().inputs)
            .find(|spec| spec.integer && spec.kind == DataType::Number)
            .unwrap();
        assert_eq!(integer_spec.typed_kind(), PortType::Integer);
        assert_eq!(
            integer_spec.compatibility(DataType::Number),
            Compatibility::Checked
        );
        assert_eq!(
            integer_spec.compatibility(DataType::Point),
            Compatibility::Incompatible
        );
        let mut graph = Graph::default();
        let num = graph.add(NodeKind::Number, [0.0, 0.0]).unwrap();
        let add = graph.add(NodeKind::Add, [1.0, 0.0]).unwrap();
        graph.connect(num, add, "a").unwrap();
        let before = graph.clone();
        assert!(graph.connect(add, add, "a").is_err());
        assert_eq!(graph, before);
    }
}
