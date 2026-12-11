use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Playbook {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub description: String,
    pub category: String,
    /// Concise, plain-English methodology for this kind of task.
    pub instructions: String,
    /// Reusable checklist items or criteria.
    pub checklist: Vec<String>,
    /// Whether missions using this playbook default to an independent review pass.
    pub fresh_review: bool,
    /// Optional desired final summary format.
    pub output_notes: String,
}
