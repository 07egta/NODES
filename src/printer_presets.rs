//! Printer table for the G-code nodes. One `PrinterSpec` per machine.
//!
//! Adding a printer means adding one entry to `PRINTERS`. The index in this table is the
//! number that node graphs and `mesh_fabrication` store, so the first entries must never move.
//! Entries 0 to 4 are the five presets that existed before the table (`LEGACY_COUNT`).
//!
//! Values come from manufacturer specifications and firmware documentation. They are facts
//! for planning, not a licence to copy another slicer's start or end G-code.

/// Motion firmware family. It decides which start and end commands are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Firmware {
    Marlin,
    Klipper,
    Prusa,
    Bambu,
    RepRapFirmware,
}

/// Where machine coordinates (0, 0) is relative to the design coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Origin {
    /// Design (0, 0) is the bed's front-left corner.
    #[default]
    Corner,
    /// Design (0, 0) is the bed centre (machine 90, 90 on a 180 mm bed).
    Center,
}

/// Purge line in machine coordinates: start X, Y, and length along X, mm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Purge {
    pub x: f64,
    pub y: f64,
    pub length_mm: f64,
}

/// Facts about one machine.
#[derive(Clone, Debug, PartialEq)]
pub struct PrinterSpec {
    /// Stable snake_case id. Never reuse or rename a shipped id.
    pub id: &'static str,
    /// Brand in Latin letters, used as the first level of the picker.
    pub brand: &'static str,
    pub name_ja: &'static str,
    pub name_en: &'static str,
    pub firmware: Firmware,
    /// Build volume X, Y, Z in mm.
    pub bed_mm: [f64; 3],
    pub origin: Origin,
    pub nozzle_mm_default: f64,
    /// Highest nozzle temperature to write, ℃. 0 for unheated machines.
    pub nozzle_c_max: f64,
    /// Highest bed temperature to write, ℃. 0 for unheated machines.
    pub bed_c_max: f64,
    /// Highest print or travel speed to write, mm/s.
    pub max_speed_mm_s: f64,
    /// Acceleration limit, mm/s². 0 = not known.
    pub max_accel: f64,
    pub has_auto_leveling: bool,
    /// Command that starts bed levelling, when the machine needs one written.
    /// None uses the firmware default for the family.
    pub leveling_cmd: Option<&'static str>,
    pub purge: Option<Purge>,
    pub heated_chamber: bool,
    /// Clay extruder: no heater, fan or purge line is written.
    pub clay: bool,
    pub notes_ja: &'static str,
    pub sources: &'static [&'static str],
}

/// Entries 0 to 4 keep the numbers used before the table existed.
pub const LEGACY_COUNT: usize = 5;
/// Id of the generic Marlin entry. Its bed size is typed in by the user.
pub const GENERIC_MARLIN_ID: &str = "generic_marlin";

const DEFAULT_PURGE: Purge = Purge {
    x: 10.0,
    y: 4.0,
    length_mm: 120.0,
};

pub static PRINTERS: &[PrinterSpec] = &[
    PrinterSpec {
        id: "bambu_a1_mini",
        brand: "Bambu Lab",
        name_ja: "Bambu Lab A1 mini（原点は角）",
        name_en: "Bambu Lab A1 mini (corner origin)",
        firmware: Firmware::Bambu,
        bed_mm: [180.0, 180.0, 180.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 80.0,
        max_speed_mm_s: 500.0,
        max_accel: 0.0,
        has_auto_leveling: true,
        leveling_cmd: None,
        purge: Some(DEFAULT_PURGE),
        heated_chamber: false,
        clay: false,
        notes_ja: "既存の値。公式の方法は Bambu Studio の .gcode.3mf で、この生の G-code は動作未確認です。レベリングは機器側が行います。",
        sources: &[],
    },
    PrinterSpec {
        id: "bambu_a1_mini_center",
        brand: "Bambu Lab",
        name_ja: "Bambu Lab A1 mini（原点は中心 90,90）",
        name_en: "Bambu Lab A1 mini (centre origin)",
        firmware: Firmware::Bambu,
        bed_mm: [180.0, 180.0, 180.0],
        origin: Origin::Center,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 80.0,
        max_speed_mm_s: 500.0,
        max_accel: 0.0,
        has_auto_leveling: true,
        leveling_cmd: None,
        purge: Some(DEFAULT_PURGE),
        heated_chamber: false,
        clay: false,
        notes_ja: "既存の値。原点を中心にした設計座標を使います。Bambu の生 G-code は動作未確認です。",
        sources: &[],
    },
    PrinterSpec {
        id: "flashforge_creator5",
        brand: "FlashForge",
        name_ja: "FlashForge Creator 5",
        name_en: "FlashForge Creator 5",
        firmware: Firmware::Marlin,
        bed_mm: [256.0, 256.0, 256.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 120.0,
        max_speed_mm_s: 300.0,
        max_accel: 0.0,
        has_auto_leveling: false,
        leveling_cmd: None,
        purge: Some(DEFAULT_PURGE),
        heated_chamber: false,
        clay: false,
        notes_ja: "既存の値。ファームウェアの種類と自動レベリングは実機で確認してください。",
        sources: &[],
    },
    PrinterSpec {
        id: "tronxy_moore1_clay",
        brand: "TRONXY",
        name_ja: "TRONXY Moore 1（粘土）",
        name_en: "TRONXY Moore 1 (clay)",
        firmware: Firmware::Marlin,
        bed_mm: [180.0, 180.0, 180.0],
        origin: Origin::Corner,
        nozzle_mm_default: 2.0,
        nozzle_c_max: 0.0,
        bed_c_max: 0.0,
        max_speed_mm_s: 40.0,
        max_accel: 0.0,
        has_auto_leveling: false,
        leveling_cmd: None,
        purge: None,
        heated_chamber: false,
        clay: true,
        notes_ja: "既存の値。粘土用の押出筒です。加熱・ファン・パージは書き出しません。",
        sources: &[],
    },
    PrinterSpec {
        id: GENERIC_MARLIN_ID,
        brand: "Marlin",
        name_ja: "Marlin 汎用（ベッドは手入力）",
        name_en: "Generic Marlin (bed typed in)",
        firmware: Firmware::Marlin,
        bed_mm: [220.0, 220.0, 250.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 120.0,
        max_speed_mm_s: 500.0,
        max_accel: 0.0,
        has_auto_leveling: false,
        leveling_cmd: None,
        purge: Some(DEFAULT_PURGE),
        heated_chamber: false,
        clay: false,
        notes_ja: "寸法は例です。実機の寸法と ADVANCED_PAUSE_FEATURE の有無を確認してください。",
        sources: &[],
    },
    // Researched entries (generated by a validating script from the research JSON).
    PrinterSpec {
        id: "kobra_3",
        brand: "Anycubic",
        name_ja: "Kobra 3",
        name_en: "Kobra 3",
        firmware: Firmware::Klipper,
        bed_mm: [250.0, 250.0, 260.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 110.0,
        max_speed_mm_s: 600.0,
        max_accel: 20000.0,
        has_auto_leveling: true,
        leveling_cmd: None,
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "公式ストアの値。LeviQ 3.0 自動レベリング、Z-Offset対応。ファームはKobra OS表記で、Klipper系かどうかは未確認(firmwareの値は推定)。G29はLeviQ内部の実装未確認。パージ位置は未確認。 ファームと命令は未確認のため、レベリング命令は書き出しません。",
        sources: &["https://store.anycubic.com/collections/fdm-printer/products/anycubic-kobra-3"],
    },
    PrinterSpec {
        id: "kobra_s1",
        brand: "Anycubic",
        name_ja: "Kobra S1",
        name_en: "Kobra S1",
        firmware: Firmware::Klipper,
        bed_mm: [250.0, 250.0, 250.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 320.0,
        bed_c_max: 120.0,
        max_speed_mm_s: 600.0,
        max_accel: 20000.0,
        has_auto_leveling: true,
        leveling_cmd: None,
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "LeviQ 3.0 自動レベリング。標準0.4mm、0.2/0.6/0.8mmオプション。クローズド筐体だがヒーター付きチャンバーは無し(公式表記)。ファーム非表示のためfirmwareは推定。Kobra S1 Maxは350mm角でアクティブチャンバー65℃とソースに記載(別機種のため本エントリには含めず)。 ファームと命令は未確認のため、レベリング命令は書き出しません。",
        sources: &[
            "https://www.3djake.com/anycubic-3d-printer-and-accessories/kobra-s1",
            "https://store.anycubic.com/collections/kobra-series",
        ],
    },
    PrinterSpec {
        id: "kobra_2_neo",
        brand: "Anycubic",
        name_ja: "Kobra 2 Neo",
        name_en: "Kobra 2 Neo",
        firmware: Firmware::Marlin,
        bed_mm: [220.0, 220.0, 250.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 260.0,
        bed_c_max: 110.0,
        max_speed_mm_s: 300.0,
        max_accel: 0.0,
        has_auto_leveling: true,
        leveling_cmd: Some("G29"),
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "LeviQ自動レベリング。ソースはKobra系のメインボードがMarlin 2.0と記載(Neo個別の明記は未確認)。速度・加速は未取得。Neoは速度重視の2シリーズ入門機。パージ位置は未確認。 速度上限は未確認の既定値(300 mm/s)。",
        sources: &["https://all3dp.com/1/anycubic-kobra-buyers-guide-5-models-compared/"],
    },
    PrinterSpec {
        id: "a1_mini",
        brand: "Bambu",
        name_ja: "Bambu Lab A1 mini",
        name_en: "Bambu Lab A1 mini",
        firmware: Firmware::Bambu,
        bed_mm: [180.0, 180.0, 180.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 80.0,
        max_speed_mm_s: 500.0,
        max_accel: 10000.0,
        has_auto_leveling: true,
        leveling_cmd: None,
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "ベッド最大80℃はTDS記載。公式Wikiではベッドのトラミングは手動（分解・交換時など）で、キャリブレーションは本体メニューから実行。自動補正の方式は未確認。Bambu独自FWのためstart G-codeのパージ位置は非公開（要検証）。",
        sources: &[
            "https://www.3dprintergear.com.au/assets/files/A1%20Mini%20TDS.pdf",
            "https://wiki.bambulab.com/en/a1-mini/maintenance/manual-bed-tramming",
        ],
    },
    PrinterSpec {
        id: "a1",
        brand: "Bambu",
        name_ja: "Bambu Lab A1",
        name_en: "Bambu Lab A1",
        firmware: Firmware::Bambu,
        bed_mm: [256.0, 256.0, 256.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 500.0,
        max_accel: 10000.0,
        has_auto_leveling: true,
        leveling_cmd: None,
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "スペックシートでベッド100℃・ノズル300℃・500mm/s・10000mm/s²を確認。自動レベリング方式はシートに記載なし（A1系の自動キャリブレーションありと想定、要検証）。オープン機。",
        sources: &["https://cdn.shopify.com/s/files/1/0635/8247/0318/files/A1_Spec_EN_1.pdf"],
    },
    PrinterSpec {
        id: "p1p",
        brand: "Bambu",
        name_ja: "Bambu Lab P1P",
        name_en: "Bambu Lab P1P",
        firmware: Firmware::Bambu,
        bed_mm: [256.0, 256.0, 256.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 300.0,
        max_accel: 0.0,
        has_auto_leveling: true,
        leveling_cmd: None,
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "比較記事でビルド256^3・ノズル300℃・ベッド100℃・自動レベリングありを確認。非密閉（オープン）。速度・加速度は未確認（P1S同系で500mm/s等の値が流通するが公式未確認）。 速度上限は未確認の既定値(300 mm/s)。",
        sources: &["https://all3dp.com/2/bambu-lab-p1p-vs-x1-carbon-differences/"],
    },
    PrinterSpec {
        id: "p1s",
        brand: "Bambu",
        name_ja: "Bambu Lab P1S",
        name_en: "Bambu Lab P1S",
        firmware: Firmware::Bambu,
        bed_mm: [256.0, 256.0, 256.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 500.0,
        max_accel: 20000.0,
        has_auto_leveling: true,
        leveling_cmd: None,
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "レビュー記事で自動レベリング・500mm/s・20000mm/s²・樹脂ケース密閉を確認。チャンバーは加熱なし（パッシブ）。センサー方式・パージ位置は未確認。",
        sources: &[
            "https://www.tomshardware.com/reviews/bambu-lab-p1s",
            "https://all3dp.com/2/bambu-lab-p1p-vs-x1-carbon-differences/",
        ],
    },
    PrinterSpec {
        id: "x1c",
        brand: "Bambu",
        name_ja: "Bambu Lab X1 Carbon",
        name_en: "Bambu Lab X1 Carbon",
        firmware: Firmware::Bambu,
        bed_mm: [256.0, 256.0, 256.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 110.0,
        max_speed_mm_s: 500.0,
        max_accel: 20000.0,
        has_auto_leveling: true,
        leveling_cmd: None,
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "LiDARによる自動レベリングを比較記事で確認。ベッド110℃。密閉筐体だがチャンバー加熱はなし。速度・加速度は記事に記載なしで、500/20000は別資料の値（要検証）。",
        sources: &["https://all3dp.com/2/bambu-lab-p1p-vs-x1-carbon-differences/"],
    },
    PrinterSpec {
        id: "x1e",
        brand: "Bambu",
        name_ja: "Bambu Lab X1E",
        name_en: "Bambu Lab X1E",
        firmware: Firmware::Bambu,
        bed_mm: [256.0, 256.0, 256.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 320.0,
        bed_c_max: 120.0,
        max_speed_mm_s: 500.0,
        max_accel: 20000.0,
        has_auto_leveling: false,
        leveling_cmd: None,
        purge: None,
        heated_chamber: true,
        clay: false,
        notes_ja: "記事記載: ノズル320℃、ベッド110℃（220V）/120℃（110V）、チャンバー加熱最大60℃、硬化鋼ノズル。レベリング方式は未記載（要検証）。加速度は記事本文で20000mm/s²、表では20m/s²と表記が揺れている。",
        sources: &[
            "https://3dprintingindustry.com/news/bambu-lab-launches-the-x1e-for-engineering-grade-desktop-3d-printing-technical-specifications-and-pricing-225285/",
        ],
    },
    PrinterSpec {
        id: "h2d",
        brand: "Bambu",
        name_ja: "Bambu Lab H2D",
        name_en: "Bambu Lab H2D",
        firmware: Firmware::Bambu,
        bed_mm: [325.0, 320.0, 325.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 350.0,
        bed_c_max: 120.0,
        max_speed_mm_s: 1000.0,
        max_accel: 20000.0,
        has_auto_leveling: false,
        leveling_cmd: None,
        purge: None,
        heated_chamber: true,
        clay: false,
        notes_ja: "記事記載: 単ノズル325x320x325、デュアルノズル時300x320x325（合計350x320x325相当）、ノズル最大350℃、ベッド120℃、チャンバー加熱最大65℃、ツールヘッド1000mm/s、20000mm/s²。デュアル時のX/Yオフセットは自動管理、ノズルはエディカレント較正。ベッドレベリング方式は未記載（要検証）。",
        sources: &[
            "https://3dprintingindustry.com/news/bambu-labs-new-h2d-3d-printer-technical-specifications-and-pricing-237763/",
        ],
    },
    PrinterSpec {
        id: "p2s",
        brand: "Bambu",
        name_ja: "Bambu Lab P2S",
        name_en: "Bambu Lab P2S",
        firmware: Firmware::Bambu,
        bed_mm: [256.0, 256.0, 256.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 110.0,
        max_speed_mm_s: 600.0,
        max_accel: 20000.0,
        has_auto_leveling: false,
        leveling_cmd: None,
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "公式Wiki記載: 256^3、ノズル300℃、ベッド110℃、ツールヘッド600mm/s、20000mm/s²、能動チャンバー加熱なし（密閉筐体）。エディカレントセンサーはフロー較正用と説明されているが、ベッドレベリングの有無・方式は未確認（要検証）。P1Sは継続販売。",
        sources: &[
            "https://wiki.bambulab.com/en/p2s/manual/p2s-faq",
            "https://blog.bambulab.com/the-icon-redefined-meet-the-p2s-a-completely-reengineered-version-of-the-ultra-productive-p1-series",
        ],
    },
    PrinterSpec {
        id: "ender3_v3",
        brand: "Creality",
        name_ja: "Ender-3 V3",
        name_en: "Ender-3 V3",
        firmware: Firmware::Klipper,
        bed_mm: [220.0, 220.0, 250.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 110.0,
        max_speed_mm_s: 600.0,
        max_accel: 20000.0,
        has_auto_leveling: true,
        leveling_cmd: Some("BED_MESH_CALIBRATE"),
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "公式ページで速度600mm/sは注記(アスタリスク)付き。実用値はもっと低い可能性。Klipper系(CrealityOS表記の場合あり)。ハンズフリー自動レベリング。パージ位置は未確認。",
        sources: &[
            "https://store.creality.com/blog/ender-3-v3-vs-v3-se-vs-v3-ke",
            "https://www.creality.com/products/creality-ender-3-v3",
        ],
    },
    PrinterSpec {
        id: "ender3_v3_se",
        brand: "Creality",
        name_ja: "Ender-3 V3 SE",
        name_en: "Ender-3 V3 SE",
        firmware: Firmware::Marlin,
        bed_mm: [220.0, 220.0, 250.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 260.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 250.0,
        max_accel: 2500.0,
        has_auto_leveling: true,
        leveling_cmd: Some("G29"),
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "公式比較記事では標準Marlin。推奨速度は約180mm/s、最大250mm/s。ノズル上限260℃とV3より低い。G29はMarlin標準コマンドとして記載(本機の実装は未確認)。パージ位置は未確認。",
        sources: &[
            "https://store.creality.com/blog/ender-3-v3-vs-v3-se-vs-v3-ke",
            "https://www.tomshardware.com/reviews/creality-ender-3-v3-se",
        ],
    },
    PrinterSpec {
        id: "ender3_v3_ke",
        brand: "Creality",
        name_ja: "Ender-3 V3 KE",
        name_en: "Ender-3 V3 KE",
        firmware: Firmware::Klipper,
        bed_mm: [220.0, 220.0, 240.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 500.0,
        max_accel: 8000.0,
        has_auto_leveling: true,
        leveling_cmd: Some("BED_MESH_CALIBRATE"),
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "ファームはCrealityOS(Klipperの非公開派生)と公式比較記事に記載。Z高さ240mm。公称は速度500/加速8000、実用は約300mm/s。パージ位置は未確認。",
        sources: &["https://store.creality.com/blog/ender-3-v3-vs-v3-se-vs-v3-ke"],
    },
    PrinterSpec {
        id: "k1",
        brand: "Creality",
        name_ja: "K1",
        name_en: "K1",
        firmware: Firmware::Klipper,
        bed_mm: [220.0, 220.0, 250.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 600.0,
        max_accel: 20000.0,
        has_auto_leveling: true,
        leveling_cmd: Some("BED_MESH_CALIBRATE"),
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "CrealityOS(Klipper系、オープンソース表記)。自動レベリングは標準。ノズルは銅製。チャンバーはパッシブ加熱(アクティブ加熱なし)。パージ位置は未確認。",
        sources: &[
            "https://all3dp.com/2/creality-k1-vs-k1c-vs-k1-max-comparison-differences/",
            "https://blog.geekbuying.com/2024/08/compare-creality-3d-printers-k2-plus-and-k1-series",
        ],
    },
    PrinterSpec {
        id: "k1c",
        brand: "Creality",
        name_ja: "K1C",
        name_en: "K1C",
        firmware: Firmware::Klipper,
        bed_mm: [220.0, 220.0, 250.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 600.0,
        max_accel: 20000.0,
        has_auto_leveling: true,
        leveling_cmd: Some("BED_MESH_CALIBRATE"),
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "CrealityOS(Klipper系)。ホットエンドは鋼チップ一体型ヒートブレーク。アクリル/ガラスの囲いあり、チャンバーはパッシブ加熱。パージ位置は未確認。",
        sources: &[
            "https://all3dp.com/2/creality-k1-vs-k1c-vs-k1-max-comparison-differences/",
            "https://blog.geekbuying.com/2024/08/compare-creality-3d-printers-k2-plus-and-k1-series",
        ],
    },
    PrinterSpec {
        id: "k1_max",
        brand: "Creality",
        name_ja: "K1 Max",
        name_en: "K1 Max",
        firmware: Firmware::Klipper,
        bed_mm: [300.0, 300.0, 300.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 600.0,
        max_accel: 20000.0,
        has_auto_leveling: true,
        leveling_cmd: Some("BED_MESH_CALIBRATE"),
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "ソースの寸法表記に誤植の疑いあり(30x300x300と記載)、300立方として記載。CrealityOS(Klipper系)。銅ノズル標準。チャンバーはパッシブ加熱。パージ位置は未確認。",
        sources: &[
            "https://all3dp.com/2/creality-k1-vs-k1c-vs-k1-max-comparison-differences/",
            "https://blog.geekbuying.com/2024/08/compare-creality-3d-printers-k2-plus-and-k1-series",
        ],
    },
    PrinterSpec {
        id: "k2_plus",
        brand: "Creality",
        name_ja: "K2 Plus",
        name_en: "K2 Plus",
        firmware: Firmware::Klipper,
        bed_mm: [350.0, 350.0, 350.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 350.0,
        bed_c_max: 120.0,
        max_speed_mm_s: 600.0,
        max_accel: 30000.0,
        has_auto_leveling: true,
        leveling_cmd: None,
        purge: None,
        heated_chamber: true,
        clay: false,
        notes_ja: "CrealityOS(Klipper系、オープンソース表記)。アクティブ加熱チャンバー(最大60℃)。スマート自動レベリングはファームアップデートで対応とソースに記載。ノズル径0.4は推定で未確認。パージ位置は未確認。 ファームと命令は未確認のため、レベリング命令は書き出しません。",
        sources: &[
            "https://www.creality.com/products/k2-series",
            "https://blog.geekbuying.com/2024/08/compare-creality-3d-printers-k2-plus-and-k1-series",
        ],
    },
    PrinterSpec {
        id: "neptune_4",
        brand: "Elegoo",
        name_ja: "Neptune 4",
        name_en: "Neptune 4",
        firmware: Firmware::Klipper,
        bed_mm: [225.0, 225.0, 265.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 300.0,
        max_accel: 0.0,
        has_auto_leveling: true,
        leveling_cmd: None,
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "【要確認】Neptune 4 本体の公式ページは未取得。寸法はPro版ページの値を流用(同系統の推定)。Klipper系の推定。速度・加速・ベッド温度は未取得。 ベッド上限は未確認の既定値(100℃)。 速度上限は未確認の既定値(300 mm/s)。 ファームと命令は未確認のため、レベリング命令は書き出しません。",
        sources: &["https://www.elegoo.com/en-ca/products/elegoo-neptune-4-pro-fdm-3d-printer"],
    },
    PrinterSpec {
        id: "neptune_4_pro",
        brand: "Elegoo",
        name_ja: "Neptune 4 Pro",
        name_en: "Neptune 4 Pro",
        firmware: Firmware::Klipper,
        bed_mm: [225.0, 225.0, 265.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 500.0,
        max_accel: 0.0,
        has_auto_leveling: true,
        leveling_cmd: Some("BED_MESH_CALIBRATE"),
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "Klipper pre-installedと公式ページに記載。121点(11x11)の自動ベッドレベリング。300℃の高温ノズル表記。ベッド最大温度・加速・標準ノズル径は未確認。ファームのBED_MESH_CALIBRATEは一般的なKlipper名称で本機の実装は未確認。 ベッド上限は未確認の既定値(100℃)。",
        sources: &[
            "https://www.elegoo.com/en-ca/products/elegoo-neptune-4-pro-fdm-3d-printer",
            "https://www.elegoo.com/en-gb/products/elegoo-neptune-4-pro-fdm-3d-printer",
        ],
    },
    PrinterSpec {
        id: "neptune_4_max",
        brand: "Elegoo",
        name_ja: "Neptune 4 Max",
        name_en: "Neptune 4 Max",
        firmware: Firmware::Klipper,
        bed_mm: [420.0, 420.0, 480.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 500.0,
        max_accel: 0.0,
        has_auto_leveling: true,
        leveling_cmd: None,
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "大判420mm角。121点(11x11)の自動ベッドレベリング、300℃高温ノズル表記。ファーム(Klipper系)とベッド温度・加速は公式ページの取得範囲では未確認。大判のためパージ位置とホーミング順序は要確認。 ベッド上限は未確認の既定値(100℃)。 ファームと命令は未確認のため、レベリング命令は書き出しません。",
        sources: &["https://eu.elegoo.com/products/neptune-4-max-fdm-3d-printer"],
    },
    PrinterSpec {
        id: "adventurer_5m",
        brand: "FlashForge",
        name_ja: "Adventurer 5M",
        name_en: "FlashForge Adventurer 5M",
        firmware: Firmware::Klipper,
        bed_mm: [220.0, 220.0, 220.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 280.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 600.0,
        max_accel: 20000.0,
        has_auto_leveling: true,
        leveling_cmd: None,
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "max_speed_mm_sは公式の最大移動速度（travel）600mm/sで、印刷速度ではない。ファームウェア種別は公式ページに記載なし（Klipper系と推定、未確認）。自動レベリング（ADM）はファーム側で処理され、個別コマンドは未確認。オープン筐体、チャンバー加熱なし。 ファームと命令は未確認のため、レベリング命令は書き出しません。",
        sources: &["https://flashforge.com/products/adventurer-5m-3d-printer"],
    },
    PrinterSpec {
        id: "adventurer_5m_pro",
        brand: "FlashForge",
        name_ja: "Adventurer 5M Pro",
        name_en: "FlashForge Adventurer 5M Pro",
        firmware: Firmware::Klipper,
        bed_mm: [220.0, 220.0, 220.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 280.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 600.0,
        max_accel: 20000.0,
        has_auto_leveling: true,
        leveling_cmd: None,
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "max_speed_mm_sは公式の最大移動速度（travel）600mm/s。デフォルトノズルは公式ページで未記載（0.4mm想定、オプションは0.25/0.4/0.6/0.8mm）。ファームウェア種別は未記載（Klipper系と推定、未確認）。密閉筐体だが能動的なチャンバー加熱の記載はなし。 ファームと命令は未確認のため、レベリング命令は書き出しません。",
        sources: &["https://flashforge.com/products/adventurer-5m-pro"],
    },
    PrinterSpec {
        id: "creator_5",
        brand: "FlashForge",
        name_ja: "Creator 5",
        name_en: "FlashForge Creator 5",
        firmware: Firmware::Klipper,
        bed_mm: [256.0, 256.0, 256.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 320.0,
        bed_c_max: 120.0,
        max_speed_mm_s: 300.0,
        max_accel: 30000.0,
        has_auto_leveling: true,
        leveling_cmd: None,
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "4トゥールヘッド。自動キャリブレーションとマルチヘッドのオフセット自動取得あり（公式記載）。パージ量・パージ位置は公式記載なし（パージレス系の宣伝のみ）。チャンバー加熱なし（照明のみ）。ファームウェア種別は未記載（未確認）。",
        sources: &[
            "https://asia.flashforge.com/products/flashforge-creator-5",
            "https://flashforge.com/products/flashforge-creator-5-pro",
        ],
    },
    PrinterSpec {
        id: "creator_5_pro",
        brand: "FlashForge",
        name_ja: "Creator 5 Pro",
        name_en: "FlashForge Creator 5 Pro",
        firmware: Firmware::Klipper,
        bed_mm: [256.0, 256.0, 256.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 320.0,
        bed_c_max: 120.0,
        max_speed_mm_s: 300.0,
        max_accel: 30000.0,
        has_auto_leveling: true,
        leveling_cmd: None,
        purge: None,
        heated_chamber: true,
        clay: false,
        notes_ja: "4トゥールヘッド、チャンバー能動加熱（最大65度、公式記載）。デフォルトノズル0.4mm、オプション0.25/0.6/0.8mm。パージ量・手順は公式に記載なし（パージレス宣伝のみ）。ファームウェア種別は未記載（未確認）。",
        sources: &["https://flashforge.com/products/flashforge-creator-5-pro"],
    },
    PrinterSpec {
        id: "marlin_i3_220",
        brand: "Generic",
        name_ja: "汎用 Marlin i3（220x220）",
        name_en: "Generic Marlin i3 220x220",
        firmware: Firmware::Marlin,
        bed_mm: [220.0, 220.0, 250.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 250.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 100.0,
        max_accel: 0.0,
        has_auto_leveling: false,
        leveling_cmd: None,
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "参考値はCreality Ender-3（220x220x250、Creality Marlin 8bit、ノズル最大250度、ベッド最大100度、印刷速度100mm/s）から。汎用機として値を一般化しているため、個別機種では要確認。自動水平出しなし（4隅ノブ手動）のため leveling_cmd は null、加速度は未確認。パージ位置は機種依存でnull。 ファームと命令は未確認のため、レベリング命令は書き出しません。",
        sources: &["https://comparigon.com/fdm-printers/creality-ender-3"],
    },
    PrinterSpec {
        id: "voron_2_4_350",
        brand: "Voron",
        name_ja: "Voron 2.4 (350mm)",
        name_en: "Voron 2.4 350",
        firmware: Firmware::Klipper,
        bed_mm: [350.0, 350.0, 330.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 300.0,
        max_accel: 0.0,
        has_auto_leveling: true,
        leveling_cmd: Some("BED_MESH_CALIBRATE"),
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "Klipper。ビルド体積はメーカー選択肢の上限値。プローブ（Klicky/Beacon等）は後付け前提で、搭載有無で開始シーケンスが変わる。ホットエンド/ベッドの最大温度・速度・加速度はソース未確認のためnull。パージ位置はユーザー設定依存でnull。チャンバーは受動保温のみ（能動加熱なし）。 ノズル上限は未確認の既定値(300℃)。 ベッド上限は未確認の既定値(100℃)。 速度上限は未確認の既定値(300 mm/s)。 レベリングは QUAD_GANTRY_LEVEL を先に行う必要があります（マクロ側で実施）。",
        sources: &["https://all3dp.com/2/voron-trident-vs-2-4-differences/"],
    },
    PrinterSpec {
        id: "voron_2_4_300",
        brand: "Voron",
        name_ja: "Voron 2.4 (300mm)",
        name_en: "Voron 2.4 300",
        firmware: Firmware::Klipper,
        bed_mm: [300.0, 300.0, 280.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 300.0,
        max_accel: 0.0,
        has_auto_leveling: true,
        leveling_cmd: Some("BED_MESH_CALIBRATE"),
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "Klipper。ビルド体積は選択肢の値。温度・速度・加速度は未確認のためnull。プローブ前提の注記は350版と同じ。 ノズル上限は未確認の既定値(300℃)。 ベッド上限は未確認の既定値(100℃)。 速度上限は未確認の既定値(300 mm/s)。 レベリングは QUAD_GANTRY_LEVEL を先に行う必要があります（マクロ側で実施）。",
        sources: &["https://all3dp.com/2/voron-trident-vs-2-4-differences/"],
    },
    PrinterSpec {
        id: "voron_2_4_250",
        brand: "Voron",
        name_ja: "Voron 2.4 (250mm)",
        name_en: "Voron 2.4 250",
        firmware: Firmware::Klipper,
        bed_mm: [250.0, 250.0, 220.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 300.0,
        max_accel: 0.0,
        has_auto_leveling: true,
        leveling_cmd: Some("BED_MESH_CALIBRATE"),
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "Klipper。ビルド体積は選択肢の値。温度・速度・加速度は未確認のためnull。プローブ前提。 ノズル上限は未確認の既定値(300℃)。 ベッド上限は未確認の既定値(100℃)。 速度上限は未確認の既定値(300 mm/s)。 レベリングは QUAD_GANTRY_LEVEL を先に行う必要があります（マクロ側で実施）。",
        sources: &["https://all3dp.com/2/voron-trident-vs-2-4-differences/"],
    },
    PrinterSpec {
        id: "voron_trident_250",
        brand: "Voron",
        name_ja: "Voron Trident (250mm)",
        name_en: "Voron Trident 250",
        firmware: Firmware::Klipper,
        bed_mm: [250.0, 250.0, 250.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 300.0,
        max_accel: 0.0,
        has_auto_leveling: true,
        leveling_cmd: Some("BED_MESH_CALIBRATE"),
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "Klipper。Z傾き補正（Z-tilt）構成。ビルド体積は選択肢の値。温度・速度・加速度は未確認のためnull。プローブ前提。 ノズル上限は未確認の既定値(300℃)。 ベッド上限は未確認の既定値(100℃)。 速度上限は未確認の既定値(300 mm/s)。 レベリングは Z_TILT_ADJUST を先に行う必要があります（マクロ側で実施）。",
        sources: &["https://all3dp.com/2/voron-trident-vs-2-4-differences/"],
    },
    PrinterSpec {
        id: "voron_trident_300",
        brand: "Voron",
        name_ja: "Voron Trident (300mm)",
        name_en: "Voron Trident 300",
        firmware: Firmware::Klipper,
        bed_mm: [300.0, 300.0, 250.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 300.0,
        max_accel: 0.0,
        has_auto_leveling: true,
        leveling_cmd: Some("BED_MESH_CALIBRATE"),
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "Klipper。Z傾き補正構成。温度・速度・加速度は未確認のためnull。プローブ前提。 ノズル上限は未確認の既定値(300℃)。 ベッド上限は未確認の既定値(100℃)。 速度上限は未確認の既定値(300 mm/s)。 レベリングは Z_TILT_ADJUST を先に行う必要があります（マクロ側で実施）。",
        sources: &["https://all3dp.com/2/voron-trident-vs-2-4-differences/"],
    },
    PrinterSpec {
        id: "voron_trident_350",
        brand: "Voron",
        name_ja: "Voron Trident (350mm)",
        name_en: "Voron Trident 350",
        firmware: Firmware::Klipper,
        bed_mm: [350.0, 350.0, 250.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 300.0,
        max_accel: 0.0,
        has_auto_leveling: true,
        leveling_cmd: Some("BED_MESH_CALIBRATE"),
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "Klipper。Z傾き補正構成。温度・速度・加速度は未確認のためnull。プローブ前提。 ノズル上限は未確認の既定値(300℃)。 ベッド上限は未確認の既定値(100℃)。 速度上限は未確認の既定値(300 mm/s)。 レベリングは Z_TILT_ADJUST を先に行う必要があります（マクロ側で実施）。",
        sources: &["https://all3dp.com/2/voron-trident-vs-2-4-differences/"],
    },
    PrinterSpec {
        id: "voron_0_2",
        brand: "Voron",
        name_ja: "Voron 0.2",
        name_en: "Voron 0.2",
        firmware: Firmware::Klipper,
        bed_mm: [120.0, 120.0, 120.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 300.0,
        max_accel: 0.0,
        has_auto_leveling: false,
        leveling_cmd: None,
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "Klipper。ビルド体積120mm角はキット販売ページの記載値。自動レベリングは標準構成では無しと推定（未確認、プローブ追加の有無を要確認）。温度・速度・加速度は未確認のためnull。 ノズル上限は未確認の既定値(300℃)。 ベッド上限は未確認の既定値(100℃)。 速度上限は未確認の既定値(300 mm/s)。 ファームと命令は未確認のため、レベリング命令は書き出しません。",
        sources: &["https://www.anodas.lt/en/copymaster3d-voron0-v0-2-kit-120x120x120mm"],
    },
    PrinterSpec {
        id: "mk4s",
        brand: "Prusa",
        name_ja: "Original Prusa MK4S",
        name_en: "Original Prusa MK4S",
        firmware: Firmware::Prusa,
        bed_mm: [250.0, 210.0, 220.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 300.0,
        max_accel: 0.0,
        has_auto_leveling: true,
        leveling_cmd: Some("G80"),
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "レビュー記事で250x210x220、ロードセル式の自動レベリング、デフォルトノズル0.4mm（Bondtech CHT）を確認。仕様表の『300度まで』は材料表記で、ホットエンド上限は要検証。ベッド上限・最大速度は未確認。G80は要検証（Prusaファーム公式確認が必要）。 ベッド上限は未確認の既定値(100℃)。 速度上限は未確認の既定値(300 mm/s)。",
        sources: &["https://www.tomshardware.com/3d-printing/prusa-mk4s-review"],
    },
    PrinterSpec {
        id: "mk4",
        brand: "Prusa",
        name_ja: "Original Prusa MK4",
        name_en: "Original Prusa MK4",
        firmware: Firmware::Prusa,
        bed_mm: [250.0, 210.0, 220.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 300.0,
        max_accel: 0.0,
        has_auto_leveling: true,
        leveling_cmd: Some("G80"),
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "MK4S（ビルド容積は同じ250x210x220）の前世代。MK4S関連レビューでCHTノズルがMK4でも使える旨を確認。MK4単体の詳細スペックは今回未取得（要検証）。 ベッド上限は未確認の既定値(100℃)。 速度上限は未確認の既定値(300 mm/s)。",
        sources: &["https://www.tomshardware.com/3d-printing/prusa-mk4s-review"],
    },
    PrinterSpec {
        id: "mk3s_plus",
        brand: "Prusa",
        name_ja: "Original Prusa MK3S+",
        name_en: "Original Prusa MK3S+",
        firmware: Firmware::Prusa,
        bed_mm: [250.0, 210.0, 210.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 300.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 300.0,
        max_accel: 0.0,
        has_auto_leveling: true,
        leveling_cmd: Some("G80"),
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "レビュー記事でビルド250x210x210、ホットエンド300℃、ベッド『確実に100℃到達』、SuperPINDA誘導プローブによる3x3メッシュ自動レベリング、ノズル0.4mmを確認。ベッド上限は記事では『確実に100℃』止まり（公式上限は要検証）。G80は要検証。 速度上限は未確認の既定値(300 mm/s)。",
        sources: &["https://www.tomshardware.com/reviews/prusa-mk3s-plus-3d-printer-review"],
    },
    PrinterSpec {
        id: "mini_plus",
        brand: "Prusa",
        name_ja: "Original Prusa MINI+",
        name_en: "Original Prusa MINI+",
        firmware: Firmware::Prusa,
        bed_mm: [180.0, 180.0, 180.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 280.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 300.0,
        max_accel: 0.0,
        has_auto_leveling: true,
        leveling_cmd: Some("G80"),
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "公式ページで180x180x180、ノズル280℃、ベッド100℃、SuperPINDAによる自動メッシュレベリング、デフォルトノズル0.4mm、FW 5.1.0でInput Shaper/Pressure Advance対応を確認。速度・加速度は未確認。G80は要検証。 速度上限は未確認の既定値(300 mm/s)。",
        sources: &[
            "https://www.prusa3d.com/en/product/original-prusa-mini-semi-assembled-3d-printer-9/",
        ],
    },
    PrinterSpec {
        id: "xl",
        brand: "Prusa",
        name_ja: "Original Prusa XL",
        name_en: "Original Prusa XL",
        firmware: Firmware::Prusa,
        bed_mm: [360.0, 360.0, 360.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 290.0,
        bed_c_max: 100.0,
        max_speed_mm_s: 200.0,
        max_accel: 5000.0,
        has_auto_leveling: true,
        leveling_cmd: Some("G80"),
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "レビュー記事で仕様表は1ヘッドでも5ヘッドでも360x360x360の単一表記。自動レベリング、デフォルトノズル0.4mm（Nextruder）。『290度まで』は材料表記で、ノズル上限は要検証。最大速度200mm/s・加速度5000mm/s²はスライサー表示値で、Prusa公式値ではないため要検証。 ベッド上限は未確認の既定値(100℃)。",
        sources: &["https://www.tomshardware.com/3d-printing/original-prusa-xl-review"],
    },
    PrinterSpec {
        id: "core_one",
        brand: "Prusa",
        name_ja: "Original Prusa CORE One",
        name_en: "Original Prusa CORE One",
        firmware: Firmware::Prusa,
        bed_mm: [250.0, 220.0, 270.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 290.0,
        bed_c_max: 120.0,
        max_speed_mm_s: 300.0,
        max_accel: 0.0,
        has_auto_leveling: true,
        leveling_cmd: Some("G80"),
        purge: None,
        heated_chamber: false,
        clay: false,
        notes_ja: "注意: 取得した公式ページはCORE One+（Gen 2）のもので、CORE One（無印）の仕様は直接確認できず。CORE One+のページ記載: 250x220x270、ノズル290℃（HT仕様は別）、ベッド120℃、0.4mmデフォルト、ロードセル式全自動初回キャリブレーション、チャンバー最大55℃の密閉CoreXY。ノズル・ベッド値はCORE One+の値を流用。無印の密閉・チャンバー加熱の有無は要検証（heated_chamberはfalse仮置き）。G80は要検証。 速度上限は未確認の既定値(300 mm/s)。",
        sources: &["https://www.prusa3d.com/en/product/prusa-core-one/"],
    },
    PrinterSpec {
        id: "q1_pro",
        brand: "Qidi",
        name_ja: "Q1 Pro",
        name_en: "Qidi Q1 Pro",
        firmware: Firmware::Klipper,
        bed_mm: [245.0, 245.0, 240.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 350.0,
        bed_c_max: 120.0,
        max_speed_mm_s: 600.0,
        max_accel: 20000.0,
        has_auto_leveling: true,
        leveling_cmd: None,
        purge: None,
        heated_chamber: true,
        clay: false,
        notes_ja: "Klipper（64bitプロセッサ採用の記載あり）。ビルド体積は仕様表の245x245x240を採用（製品画像キャプションは245x245x245で不一致）。チャンバーは独立加熱で60度（公式記載）。自動水平出しは2センサー式でハンズフリー。ノズルはオプションで0.2/0.6/0.8mm。公式で生産終了、後継はQ2と記載。",
        sources: &["https://eu.qidi3d.com/products/q1-pro-3d-printer"],
    },
    PrinterSpec {
        id: "plus4",
        brand: "Qidi",
        name_ja: "Plus4",
        name_en: "Qidi Plus4",
        firmware: Firmware::Klipper,
        bed_mm: [305.0, 305.0, 280.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 370.0,
        bed_c_max: 120.0,
        max_speed_mm_s: 600.0,
        max_accel: 20000.0,
        has_auto_leveling: true,
        leveling_cmd: None,
        purge: None,
        heated_chamber: true,
        clay: false,
        notes_ja: "Klipper（Fluidd付き）。チャンバーは400W加熱＋循環ファンで最大65度。自動水平出しは誘導センサーとヘッド内圧電センサー併用、9x9（81点）メッシュ、Z位置の自動設定。ノズル既定値・選択肢は公式未記載（0.4想定、要確認）。販売店の設定案内では、セットアップウィザードが途中で止まり、自動水平出しと入力シェイパー校正を手動で実行する必要があるとの記載あり。パージ位置は未確認のためnull。 ファームと命令は未確認のため、レベリング命令は書き出しません。",
        sources: &["https://qidi3d.com/blogs/news/qidi-plus4-3d-printer-review"],
    },
    PrinterSpec {
        id: "x_max_3",
        brand: "Qidi",
        name_ja: "X-Max 3",
        name_en: "Qidi X-Max 3",
        firmware: Firmware::Klipper,
        bed_mm: [325.0, 325.0, 315.0],
        origin: Origin::Corner,
        nozzle_mm_default: 0.4,
        nozzle_c_max: 350.0,
        bed_c_max: 120.0,
        max_speed_mm_s: 600.0,
        max_accel: 20000.0,
        has_auto_leveling: true,
        leveling_cmd: None,
        purge: None,
        heated_chamber: true,
        clay: false,
        notes_ja: "Klipper。チャンバー独立加熱で65度（公式記載）。ノズルは0.4mm標準、0.2/0.6/0.8mmオプション。自動水平出しはAutomatic Levelingと記載（方式の詳細は未確認）。公式で生産終了、後継はMax4と記載。",
        sources: &["https://us.qidi3d.com/products/qidi-x-max-3"],
    },
];

/// Entry by table index (the number stored in older graphs).
pub fn by_index(index: i64) -> Option<&'static PrinterSpec> {
    usize::try_from(index).ok().and_then(|i| PRINTERS.get(i))
}

/// Entry by id.
pub fn by_id(id: &str) -> Option<&'static PrinterSpec> {
    PRINTERS.iter().find(|p| p.id == id)
}

/// Table index of an id.
pub fn index_of(id: &str) -> Option<usize> {
    PRINTERS.iter().position(|p| p.id == id)
}

/// Id for a preset name written by the old enum (`Preset::BambuA1MiniCorner` and so on).
/// Kept so that code and data written with the old names still resolve.
pub fn id_for_legacy_name(name: &str) -> Option<&'static str> {
    Some(match name {
        "BambuA1MiniCorner" => "bambu_a1_mini",
        "BambuA1MiniCenter" => "bambu_a1_mini_center",
        "FlashForgeCreator5" => "flashforge_creator5",
        "TronxyMoore1Clay" => "tronxy_moore1_clay",
        "GenericMarlin" => "generic_marlin",
        _ => return None,
    })
}

fn printer_search_text(text: &str) -> String {
    // Japanese input can leave Latin letters, digits, or punctuation in
    // full-width form. Fold just that ASCII block, leaving kana and kanji
    // unchanged, then apply the existing Unicode case conversion.
    if !text.chars().any(|ch| matches!(ch, '\u{ff01}'..='\u{ff5e}')) {
        return text.to_lowercase();
    }
    text.chars()
        .map(|ch| match ch {
            '\u{ff01}'..='\u{ff5e}' => char::from((ch as u32 - 0xfee0) as u8),
            _ => ch,
        })
        .collect::<String>()
        .to_lowercase()
}

/// Indices of entries whose brand, model or id contains every word of `query`
/// after case and full-width ASCII folding. An empty query returns all entries.
pub fn search(query: &str) -> Vec<usize> {
    let words: Vec<String> = query.split_whitespace().map(printer_search_text).collect();
    PRINTERS
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            let hay =
                printer_search_text(&format!("{} {} {} {}", p.brand, p.name_ja, p.name_en, p.id));
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .map(|(i, _)| i)
        .collect()
}

/// Distinct brands in table order.
pub fn brands() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for p in PRINTERS {
        if !out.contains(&p.brand) {
            out.push(p.brand);
        }
    }
    out
}

/// True when `text` is a short upper-case command word such as `G29` or `BED_MESH_CALIBRATE`.
/// Used to vet any command text before it is written to G-code.
pub fn is_safe_command(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 40
        && text.bytes().all(|b| {
            b.is_ascii_uppercase()
                || b.is_ascii_digit()
                || b == b' '
                || b == b'_'
                || b == b'.'
                || b == b'='
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_indices_and_names_are_stable() {
        let names = [
            "BambuA1MiniCorner",
            "BambuA1MiniCenter",
            "FlashForgeCreator5",
            "TronxyMoore1Clay",
            "GenericMarlin",
        ];
        for (i, name) in names.iter().enumerate() {
            let id = id_for_legacy_name(name).unwrap_or("missing");
            assert_eq!(index_of(id), Some(i), "{name}");
        }
        assert!(PRINTERS.len() >= LEGACY_COUNT);
    }

    #[test]
    fn ids_are_unique_and_snake_case() {
        for (i, p) in PRINTERS.iter().enumerate() {
            assert!(is_snake_case(p.id), "{}", p.id);
            assert_eq!(index_of(p.id), Some(i), "duplicate id {}", p.id);
        }
    }

    fn is_snake_case(s: &str) -> bool {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    }

    #[test]
    fn search_matches_every_word() {
        let hits = search("bambu a1");
        assert!(!hits.is_empty());
        assert!(index_of("a1").is_some_and(|i| hits.contains(&i)));
        assert!(hits.iter().all(|&i| {
            let p = &PRINTERS[i];
            format!("{} {} {} {}", p.brand, p.name_ja, p.name_en, p.id)
                .to_lowercase()
                .contains("bambu")
                && format!("{} {} {} {}", p.brand, p.name_ja, p.name_en, p.id)
                    .to_lowercase()
                    .contains("a1")
        }));
        assert_eq!(search("").len(), PRINTERS.len());
        assert!(search("no such printer xyz").is_empty());
    }

    #[test]
    fn printer_search_folds_fullwidth_ascii_without_changing_match_order() {
        let creator = index_of("creator_5").unwrap();
        let ascii = search("flashforge creator 5");
        assert!(ascii.contains(&creator));
        assert_eq!(
            search("ＦｌａｓｈＦｏｒｇｅ　Ｃｒｅａｔｏｒ　５"),
            ascii,
            "Japanese full-width query hid the selectable Creator 5"
        );
        assert_eq!(search("Ｃｒｅａｔｏｒ　５ pRo"), search("creator 5 pro"));
        assert_eq!(search("（原点は角）"), search("(原点は角)"));
        assert!(!search("（原点は角）").is_empty());
        assert_eq!(search("　"), (0..PRINTERS.len()).collect::<Vec<_>>());
        assert!(search("存在しないプリンター９９９").is_empty());
    }

    #[test]
    fn every_entry_has_valid_values() {
        for p in PRINTERS {
            assert!(
                p.bed_mm.iter().all(|v| (20.0..=1000.0).contains(v)),
                "{}",
                p.id
            );
            assert!(
                p.nozzle_mm_default > 0.0 && p.nozzle_mm_default <= 2.0,
                "{}",
                p.id
            );
            assert!(p.nozzle_c_max <= 400.0 && p.bed_c_max <= 150.0, "{}", p.id);
            assert!(p.max_speed_mm_s > 0.0, "{}", p.id);
            if let Some(cmd) = p.leveling_cmd {
                assert!(is_safe_command(cmd), "{}: {cmd}", p.id);
                let gcode = cmd.starts_with('G') && cmd[1..].chars().all(|c| c.is_ascii_digit());
                assert!(
                    gcode == (p.firmware != Firmware::Klipper),
                    "{}: {cmd} does not match its firmware",
                    p.id
                );
            }
            if let Some(purge) = p.purge {
                assert!(purge.x >= 0.0 && purge.x <= p.bed_mm[0], "{}", p.id);
                assert!(purge.y >= 0.0 && purge.y <= p.bed_mm[1], "{}", p.id);
            }
            assert!(
                p.sources.iter().all(|u| u.starts_with("https://")),
                "{}",
                p.id
            );
        }
    }

    #[test]
    fn dialog_presets_resolve_to_their_entries() {
        for id in [
            "bambu_a1_mini",
            "a1",
            "flashforge_creator5",
            GENERIC_MARLIN_ID,
        ] {
            assert!(by_id(id).is_some(), "missing {id}");
        }
    }

    #[test]
    fn safe_command_rejects_control_and_long_text() {
        assert!(is_safe_command("BED_MESH_CALIBRATE"));
        assert!(is_safe_command("G29"));
        assert!(!is_safe_command("G29\nM502"));
        assert!(!is_safe_command("G29;x"));
        assert!(!is_safe_command(""));
    }
}
