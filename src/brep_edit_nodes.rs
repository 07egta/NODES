//! Native B-rep edit nodes. All selected faces use local integer topology indices.
use crate::engine::num;
use crate::kernel_bridge::{self as kb, BrepValue, R, Stop, brep, kernel, p3, stopped};
use crate::model::{NodeKind as K, Value};
use solidcraft_kernel::{self as sk, nodes_topology as topo};
use std::sync::Arc;

fn input<'a>(a: &[&'a Value]) -> R<&'a BrepValue> {
    match a.first() {
        Some(Value::Brep(b)) if !b.body().is_mesh() => Ok(b.as_ref()),
        _ => Err("メッシュではなく厳密 B-rep を接続してください。".into()),
    }
}

fn face_index(b: &BrepValue, index: f64) -> R<usize> {
    if !index.is_finite() || index < 0. || index.fract() != 0. || index >= b.face_count() as f64 {
        return Err("有効な整数の面番号 (0 始まり) を指定してください。".into());
    }
    Ok(index as usize)
}

fn output(body: sk::Body, stop: Stop) -> R<Vec<Value>> {
    Ok(vec![Value::Brep(Arc::new(brep(body, stop)?))])
}

pub fn run(kind: K, a: &[&Value], stop: Stop) -> R<Vec<Value>> {
    stopped(stop)?;
    let b = input(a)?;
    let body = b.body();
    match kind {
        K::ExactBrepFaces => {
            let index = num(a, 1)?;
            let indices = if index == -1. {
                if b.face_count() > 64 {
                    return Err(
                        "一度に分解できる面は64面までです。面番号で選択してください。".into(),
                    );
                }
                0..b.face_count()
            } else {
                let i = face_index(b, index)?;
                i..i + 1
            };
            let mut values = Vec::new();
            let mut weight = 0usize;
            for i in indices {
                let face = kernel("B-rep 面の抽出", stop, || topo::copy_face(body, i))?;
                let value = brep(face, stop)?;
                weight = weight.saturating_add(value.weight());
                if weight > 1_000_000 {
                    return Err("分解結果が大きすぎます。面を個別に抽出してください。".into());
                }
                values.push(Value::Brep(Arc::new(value)));
            }
            Ok(values)
        }
        K::ExactBrepVertices => Ok(kernel("B-rep 頂点", stop, || {
            topo::vertices(body, kb::limits::MAX_SAMPLES)
        })?
        .into_iter()
        .map(|v| Value::Point(p3(v)))
        .collect()),
        K::ExactBrepFaceEdges | K::ExactBrepFaceNeighbors => {
            let i = face_index(b, num(a, 1)?)?;
            let indices = kernel("B-rep 隣接・稜線", stop, || {
                if kind == K::ExactBrepFaceEdges {
                    topo::face_edges(body, i)
                } else {
                    topo::face_neighbors(body, i)
                }
            })?;
            Ok(indices
                .into_iter()
                .map(|v| Value::Number(v as f64))
                .collect())
        }
        K::ExactBrepTopologyClosed => Ok(vec![Value::Number(f64::from(u8::from(kernel(
            "B-rep 位相閉鎖チェック",
            stop,
            || topo::topology_closed(body),
        )?)))]),
        K::ExactRemoveFace => {
            let i = face_index(b, num(a, 1)?)?;
            output(
                kernel("B-rep 面除去", stop, || sk::remove_faces(body, &[i]))?,
                stop,
            )
        }
        K::ExactHealFace => {
            let i = face_index(b, num(a, 1)?)?;
            if !kernel("修復前の位相検査", stop, || {
                topo::topology_closed(body)
            })? {
                return Err("修復付き削除には位相的に閉じた B-rep が必要です。".into());
            }
            let result = kernel("B-rep 面削除・修復", stop, || {
                sk::delete_faces(body, &[i])
            })?;
            if !kernel("修復後の位相検査", stop, || {
                topo::topology_closed(&result)
            })? {
                return Err("修復結果の位相が閉じていません。入力は変更していません。".into());
            }
            output(result, stop)
        }
        K::ExactUntrimFace => {
            let i = face_index(b, num(a, 1)?)?;
            let outer = num(a, 2)? != 0.;
            output(
                kernel("B-rep トリム解除", stop, || {
                    sk::untrim(body, i, sk::UntrimHoles::All, outer, false)
                })?,
                stop,
            )
        }
        K::ExactReverseSheet => output(
            kernel("B-rep 法線反転", stop, || sk::reverse_faces(body, &[]))?,
            stop,
        ),
        _ => Err("未対応の B-rep ノードです。".into()),
    }
}
