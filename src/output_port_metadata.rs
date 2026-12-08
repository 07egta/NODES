//! Display-only projection of existing declared output contracts.
//! No graph values, evaluator, runtime type inference or persistence.
use eframe::egui;
use nodes::model::{DataType, NodeKind};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, OutputPort, PRIMARY_PORT, PortId, X_PORT, Y_PORT, Z_PORT,
    declared_outputs,
};

type Bilingual = (&'static str, &'static str);
const UNKNOWN: Bilingual = ("未定義", "Not specified");

#[derive(Default)]
struct Facts {
    meaning: Option<Bilingual>,
    unit: Option<&'static str>,
    condition: Option<Bilingual>,
}

fn english_type(kind: DataType) -> &'static str {
    match kind {
        DataType::Number => "Number",
        DataType::Point => "Point",
        DataType::Curve => "Curve",
        DataType::Mesh => "Mesh",
        DataType::Geometry => "Geometry",
        DataType::Any => "Any",
        DataType::Surface => "Mathematical surface",
        DataType::Solid => "B-rep solid",
        DataType::DisplayGeometry => "Display geometry",
        DataType::Brep => "Exact B-rep",
        DataType::Cage => "SubD cage",
        DataType::Gcode => "G-code",
    }
}

// Translations of explicit existing contracts only:
// model.rs Point/Reroute NodeSpec descriptions, gh_sets.rs SetDispatch
// NodeSpec, and multi_port.rs declared_outputs/coordinate projections.
// Never infer units from DataType, input ranges, names or another kind's ID.
fn facts(kind: NodeKind, output: OutputPort) -> Facts {
    if kind == NodeKind::SetDispatch {
        return match output.id {
            PRIMARY_PORT => Facts {
                meaning: Some(("取り出す側で選ばれた要素", "Items selected by side")),
                condition: Some(("0: 真、1: 偽", "0: true, 1: false")),
                ..Facts::default()
            },
            DISPATCH_A_PORT => Facts {
                meaning: Some(("真側の要素", "True-side items")),
                condition: Some(("パターンが 0 以外", "Nonzero pattern")),
                ..Facts::default()
            },
            DISPATCH_B_PORT => Facts {
                meaning: Some(("偽側の要素", "False-side items")),
                condition: Some(("パターンが 0", "Zero pattern")),
                ..Facts::default()
            },
            _ => Facts::default(),
        };
    }
    if output.id == PRIMARY_PORT {
        return match kind {
            NodeKind::Point => Facts {
                meaning: Some((
                    "X・Y・Z 座標から作る点",
                    "Point from X, Y and Z coordinates",
                )),
                unit: Some("mm"),
                ..Facts::default()
            },
            NodeKind::Reroute => Facts {
                meaning: Some(("入力をそのまま渡す", "Passes input through")),
                ..Facts::default()
            },
            _ => Facts::default(),
        };
    }
    if kind.spec().output == DataType::Point && output.kind == DataType::Number {
        let meaning = match output.id {
            X_PORT => Some(("X 成分", "X component")),
            Y_PORT => Some(("Y 成分", "Y component")),
            Z_PORT => Some(("Z 成分", "Z component")),
            _ => None,
        };
        if meaning.is_some() {
            return Facts {
                meaning,
                // Point explicitly documents mm; other Point-typed producers
                // (including vector tuples) need not share that unit.
                unit: (kind == NodeKind::Point).then_some("mm"),
                ..Facts::default()
            };
        }
    }
    Facts::default()
}

fn pair(value: Option<Bilingual>) -> String {
    let (ja, en) = value.unwrap_or(UNKNOWN);
    format!("{ja} / {en}")
}

fn text(kind: NodeKind, port: PortId) -> String {
    let Some(output) = declared_outputs(kind).into_iter().find(|out| out.id == port) else {
        return "出力仕様なし / Output metadata unavailable".into();
    };
    let facts = facts(kind, output);
    let unit = facts.unit.map_or_else(|| pair(None), str::to_owned);
    let mut text = format!(
        "出力 / Output: {}\n意味 / Meaning: {}\n宣言型 / Declared type: {} / {}\n単位 / Unit: {}\n利用条件 / Condition: {}",
        output.label,
        pair(facts.meaning),
        output.kind.label(),
        english_type(output.kind),
        unit,
        pair(facts.condition)
    );
    // Node-wide source text is not an output description and establishes
    // neither a secondary output's meaning nor its unit.
    if port == PRIMARY_PORT && !kind.spec().description.trim().is_empty() {
        text.push_str("\nノード説明（原文） / Node description (original): ");
        text.push_str(kind.spec().description);
    }
    text
}

pub(crate) fn show(ui: &mut egui::Ui, kind: NodeKind, port: PortId) {
    ui.label(text(kind, port));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point_axes_have_distinct_bilingual_meaning_and_explicit_unit() {
        for (port, axis) in [(X_PORT, "X"), (Y_PORT, "Y"), (Z_PORT, "Z")] {
            assert_eq!(
                text(NodeKind::Point, port),
                format!(
                    "出力 / Output: {axis}\n意味 / Meaning: {axis} 成分 / {axis} component\n宣言型 / Declared type: 数値 / Number\n単位 / Unit: mm\n利用条件 / Condition: 未定義 / Not specified"
                )
            );
        }
        let primary = text(NodeKind::Point, PRIMARY_PORT);
        assert!(primary.contains("宣言型 / Declared type: 点 / Point"));
        assert!(primary.contains("単位 / Unit: mm"));
        assert!(primary.contains(NodeKind::Point.spec().description));
    }

    #[test]
    fn dispatch_ids_are_not_coordinate_ids_and_conditions_are_not_inferred() {
        assert_eq!(
            text(NodeKind::SetDispatch, DISPATCH_A_PORT),
            "出力 / Output: A\n意味 / Meaning: 真側の要素 / True-side items\n宣言型 / Declared type: データ / Any\n単位 / Unit: 未定義 / Not specified\n利用条件 / Condition: パターンが 0 以外 / Nonzero pattern"
        );
        assert_eq!(
            text(NodeKind::SetDispatch, DISPATCH_B_PORT),
            "出力 / Output: B\n意味 / Meaning: 偽側の要素 / False-side items\n宣言型 / Declared type: データ / Any\n単位 / Unit: 未定義 / Not specified\n利用条件 / Condition: パターンが 0 / Zero pattern"
        );
        assert!(
            text(NodeKind::SetDispatch, PRIMARY_PORT).contains("0: 真、1: 偽 / 0: true, 1: false")
        );
        assert_eq!(
            text(NodeKind::SetDispatch, Z_PORT),
            "出力仕様なし / Output metadata unavailable"
        );
    }

    #[test]
    fn unknown_facts_remain_unknown_in_both_languages() {
        let vector = text(NodeKind::ConstructVector, X_PORT);
        assert!(vector.contains("単位 / Unit: 未定義 / Not specified"));
        assert!(vector.contains("X 成分 / X component"));
        let number = text(NodeKind::Number, PRIMARY_PORT);
        assert!(number.contains("意味 / Meaning: 未定義 / Not specified"));
        assert!(number.contains("単位 / Unit: 未定義 / Not specified"));
        assert!(number.contains("利用条件 / Condition: 未定義 / Not specified"));
        assert_eq!(
            text(NodeKind::Number, X_PORT),
            "出力仕様なし / Output metadata unavailable"
        );
    }

    #[test]
    fn each_registered_output_uses_its_declared_label_and_type() {
        for &kind in NodeKind::all() {
            for out in declared_outputs(kind) {
                let rendered = text(kind, out.id);
                assert!(rendered.starts_with(&format!("出力 / Output: {}\n", out.label)));
                assert!(rendered.contains(&format!(
                    "宣言型 / Declared type: {} / {}",
                    out.kind.label(),
                    english_type(out.kind)
                )));
                assert!(rendered.contains("単位 / Unit: "));
                assert!(rendered.contains("利用条件 / Condition: "));
            }
        }
    }
}
