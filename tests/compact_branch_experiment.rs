//! Non-production storage experiment: do not change Tree, Value or .morph.
use nodes::model::{MAX_ITEMS, Value};
use std::borrow::Cow;

enum CompactBranch {
    Dense(Vec<Value>),
    Constant { bits: u64, len: usize },
    UnitSequence { start: i32, len: usize },
}

impl CompactBranch {
    fn from_owned(values: Vec<Value>) -> Result<Self, &'static str> {
        if values.len() > MAX_ITEMS {
            return Err("item limit");
        }
        let len = values.len();
        if len >= 4
            && let Some(Value::Number(first)) = values.first()
            && first.is_finite()
        {
            let bits = first.to_bits();
            if values
                .iter()
                .all(|v| matches!(v, Value::Number(x) if x.to_bits() == bits))
            {
                return Ok(Self::Constant { bits, len });
            }
            // Only exact consecutive i32 integers. Check every emitted bit
            // (including -0) rather than reconstructing an arbitrary f64 step.
            if *first >= f64::from(i32::MIN) && *first <= f64::from(i32::MAX) {
                let start = *first as i32;
                if values.iter().enumerate().all(|(i, v)| {
                    start.checked_add(i as i32).is_some_and(
                        |n| matches!(v, Value::Number(x) if x.to_bits() == f64::from(n).to_bits()),
                    )
                }) {
                    return Ok(Self::UnitSequence { start, len });
                }
            }
        }
        Ok(Self::Dense(values))
    }

    fn get(&self, index: usize) -> Option<Cow<'_, Value>> {
        match self {
            Self::Dense(values) => values.get(index).map(Cow::Borrowed),
            Self::Constant { bits, len } if index < *len => {
                Some(Cow::Owned(Value::Number(f64::from_bits(*bits))))
            }
            Self::UnitSequence { start, len } if index < *len => {
                Some(Cow::Owned(Value::Number(f64::from(*start + index as i32))))
            }
            _ => None,
        }
    }

    fn into_dense(self) -> Vec<Value> {
        match self {
            Self::Dense(values) => values,
            Self::Constant { bits, len } => vec![Value::Number(f64::from_bits(bits)); len],
            Self::UnitSequence { start, len } => (0..len)
                .map(|i| Value::Number(f64::from(start + i as i32)))
                .collect(),
        }
    }
}

#[test]
fn exact_constants_and_sequence_materialize_bit_for_bit() {
    for numbers in [
        vec![-0.; 1000],
        vec![0.; 1000],
        (-500..500).map(f64::from).collect(),
        vec![0., -0., 1., 2.],
        vec![1., 1.1, 1.2, 1.3],
        vec![f64::NAN; 16],
        vec![],
    ] {
        let expected: Vec<_> = numbers.iter().map(|n| n.to_bits()).collect();
        let compressed =
            CompactBranch::from_owned(numbers.into_iter().map(Value::Number).collect()).unwrap();
        for (i, bits) in expected.iter().enumerate() {
            let value = compressed.get(i).unwrap();
            let Value::Number(value) = value.as_ref() else {
                panic!("numeric input");
            };
            assert_eq!(value.to_bits(), *bits);
        }
        assert!(compressed.get(expected.len()).is_none());
        let restored = compressed.into_dense();
        let restored: Vec<_> = restored
            .iter()
            .map(|v| match v {
                Value::Number(x) => x.to_bits(),
                _ => panic!("numeric input"),
            })
            .collect();
        assert_eq!(restored, expected);
    }
}

#[test]
fn dense_fallback_moves_the_existing_allocation_and_limits_are_logical() {
    let values = vec![Value::Point([1., 2., 3.]); 12];
    let ptr = values.as_ptr();
    let compressed = CompactBranch::from_owned(values).unwrap();
    assert!(matches!(compressed.get(0), Some(Cow::Borrowed(_))));
    let dense = compressed.into_dense();
    assert_eq!(dense.as_ptr(), ptr);
    assert!(CompactBranch::from_owned(vec![Value::Number(0.); MAX_ITEMS + 1]).is_err());
    assert!(matches!(
        CompactBranch::from_owned(vec![Value::Number(-0.); MAX_ITEMS]).unwrap(),
        CompactBranch::Constant { .. }
    ));
    assert!(matches!(
        CompactBranch::from_owned((0..1024).map(|i| Value::Number(f64::from(i))).collect())
            .unwrap(),
        CompactBranch::UnitSequence { .. }
    ));
}
