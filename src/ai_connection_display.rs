//! Read-only Japanese labels for the AI connection settings integration.
//!
//! A local MCP transport is not evidence of local inference or of an offline
//! external client. Never classify a model provider from a command, path,
//! URL, client name or the success of a transport probe.

/// Evidence from the existing adapter's explicit settings preview.
/// No variant asserts a live connection or an effective client configuration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsEvidence {
    /// The adapter is not integrated into this build.
    Unavailable,
    /// No current preview (including after an edit or an apply).
    NotInspected,
    /// Successful existing register preview, with its Plan::changed value.
    RegisterPreview { changed: bool },
    /// Successful existing remove preview, with its Plan::changed value.
    RemovePreview { changed: bool },
    /// The selected file, scope or entry could not be resolved safely.
    Unresolved,
}

/// Only fixed display strings: no credential, path, command or project data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DestinationNotice {
    pub mcp: &'static str,
    pub model: &'static str,
    pub caution: &'static str,
}

pub const MODEL_UNKNOWN: &str = "AIモデルの接続先：判定不可（外部クライアント側のモデル設定を確認）";
pub const CAUTION: &str = "ローカルMCPでも、AIクライアントが作品情報を外部サービスへ送信する可能性があります。モデル設定・権限・送信条件を確認してください。この表示は接続状況や実際の送信の有無を確認するものではありません。";

/// Translate the existing preview result without performing any I/O.
pub const fn destination_notice(evidence: SettingsEvidence) -> DestinationNotice {
    let mcp = match evidence {
        SettingsEvidence::Unavailable => "NODESとの接続設定：このビルドでは利用不可",
        SettingsEvidence::NotInspected => "NODESとの接続設定：未確認",
        SettingsEvidence::RegisterPreview { changed: true } => {
            "NODESとの接続設定：ローカルMCP（登録予定・未適用）"
        }
        SettingsEvidence::RegisterPreview { changed: false } => {
            "NODESとの接続設定：ローカルMCP（確認時の選択ファイルに同一設定あり）"
        }
        SettingsEvidence::RemovePreview { changed: true } => {
            "NODESとの接続設定：ローカルMCP（確認時の選択ファイルから解除予定）"
        }
        SettingsEvidence::RemovePreview { changed: false } => {
            "NODESとの接続設定：確認時の選択ファイルに登録なし（他の設定範囲は未確認）"
        }
        SettingsEvidence::Unresolved => "NODESとの接続設定：判定不可（設定を確認）",
    };
    DestinationNotice {
        mcp,
        model: MODEL_UNKNOWN,
        caution: CAUTION,
    }
}

/// Render only these labels; the caller owns preview, invalidation and apply.
pub fn show_destination_notice(ui: &mut eframe::egui::Ui, evidence: SettingsEvidence) {
    let notice = destination_notice(evidence);
    ui.label(notice.mcp);
    ui.label(notice.model);
    ui.label(notice.caution);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_display_fixture() {
        let cases = [
            (
                SettingsEvidence::Unavailable,
                "NODESとの接続設定：このビルドでは利用不可",
            ),
            (
                SettingsEvidence::NotInspected,
                "NODESとの接続設定：未確認",
            ),
            (
                SettingsEvidence::RegisterPreview { changed: true },
                "NODESとの接続設定：ローカルMCP（登録予定・未適用）",
            ),
            (
                SettingsEvidence::RegisterPreview { changed: false },
                "NODESとの接続設定：ローカルMCP（確認時の選択ファイルに同一設定あり）",
            ),
            (
                SettingsEvidence::RemovePreview { changed: true },
                "NODESとの接続設定：ローカルMCP（確認時の選択ファイルから解除予定）",
            ),
            (
                SettingsEvidence::RemovePreview { changed: false },
                "NODESとの接続設定：確認時の選択ファイルに登録なし（他の設定範囲は未確認）",
            ),
            (
                SettingsEvidence::Unresolved,
                "NODESとの接続設定：判定不可（設定を確認）",
            ),
        ];
        for (evidence, expected) in cases {
            let notice = destination_notice(evidence);
            assert_eq!(notice.mcp, expected);
            assert_eq!(
                notice.model,
                "AIモデルの接続先：判定不可（外部クライアント側のモデル設定を確認）"
            );
            assert_eq!(
                notice.caution,
                "ローカルMCPでも、AIクライアントが作品情報を外部サービスへ送信する可能性があります。モデル設定・権限・送信条件を確認してください。この表示は接続状況や実際の送信の有無を確認するものではありません。"
            );
        }
    }

    #[test]
    fn editing_or_applying_does_not_keep_the_previous_preview_label() {
        let before = destination_notice(SettingsEvidence::RegisterPreview { changed: false });
        let invalidated = destination_notice(SettingsEvidence::NotInspected);
        let failed = destination_notice(SettingsEvidence::Unresolved);
        assert_ne!(before.mcp, invalidated.mcp);
        assert_ne!(before.mcp, failed.mcp);
        assert_eq!(before.model, invalidated.model);
        assert_eq!(before.caution, failed.caution);
    }
}
