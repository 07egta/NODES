//! Node-local contracts for directed interval decomposition.
//! Native graph Domain/Domain2 values and named routing are not implemented here.
//! The existing Number transport represents exactly one interval per branch.
use crate::data_tree::{Path, path_text, validate_topology};
use crate::engine::cancelled;
use crate::model::{Tree, Value};
use crate::multi_port::PortId;
use std::collections::BTreeMap;

/// Endpoints in their authored order, not sorted extrema.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interval {
    pub start: f64,
    pub end: f64,
}

/// Local typed result: one domain item is not two independent scalar items.
pub type IntervalTree = BTreeMap<Path, Vec<Interval>>;

type Branches<T> = BTreeMap<Path, Vec<T>>;

#[derive(Clone, Debug, PartialEq)]
pub enum OutputData {
    Number(Tree),
    Domain(IntervalTree),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    /// Node-local stable ID; zero is reserved for the legacy primary result.
    pub id: PortId,
    pub name: &'static str,
    pub data: OutputData,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Component {
    Domain,
    Domain2,
    Domain2Num,
}

fn interval(items: &[Value]) -> Result<Interval, String> {
    let (start, end) = super::domain(items)?;
    Ok(Interval { start, end })
}

fn uv(items: &[Value]) -> Result<[Interval; 2], String> {
    if items.len() != 4 {
        return Err("2次元区間は枝ごとにちょうど4数値が必要です。".into());
    }
    Ok([interval(&items[..2])?, interval(&items[2..])?])
}

fn project<T, const N: usize>(
    input: &Tree,
    stop: &dyn Fn() -> bool,
    extract: impl Fn(&[Value]) -> Result<[T; N], String>,
) -> Result<[Branches<T>; N], String> {
    cancelled(stop)?;
    validate_topology(input)?;
    let mut outputs = std::array::from_fn(|_| BTreeMap::new());
    for (path, items) in &input.branches {
        cancelled(stop)?;
        if items.is_empty() {
            for output in &mut outputs {
                output.insert(path.clone(), Vec::new());
            }
        } else {
            let values = extract(items).map_err(|error| format!("{}: {error}", path_text(path)))?;
            for (output, value) in outputs.iter_mut().zip(values) {
                output.insert(path.clone(), vec![value]);
            }
        }
    }
    cancelled(stop)?;
    Ok(outputs)
}

fn numeric<const N: usize>(
    labels: [&'static str; N],
    branches: [Branches<Value>; N],
) -> Vec<Output> {
    labels
        .into_iter()
        .zip(branches)
        .enumerate()
        .map(|(index, (name, branches))| Output {
            id: index as PortId + 1,
            name,
            data: OutputData::Number(Tree { branches }),
        })
        .collect()
}

/// Decompose all outputs together, without sorting, arithmetic or padding.
///
/// Input uses NODES' existing numeric transport: [start, end] or
/// [u0, u1, v0, v1] per nonempty branch. Empty branches are retained.
/// Domain2 returns typed interval items; it does not flatten U/V into numbers.
/// This is a node-local API, not a registered or graph-routable component.
pub fn deconstruct(
    component: Component,
    input: &Tree,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<Output>, String> {
    match component {
        Component::Domain => {
            let outputs = project(input, stop, |items| {
                let value = interval(items)?;
                Ok([value.start, value.end].map(Value::Number))
            })?;
            Ok(numeric(["S", "E"], outputs))
        }
        Component::Domain2 => {
            let [u, v] = project(input, stop, uv)?;
            Ok(vec![
                Output {
                    id: 1,
                    name: "U",
                    data: OutputData::Domain(u),
                },
                Output {
                    id: 2,
                    name: "V",
                    data: OutputData::Domain(v),
                },
            ])
        }
        Component::Domain2Num => {
            let outputs = project(input, stop, |items| {
                let [u, v] = uv(items)?;
                Ok([u.start, u.end, v.start, v.end].map(Value::Number))
            })?;
            Ok(numeric(["U0", "U1", "V0", "V1"], outputs))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math_nodes::run_list;
    use crate::model::NodeKind;

    fn tree(rows: &[(&[u32], &[f64])]) -> Tree {
        Tree {
            branches: rows
                .iter()
                .map(|(path, values)| {
                    (
                        path.to_vec(),
                        values.iter().copied().map(Value::Number).collect(),
                    )
                })
                .collect(),
        }
    }

    fn number(id: PortId, name: &'static str, rows: &[(&[u32], &[f64])]) -> Output {
        Output {
            id,
            name,
            data: OutputData::Number(tree(rows)),
        }
    }

    #[test]
    fn domain_start_end_order_and_sparse_paths() {
        let input = tree(&[
            (&[0], &[-2., 7.]),
            (&[3, 9], &[8., -4.]),
            (&[7], &[5., 5.]),
            (&[9], &[]),
        ]);
        let actual = deconstruct(Component::Domain, &input, &|| false).unwrap();
        assert_eq!(
            actual,
            vec![
                number(
                    1,
                    "S",
                    &[(&[0], &[-2.]), (&[3, 9], &[8.]), (&[7], &[5.]), (&[9], &[])],
                ),
                number(
                    2,
                    "E",
                    &[(&[0], &[7.]), (&[3, 9], &[-4.]), (&[7], &[5.]), (&[9], &[])],
                ),
            ]
        );
    }

    #[test]
    fn uv_domains_are_typed_and_keep_direction() {
        let input = tree(&[(&[2, 4], &[9., -3., 4., 4.]), (&[8], &[])]);
        let result = deconstruct(Component::Domain2, &input, &|| false).unwrap();
        assert_eq!(
            result,
            vec![
                Output {
                    id: 1,
                    name: "U",
                    data: OutputData::Domain(BTreeMap::from([
                        (vec![2, 4], vec![Interval { start: 9., end: -3. }]),
                        (vec![8], vec![]),
                    ])),
                },
                Output {
                    id: 2,
                    name: "V",
                    data: OutputData::Domain(BTreeMap::from([
                        (vec![2, 4], vec![Interval { start: 4., end: 4. }]),
                        (vec![8], vec![]),
                    ])),
                },
            ]
        );
    }

    #[test]
    fn uv_numbers_are_four_separate_ordered_outputs() {
        let input = tree(&[(&[1], &[6., -1., 2., -5.]), (&[4], &[0., 0., 3., 3.])]);
        assert_eq!(
            deconstruct(Component::Domain2Num, &input, &|| false).unwrap(),
            vec![
                number(1, "U0", &[(&[1], &[6.]), (&[4], &[0.])]),
                number(2, "U1", &[(&[1], &[-1.]), (&[4], &[0.])]),
                number(3, "V0", &[(&[1], &[2.]), (&[4], &[3.])]),
                number(4, "V1", &[(&[1], &[-5.]), (&[4], &[3.])]),
            ]
        );
    }

    #[test]
    fn empty_invalid_and_cancelled_input_are_distinct() {
        let empty = Tree::default();
        let outputs = deconstruct(Component::Domain2Num, &empty, &|| false).unwrap();
        assert_eq!(
            outputs,
            vec![
                number(1, "U0", &[]),
                number(2, "U1", &[]),
                number(3, "V0", &[]),
                number(4, "V1", &[]),
            ]
        );
        for (component, input) in [
            (Component::Domain, tree(&[(&[0], &[1.])])),
            (Component::Domain, tree(&[(&[0], &[1., 2., 3., 4.])])),
            (Component::Domain2, tree(&[(&[0], &[1., 2., 3.])])),
            (Component::Domain2Num, tree(&[(&[0], &[1., 2., 3., 4., 5.])])),
            (Component::Domain, tree(&[(&[0], &[f64::NAN, 1.])])),
            (Component::Domain2, tree(&[(&[0], &[1., 2., f64::INFINITY, 4.])])),
        ] {
            assert!(deconstruct(component, &input, &|| false).is_err());
        }
        let wrong_type = Tree {
            branches: BTreeMap::from([(vec![0], vec![Value::Number(1.), Value::Point([0.; 3])])]),
        };
        assert!(deconstruct(Component::Domain, &wrong_type, &|| false).is_err());
        let invalid_path = tree(&[(&[], &[1., 2.])]);
        assert!(deconstruct(Component::Domain, &invalid_path, &|| false).is_err());
        assert!(deconstruct(Component::Domain, &empty, &|| true).is_err());
    }

    #[test]
    fn legacy_selector_preserves_endpoints_and_signed_zero() {
        for (input, start, end) in [
            ([8., -4.], 8., -4.),
            ([5., 5.], 5., 5.),
            ([-0., 0.], -0., 0.),
            ([f64::MAX, -f64::MAX], f64::MAX, -f64::MAX),
        ] {
            let items = input.map(Value::Number);
            let grouped =
                deconstruct(Component::Domain, &tree(&[(&[0], &input)]), &|| false).unwrap();
            for (index, want) in [start, end].into_iter().enumerate() {
                let selector = [Value::Number(index as f64)];
                let legacy =
                    run_list(NodeKind::DomainEndpoint, &[&items, &selector], &|| false).unwrap();
                let OutputData::Number(ref tree) = grouped[index].data else {
                    panic!("expected a numeric port");
                };
                assert_eq!(legacy[0].number().unwrap().to_bits(), want.to_bits());
                assert_eq!(
                    tree.branches[&vec![0]][0].number().unwrap().to_bits(),
                    want.to_bits()
                );
            }
        }
        assert_eq!(
            run_list(
                NodeKind::DomainEndpoint,
                &[&[], &[Value::Number(0.)]],
                &|| false
            ),
            Ok(vec![])
        );
    }
}
