//! Independent GH1 Deconstruct Plane expectations for the staged #1046 API.
//! https://grasshopperdocs.com/components/grasshoppervector/deconstructPlane.html
//! GH takes one Plane and returns a Point followed by three Vectors. Until
//! #691 and the native Vector/port migration land, the existing adapter takes
//! three Point trees and represents all four lanes as Point values. These
//! tests deliberately distinguish that temporary representation from GH parity.

use nodes::data_tree::MatchMode;
use nodes::model::{DataType, NodeKind as K, Tree, Value};
use nodes::multi_port::OutputPort;
use nodes::standard_outputs::solve;

type Frame = [[f64; 3]; 4];

const XY: Frame = [[3., -4., 5.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
const ROTATED: Frame = [[-7., 2., -9.], [0., 1., 0.], [-1., 0., 0.], [0., 0., 1.]];
const FLIPPED: Frame = [[-7., 2., -9.], [0., 1., 0.], [1., 0., 0.], [0., 0., -1.]];
const TILTED: Frame = [
    [11., -13., 17.],
    [2. / 3., -2. / 3., 1. / 3.],
    [1. / 3., 2. / 3., 2. / 3.],
    [-2. / 3., -1. / 3., 2. / 3.],
];

fn point(p: [f64; 3]) -> Tree {
    Tree::single(Value::Point(p))
}

fn inputs(frame: Frame) -> [Tree; 3] {
    [point(frame[0]), point(frame[1]), point(frame[2])]
}

fn deconstruct(inputs: &[Tree]) -> Result<Vec<(OutputPort, Tree)>, String> {
    solve(
        K::PlaneDeconstruct,
        inputs,
        MatchMode::Longest,
        None,
        &|| false,
    )
}

fn assert_point(value: &Value, expected: [f64; 3]) {
    let Value::Point(actual) = value else {
        panic!("expected a Point payload in the current adapter");
    };
    for (a, e) in actual.iter().zip(expected) {
        assert!((*a - e).abs() <= 1e-12, "{actual:?} != {expected:?}");
    }
}

fn assert_lane(tree: &Tree, path: &[u32], expected: &[[f64; 3]]) {
    let values = tree.branches.get(path).expect("expected branch");
    assert_eq!(values.len(), expected.len());
    for (value, &p) in values.iter().zip(expected) {
        assert_point(value, p);
    }
}

#[test]
fn independent_origin_and_axes_order_sign_and_rotation() {
    for frame in [XY, ROTATED, FLIPPED, TILTED] {
        let out = deconstruct(&inputs(frame)).unwrap();
        let descriptors: Vec<_> = out.iter().map(|(p, _)| (p.id, p.label, p.kind)).collect();
        // IDs 0..=3 are reserved by the old Result/XYZ projection contract.
        // Do not claim that Point is the native GH Vector type.
        assert_eq!(
            descriptors,
            vec![
                (4, "Origin", DataType::Point),
                (5, "X-Axis", DataType::Point),
                (6, "Y-Axis", DataType::Point),
                (7, "Z-Axis", DataType::Point),
            ]
        );
        for ((_, tree), expected) in out.iter().zip(frame) {
            assert_eq!(tree.branches.len(), 1);
            assert_lane(tree, &[0], &[expected]);
        }
    }
}

#[test]
fn arbitrary_frame_lanes_preserve_sparse_paths_and_item_order() {
    let input: [Tree; 3] = std::array::from_fn(|lane| Tree {
        branches: [
            (
                vec![2, 7],
                vec![Value::Point(TILTED[lane]), Value::Point(FLIPPED[lane])],
            ),
            (vec![9], vec![]),
            (vec![20, 1], vec![Value::Point(ROTATED[lane])]),
        ]
        .into(),
    });
    let out = deconstruct(&input).unwrap();
    assert_eq!(out.len(), 4);
    for (lane, (_, tree)) in out.iter().enumerate() {
        assert_eq!(tree.branches.len(), 3);
        assert_lane(tree, &[2, 7], &[TILTED[lane], FLIPPED[lane]]);
        assert_lane(tree, &[9], &[]);
        assert_lane(tree, &[20, 1], &[ROTATED[lane]]);
    }
    let empty = deconstruct(&[Tree::default(), Tree::default(), Tree::default()]).unwrap();
    assert_eq!(empty.len(), 4);
    assert!(empty.iter().all(|(_, tree)| tree.branches.is_empty()));
}

#[test]
fn invalid_frame_inputs_fail_atomically_and_legacy_parts_remain_compatible() {
    let input = inputs(TILTED);
    assert!(deconstruct(&input[..2]).is_err());
    for (lane, invalid) in [
        (0, Value::Number(1.)),
        (0, Value::Point([f64::NAN, 0., 0.])),
        (1, Value::Point([0.; 3])),
        (1, Value::Point([f64::INFINITY, 0., 0.])),
        (2, Value::Point(TILTED[1])),
        (2, Value::Point(TILTED[1].map(|x| -x))),
    ] {
        let mut bad = input.clone();
        bad[lane] = Tree::single(invalid);
        assert!(deconstruct(&bad).is_err());
    }
    assert!(
        solve(
            K::PlaneDeconstruct,
            &input,
            MatchMode::Longest,
            None,
            &|| true
        )
        .is_err()
    );

    // Compare the legacy selector to independent expectations, not to the
    // grouped implementation. Existing saved projects must retain their parts.
    for frame in [ROTATED, FLIPPED, TILTED] {
        let [o, x, y, _] = frame.map(Value::Point);
        for (part, expected) in frame.into_iter().enumerate() {
            let selector = Value::Number(part as f64);
            let actual =
                nodes::gh_vector::run_item(K::PlaneDeconstruct, &[&o, &x, &y, &selector], &|| {
                    false
                })
                .unwrap();
            assert_eq!(actual.len(), 1);
            assert_point(&actual[0], expected);
        }
    }
}
