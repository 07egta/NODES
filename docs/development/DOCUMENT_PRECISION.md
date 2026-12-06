# Document precision / 設計単位・精度

基準 main: `3fcf10c7d256823d7da57dfde5fd212e77a98422`。関連 #259、#261。`src/parameters/document_precision.rs` と `src/parameters.rs` のモジュール宣言に限定して、mm/rad を内部単位に保つ文書設定・単位変換・検証を追加する。既存 Project/Graph、保存形式、個別カーネル、ファイルパーサーは変更しない。

既存 #100/#181 の名前付きパラメータを再利用し、#603/#780 のファイル形式固有の修正とは独立する。#919 の永続化作業と衝突させない。ローカル Rust ツールチェーンなし、CI 未検証。
