//! Explicit type facets in the desktop node palette. Keep the existing
//! multilingual scorer, aliases, recency, and wire compatibility untouched.
use crate::ui_polish::{self, Recent};
use nodes::model::{DataType, NodeKind};

fn data_type(token: &str) -> Option<DataType> {
    Some(match token {
        "数値" | "number" | "すうち" => DataType::Number,
        "点" | "point" | "てん" => DataType::Point,
        "曲線" | "curve" | "きょくせん" => DataType::Curve,
        "めっしゅ" | "mesh" => DataType::Mesh,
        "形状" | "geometry" | "けいじょう" => DataType::Geometry,
        "でーた" | "any" | "data" => DataType::Any,
        "数学曲面" | "曲面" | "surface" | "きょくめん" | "すうがくきょくめん" => {
            DataType::Surface
        }
        "立体" | "solid" | "brep-solid" | "りったい" | "そりっど" => DataType::Solid,
        "表示形状" | "displaygeometry" | "display" | "ひょうじけいじょう" => {
            DataType::DisplayGeometry
        }
        "厳密brep" | "brep" | "厳密b-rep" | "げんみつb-rep" => DataType::Brep,
        "cage" | "subd" | "けーじ" => DataType::Cage,
        "gこーど" | "gcode" | "g-code" => DataType::Gcode,
        "平面" | "plane" | "へいめん" => DataType::Plane,
        _ => return None,
    })
}

/// in:/入力: and out:/出力: are AND-ed with ordinary search terms.
/// Facets use declared types (Any is not secretly a concrete type); the wire
/// context is independently applied by the existing rank function.
pub(super) fn rank(
    base: &[NodeKind],
    query: &str,
    recent: &Recent,
    wire: Option<DataType>,
) -> Vec<NodeKind> {
    if !query.contains(':') && !query.contains('：') {
        return ui_polish::rank(base, query, recent, wire);
    }
    let normalized = ui_polish::normalize(query);
    let mut input = Vec::new();
    let mut output = Vec::new();
    let mut text = Vec::new();
    for token in normalized.split_whitespace() {
        if let Some((prefix, value)) = token.split_once(':') {
            let target = match prefix {
                "in" | "input" | "入力" | "にゅうりょく" => Some(&mut input),
                "out" | "output" | "出力" | "しゅつりょく" => Some(&mut output),
                _ => None,
            };
            if let Some(target) = target {
                let Some(kind) = data_type(value) else {
                    return Vec::new();
                };
                if !target.contains(&kind) {
                    target.push(kind);
                }
                continue;
            }
        }
        text.push(token);
    }
    if input.is_empty() && output.is_empty() {
        return ui_polish::rank(base, query, recent, wire);
    }
    let filtered: Vec<_> = base
        .iter()
        .copied()
        .filter(|kind| {
            let spec = kind.spec();
            input
                .iter()
                .all(|t| spec.inputs.iter().any(|s| s.kind == *t))
                && output.iter().all(|t| spec.output == *t)
        })
        .collect();
    ui_polish::rank(&filtered, &text.join(" "), recent, wire)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facets_match_declared_types_and_preserve_normal_search() {
        let base = [NodeKind::Number, NodeKind::CurveLength, NodeKind::Reroute];
        let recent = Recent::default();
        assert_eq!(
            rank(&base, "入力：曲線 ＯＵＴ：ＮＵＭＢＥＲ", &recent, None),
            vec![NodeKind::CurveLength]
        );
        assert_eq!(
            rank(&base, "out:number", &recent, None),
            vec![NodeKind::Number, NodeKind::CurveLength]
        );
        assert!(rank(&base, "in:unknown", &recent, None).is_empty());
        assert!(rank(&base, "in:curve out:point", &recent, None).is_empty());
        assert!(rank(&base, "in:curve", &recent, Some(DataType::Number)).is_empty());
        for query in ["数値", "きょくせん", "ＮＵＭＢＥＲ", "curve length", ""] {
            assert_eq!(
                rank(&base, query, &recent, None),
                ui_polish::rank(&base, query, &recent, None)
            );
        }
    }

    #[test]
    fn english_and_kana_facets_agree_with_canonical_type_names() {
        let base = NodeKind::library();
        let recent = Recent::default();
        for (a, b) in [
            ("input:curve", "ニュウリョク:キョクセン"),
            ("output:surface", "シュツリョク:キョクメン"),
            ("out:solid", "出力:りったい"),
            ("out:displaygeometry", "出力:ひょうじけいじょう"),
            ("out:brep", "出力:げんみつb-rep"),
        ] {
            assert_eq!(rank(&base, a, &recent, None), rank(&base, b, &recent, None));
        }
    }

    #[test]
    fn facets_agree_with_independent_full_catalog_filter() {
        let base = NodeKind::library();
        let expected: Vec<_> = base
            .iter()
            .copied()
            .filter(|kind| {
                kind.spec().output == DataType::Number
                    && kind.spec().inputs.iter().any(|s| s.kind == DataType::Curve)
            })
            .collect();
        let recent = Recent::default();
        assert_eq!(rank(&base, "入力:曲線 出力:数値", &recent, None), expected);
        assert_eq!(
            rank(&base, "in:curve out:number length", &recent, None),
            ui_polish::rank(&expected, "length", &recent, None)
        );
    }
}
