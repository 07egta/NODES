//! Independent display fixtures: literal expectations for real registered kinds.
use super::*;

#[test]
fn input_details_distinguish_length_angle_and_unknown_units() {
    let box_inputs = NodeKind::Box.spec().inputs;
    assert_eq!(box_inputs[0].label, "幅");
    assert_eq!(
        input_detail(NodeKind::Box, &box_inputs[0]),
        "型: 数値  /  単位: mm（モデル座標）  /  既定値: 40  /  設定範囲: 0.1 〜 2000"
    );

    let rotate = NodeKind::Rotate.spec().inputs;
    assert_eq!(input_unit(NodeKind::Rotate, &rotate[1]), "度（°）");
    assert_eq!(input_unit(NodeKind::Rotate, &rotate[2]), "なし（選択番号）");
    assert_eq!(
        input_detail(NodeKind::Rotate, &rotate[0]),
        "型: 形状（点・曲線・メッシュ）  /  単位: —（数値以外）  /  既定値なし（接続・設定を確認）"
    );

    let sinc = NodeKind::MathSinc.spec().inputs;
    assert_eq!(input_unit(NodeKind::MathSinc, &sinc[0]), "rad（ラジアン）");
    let add = NodeKind::Add.spec().inputs;
    assert_eq!(input_unit(NodeKind::Add, &add[0]), "記載なし");
    let scale = NodeKind::Scale.spec().inputs;
    assert_eq!(input_unit(NodeKind::Scale, &scale[1]), "なし（倍率）");
    let dispatch = NodeKind::SetDispatch.spec().inputs;
    assert_eq!(input_unit(NodeKind::SetDispatch, &dispatch[0]), "記載なし");
    assert!(input_detail(NodeKind::SetDispatch, &dispatch[1]).contains("既定値なし"));
    assert!(!input_detail(NodeKind::SetDispatch, &dispatch[1]).contains("0 〜 0"));
}

#[test]
fn registered_outputs_preserve_actual_order_labels_and_types() {
    let expected_point = [
        "Result（主出力）  /  型: 点  /  単位: mm（座標）",
        "X（補助出力）  /  型: 数値  /  単位: mm（座標）",
        "Y（補助出力）  /  型: 数値  /  単位: mm（座標）",
        "Z（補助出力）  /  型: 数値  /  単位: mm（座標）",
    ];
    let point: Vec<_> = declared_outputs(NodeKind::Point)
        .iter()
        .map(|port| output_detail(NodeKind::Point, port))
        .collect();
    assert_eq!(point, expected_point);

    let dispatch: Vec<_> = declared_outputs(NodeKind::SetDispatch)
        .iter()
        .map(|port| output_detail(NodeKind::SetDispatch, port))
        .collect();
    assert_eq!(
        dispatch,
        [
            "Result（主出力）  /  型: データ（種類は処理による）  /  単位: 記載なし",
            "A（補助出力）  /  型: データ（種類は処理による）  /  単位: 記載なし",
            "B（補助出力）  /  型: データ（種類は処理による）  /  単位: 記載なし",
        ]
    );

    let degrees = declared_outputs(NodeKind::Degrees);
    assert_eq!(degrees.len(), 1);
    assert_eq!(
        output_detail(NodeKind::Degrees, &degrees[0]),
        "Result（主出力）  /  型: 数値  /  単位: 度（°）"
    );
    let radians = declared_outputs(NodeKind::Radians);
    assert_eq!(
        output_detail(NodeKind::Radians, &radians[0]),
        "Result（主出力）  /  型: 数値  /  単位: rad（ラジアン）"
    );
}

#[test]
fn generic_help_never_claims_a_zero_input_node_can_run_without_setup() {
    let text = example(NodeKind::RemoteReceive);
    assert!(text.contains("登録上の入力はありません"));
    assert!(text.contains("ノード固有の設定が必要な場合があります"));
    assert!(text.contains("個別の実行例は未登録"));
    assert!(!text.contains("そのまま使えます"));
    assert!(worked_example(NodeKind::RemoteReceive).is_none());
    assert_eq!(
        example(NodeKind::Add),
        "A = 2、B = 3 にする。出力: 数値 5。"
    );
    assert!(worked_example(NodeKind::Cluster).is_none());
}

fn rendered_labels(kind: NodeKind) -> Vec<String> {
    fn collect(shape: &egui::Shape, labels: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(text) => labels.push(text.galley.text().to_owned()),
            egui::Shape::Vec(items) => {
                for item in items {
                    collect(item, labels);
                }
            }
            _ => {}
        }
    }

    let ctx = egui::Context::default();
    theme::configure(&ctx, theme::Mode::Melt);
    let frame = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200., 900.),
            )),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| node_page(ui, kind));
        },
    );
    let mut labels = Vec::new();
    for shape in frame.shapes {
        collect(&shape.shape, &mut labels);
    }
    labels
}

#[test]
fn point_page_renders_description_input_units_and_every_output() {
    let labels = rendered_labels(NodeKind::Point);
    for needle in [
        "説明",
        "X・Y・Z 座標から点を作ります。単位は mm。",
        "入力",
        "型: 数値  /  単位: mm（モデル座標）",
        "処理: Item",
        "出力",
        "Result（主出力）",
        "X（補助出力）",
        "Y（補助出力）",
        "Z（補助出力）",
        "小さな実習",
        "出力: 点 (10, 20, 0)",
    ] {
        assert!(
            labels.iter().any(|label| label.contains(needle)),
            "missing {needle:?}: {labels:?}"
        );
    }
}

#[test]
fn generic_page_renders_setup_guide_and_unknown_units_without_availability_claim() {
    let labels = rendered_labels(NodeKind::RemoteReceive);
    assert!(
        labels
            .iter()
            .any(|label| label.contains("入出力の手がかり（実行例ではありません）"))
    );
    assert!(
        labels
            .iter()
            .any(|label| label.contains("登録上の入力はありません"))
    );
    assert!(
        !labels
            .iter()
            .any(|label| label.contains("そのまま使えます"))
    );
    let labels = rendered_labels(NodeKind::Add);
    assert!(labels.iter().any(|label| label.contains("単位: 記載なし")));
}
