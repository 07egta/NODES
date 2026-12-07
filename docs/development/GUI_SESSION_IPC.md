# GUI セッション IPC (#1032)

基準 main: `b6adb9e7688104acc1971ac87c617ca8b9fc0699`。
#809 は読み取り専用 MCP、#943 は隔離グラフの MCP、#945 は計画・承認層。これらの transport / policy は変更しない。GUI 内の実作品を明示的に選択し、OS ローカルの接続と revision で操作対象を固定する。

作業範囲: GUI 接続 UI、セッション境界、IPC フレーミング・認証、既存 Graph API の呼び出し、同時編集の CAS、回帰テスト。履歴・保存形式・MCP 本体は変更しない。

ローカル環境には Rust toolchain がなく、直接 clone も DNS 不通。対象 SHA の CI と実機検証までは未完成とする。
