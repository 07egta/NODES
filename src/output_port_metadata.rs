//! Presentation-only descriptions of the existing output declarations.
//! Never inspect evaluated data or infer a unit from the declared data type.
use nodes::model::{DataType, NodeKind};
use nodes::multi_port::{
    DISPATCH_A_PORT, DISPATCH_B_PORT, PRIMARY_PORT, PortId, declared_outputs,
    is_copyable_xyz_source,
};

const UNSPECIFIED: &str = "未記載 / Not specified";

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
        DataType::Plane => "Plane",
        DataType::Path => "Path",
        DataType::Null => "Null",
        DataType::Text => "Text",
    }
}

pub(crate) fn tooltip(kind: NodeKind, port: PortId) -> String {
    let Some(output) = declared_outputs(kind).into_iter().find(|p| p.id == port) else {
        return "出力の宣言なし / Output not declared".into();
    };
    // Interpret the label only after resolving the kind-scoped declaration.
    // Dispatch's A/B IDs overlap the XYZ IDs; they are not global axis IDs.
    let (meaning, requirements) = if port == PRIMARY_PORT {
        let meaning = match kind {
            NodeKind::Point => "X・Y・Z 座標から作る点 / Point from X, Y and Z coordinates",
            NodeKind::Reroute => "入力をそのまま渡す / Passes the input through",
            NodeKind::SetDispatch => {
                "選択した側（0: 真、1: 偽） / Selected side (0: true, 1: false)"
            }
            _ => UNSPECIFIED,
        };
        (meaning.to_owned(), UNSPECIFIED)
    } else if kind == NodeKind::SetDispatch {
        let meaning = match port {
            DISPATCH_A_PORT => "真のパターン側 / True-pattern side",
            DISPATCH_B_PORT => "偽のパターン側 / False-pattern side",
            _ => UNSPECIFIED,
        };
        // The existing named Dispatch adapter explicitly refuses baked sources.
        (
            meaning.to_owned(),
            "単一の固定済み出力からは復元不可 / Cannot recover from a single baked output",
        )
    } else if kind.spec().output == DataType::Point && matches!(output.label, "X" | "Y" | "Z") {
        (
            format!("{} 成分 / {} component", output.label, output.label),
            if is_copyable_xyz_source(kind) {
                "試験版の配線編集対象 / Supported by the experimental wiring editor"
            } else {
                "試験版の配線編集対象外 / Outside the experimental wiring editor"
            },
        )
    } else {
        (UNSPECIFIED.to_owned(), UNSPECIFIED)
    };
    // Point explicitly declares millimetres in NodeSpec::description. Do not
    // extend this to vectors, arbitrary numbers, or other geometry types.
    let unit = if kind == NodeKind::Point
        && kind.spec().description.contains("単位は mm。")
        && (port == PRIMARY_PORT || matches!(output.label, "X" | "Y" | "Z"))
    {
        "mm"
    } else {
        UNSPECIFIED
    };
    let mut text = format!(
        "出力 / Output: {}\n意味 / Meaning: {meaning}\n宣言型 / Declared type: {} / {}\n単位 / Unit: {unit}\n利用条件 / Usage requirements: {requirements}",
        output.label,
        output.kind.label(),
        english_type(output.kind),
    );
    // Node-level prose is not an output-specific description. Keep the
    // original Japanese metadata separately labelled; do not fabricate an
    // English translation or promote input constraints to output constraints.
    if port == PRIMARY_PORT && !kind.spec().description.trim().is_empty() {
        text.push_str("\nノード説明（原文） / Node description (original): ");
        text.push_str(kind.spec().description);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodes::multi_port::{X_PORT, Y_PORT, Z_PORT};

    #[test]
    fn xyz_use_the_exact_declaration_and_only_explicit_units() {
        for (port, axis) in [(X_PORT, "X"), (Y_PORT, "Y"), (Z_PORT, "Z")] {
            let point = tooltip(NodeKind::Point, port);
            assert_eq!(
                point,
                format!(
                    "出力 / Output: {axis}\n意味 / Meaning: {axis} 成分 / {axis} component\n宣言型 / Declared type: 数値 / Number\n単位 / Unit: mm\n利用条件 / Usage requirements: 試験版の配線編集対象 / Supported by the experimental wiring editor"
                )
            );
            let vector = tooltip(NodeKind::ConstructVector, port);
            assert!(vector.contains(&format!("意味 / Meaning: {axis} 成分 / {axis} component")));
            assert!(vector.contains("宣言型 / Declared type: 数値 / Number"));
            assert!(vector.contains("単位 / Unit: 未記載 / Not specified"));
        }
    }

    #[test]
    fn dispatch_ids_are_not_coordinates_and_any_is_not_a_runtime_type() {
        assert_eq!(DISPATCH_A_PORT, X_PORT);
        assert_eq!(DISPATCH_B_PORT, Y_PORT);
        let a = tooltip(NodeKind::SetDispatch, DISPATCH_A_PORT);
        let b = tooltip(NodeKind::SetDispatch, DISPATCH_B_PORT);
        assert!(a.contains("出力 / Output: A\n意味 / Meaning: 真のパターン側 / True-pattern side"));
        assert!(
            b.contains("出力 / Output: B\n意味 / Meaning: 偽のパターン側 / False-pattern side")
        );
        for text in [a, b] {
            assert!(text.contains("宣言型 / Declared type: データ / Any"));
            assert!(text.contains("単位 / Unit: 未記載 / Not specified"));
            assert!(text.contains("Cannot recover from a single baked output"));
            assert!(!text.contains("component"));
        }
    }

    #[test]
    fn ordinary_primary_uses_only_node_level_prose_and_declared_type() {
        let text = tooltip(NodeKind::Add, PRIMARY_PORT);
        assert!(text.contains("出力 / Output: Result"));
        assert!(text.contains("意味 / Meaning: 未記載 / Not specified"));
        assert!(text.contains("宣言型 / Declared type: 数値 / Number"));
        assert!(text.contains("単位 / Unit: 未記載 / Not specified"));
        assert!(text.contains("利用条件 / Usage requirements: 未記載 / Not specified"));
        assert!(text.ends_with(NodeKind::Add.spec().description));
        assert_eq!(
            tooltip(NodeKind::Add, X_PORT),
            "出力の宣言なし / Output not declared"
        );
        assert_eq!(
            tooltip(NodeKind::Point, u32::MAX),
            "出力の宣言なし / Output not declared"
        );
        assert!(tooltip(NodeKind::Point, PRIMARY_PORT).contains("単位 / Unit: mm"));
    }

    #[test]
    fn every_declared_output_has_bilingual_fields_without_runtime_data() {
        for &kind in NodeKind::all() {
            for output in declared_outputs(kind) {
                let text = tooltip(kind, output.id);
                assert!(text.starts_with(&format!("出力 / Output: {}\n", output.label)));
                assert!(text.contains(&format!(
                    "宣言型 / Declared type: {} / {}",
                    output.kind.label(),
                    english_type(output.kind)
                )));
                assert!(text.contains("\n意味 / Meaning: "));
                assert!(text.contains("\n単位 / Unit: "));
                assert!(text.contains("\n利用条件 / Usage requirements: "));
            }
        }
    }
}
