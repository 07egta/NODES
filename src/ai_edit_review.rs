//! Trusted-host review surface for one prepared AI edit.
//!
//! Deliberately delegates preparation, approval identity, revision checks,
//! publication and history to ai_session. Never expose finish as an AI tool.

use crate::ai_session::{Commit, Error, Grant, NodeSummary, Prepared, Session};
use crate::model::NodeId;
use eframe::egui;
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    NodeAdded,
    NodeRemoved,
    Wire,
    Parameter,
    Other,
}

impl Category {
    fn label(self) -> &'static str {
        match self {
            Self::NodeAdded => "ノード追加",
            Self::NodeRemoved => "ノード削除",
            Self::Wire => "接続変更",
            Self::Parameter => "パラメータ変更",
            Self::Other => "その他の変更",
        }
    }
}

/// A missing value means absent, not zero or JSON null. Node IDs remain u64.
#[derive(Debug, PartialEq)]
pub struct ReviewRow {
    pub category: Category,
    pub node_id: Option<NodeId>,
    pub field: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
}

fn lifecycle_row(
    category: Category,
    node: NodeId,
    field: String,
    value: Value,
    added: bool,
) -> ReviewRow {
    let (before, after) = if added {
        (None, Some(value))
    } else {
        (Some(value), None)
    };
    ReviewRow {
        category,
        node_id: Some(node),
        field,
        before,
        after,
    }
}

// The native report represents node lifetime by kind only. Expand the
// already-reviewed summaries, including edges whose target itself disappears.
fn append_details(rows: &mut Vec<ReviewRow>, node: &NodeSummary, added: bool) {
    for (field, value) in [
        ("position", json!(node.position)),
        ("fixed", json!(node.fixed)),
        ("disabled", json!(node.disabled)),
    ] {
        rows.push(lifecycle_row(
            Category::Other,
            node.id,
            field.into(),
            value,
            added,
        ));
    }
    for (key, value) in &node.params {
        rows.push(lifecycle_row(
            Category::Parameter,
            node.id,
            format!("params.{key}"),
            json!(value),
            added,
        ));
    }
    for (key, source) in &node.inputs {
        rows.push(lifecycle_row(
            Category::Wire,
            node.id,
            format!("inputs.{key}"),
            json!(source),
            added,
        ));
    }
}

fn rows_for(plan: &Prepared) -> Vec<ReviewRow> {
    let mut rows = Vec::new();
    for change in &plan.report().changes {
        let category = match (change.field.as_str(), change.operation) {
            ("node", "add") => Category::NodeAdded,
            ("node", "remove") => Category::NodeRemoved,
            (field, _) if field.starts_with("inputs.") => Category::Wire,
            (field, _) if field.starts_with("params.") => Category::Parameter,
            _ => Category::Other,
        };
        let mut row = ReviewRow {
            category,
            node_id: change.node_id,
            field: change.field.clone(),
            before: change.before.clone(),
            after: change.after.clone(),
        };
        if change.field == "groups"
            && let Some(review) = plan.group_review()
        {
            row.before = Some(json!(review.before));
            row.after = Some(json!(review.after));
        }
        rows.push(row);
    }
    for node in plan.added_nodes() {
        append_details(&mut rows, node, true);
    }
    for node in plan.removed_nodes() {
        append_details(&mut rows, node, false);
    }
    rows.sort_by(|a, b| (a.category, a.node_id, &a.field).cmp(&(b.category, b.node_id, &b.field)));
    rows
}

fn display(value: Option<&Value>) -> String {
    value.map_or_else(|| "なし".into(), Value::to_string)
}

fn node_list(ids: &[NodeId]) -> String {
    ids.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Only a trusted host's explicit user action may select Apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Apply,
    Reject,
}

/// The private Prepared and displayed rows have the same lifetime. No exposed
/// mutable candidate, deserialized approval or automatic commit on close/drop.
#[must_use]
pub struct Review {
    plan: Prepared,
    rows: Vec<ReviewRow>,
}

impl Review {
    pub fn prepare(
        session: &mut Session,
        grant: &Grant,
        revision: u64,
        request: &[u8],
        cancel: &(dyn Fn() -> bool + Sync),
    ) -> Result<Self, Error> {
        let plan = session.preview(grant, revision, request, cancel)?;
        let rows = rows_for(&plan);
        Ok(Self { plan, rows })
    }

    pub fn revision(&self) -> u64 {
        self.plan.revision()
    }

    pub fn rows(&self) -> &[ReviewRow] {
        &self.rows
    }

    pub fn affected_before(&self) -> &[NodeId] {
        &self.plan.report().affected_before
    }

    pub fn affected_after(&self) -> &[NodeId] {
        &self.plan.report().affected_after
    }

    /// Presentation only. Host must supply the current document revision and
    /// retain the same Session/Grant. The native boundary rechecks on finish.
    pub fn show(&self, ui: &mut egui::Ui, current_revision: u64) -> Option<Decision> {
        ui.heading("AI 編集の確認");
        ui.label(format!(
            "対象 revision: {} / 現在: {current_revision}",
            self.revision()
        ));
        let stale = self.revision() != current_revision;
        if stale {
            ui.label("編集中に作品が変更されました。再プレビューしてください。");
        }
        if self.plan.requires_approval() {
            ui.label("削除・既存接続の変更が含まれています。");
        }
        if self.rows.is_empty() {
            ui.label("表示対象の差分はありません。");
        }
        egui::ScrollArea::vertical()
            .max_height(360.0)
            .show(ui, |ui| {
                for category in [
                    Category::NodeAdded,
                    Category::NodeRemoved,
                    Category::Wire,
                    Category::Parameter,
                    Category::Other,
                ] {
                    if self.rows.iter().any(|row| row.category == category) {
                        ui.strong(category.label());
                        for row in self.rows.iter().filter(|row| row.category == category) {
                            let target = row
                                .node_id
                                .map_or_else(|| "グラフ".into(), |id| format!("#{id}"));
                            ui.label(format!(
                                "{target} {}: {} → {}",
                                row.field,
                                display(row.before.as_ref()),
                                display(row.after.as_ref())
                            ));
                        }
                    }
                }
                ui.label(format!(
                    "影響範囲（変更前）: {}",
                    node_list(self.affected_before())
                ));
                ui.label(format!(
                    "影響範囲（変更後）: {}",
                    node_list(self.affected_after())
                ));
            });
        ui.horizontal(|ui| {
            let reject = ui.button("適用しない").clicked();
            let apply = ui
                .add_enabled(!stale, egui::Button::new("承認して適用"))
                .clicked();
            if reject {
                Some(Decision::Reject)
            } else if apply {
                Some(Decision::Apply)
            } else {
                None
            }
        })
        .inner
    }

    /// All edits through this review require explicit approval, even when the
    /// underlying host authority permits ordinary edits without confirmation.
    /// Closing the UI without a decision must drop the Review, not call Apply.
    pub fn finish(
        self,
        session: &mut Session,
        grant: &Grant,
        decision: Decision,
        cancel: &dyn Fn() -> bool,
    ) -> Result<Option<Commit>, Error> {
        match decision {
            Decision::Reject => {
                session.discard(grant, self.plan)?;
                Ok(None)
            }
            Decision::Apply => {
                let approval = session.approve(grant, &self.plan)?;
                session
                    .commit(grant, self.plan, Some(approval), cancel)
                    .map(Some)
            }
        }
    }
}
