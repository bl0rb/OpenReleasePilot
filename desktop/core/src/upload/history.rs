//! What each run of a profile did; kept per profile by `store`.

use crate::upload::model::Target;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum RunOutcome {
    Ok,
    Cancelled,
    Error,
}

/// The check after an upload.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckResult {
    pub sftp_checked: usize,
    pub sftp_problems: Vec<String>,
    /// Only with a public URL.
    pub http: Option<crate::verify::Report>,
    pub cancelled: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub run_id: String,
    pub started_at: u64,
    pub finished_at: u64,
    pub target: Target,
    pub outcome: RunOutcome,
    pub uploaded: usize,
    pub deleted: usize,
    pub unchanged: usize,
    pub bytes: u64,
    pub error: Option<String>,
    pub check: Option<CheckResult>,
    /// The whole target folder was replaced.
    #[serde(default)]
    pub replaced: bool,
}
