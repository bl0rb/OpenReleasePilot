//! What is known to be on the server, per target: path, size and SHA-256. Only files the app
//! uploaded itself (`adopted == false`) may be deleted; everything else on the server is never
//! touched, except by `replace`, which the user confirms separately.

use crate::upload::model::Target;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub sha256: String,
    pub size: u64,
    /// Found identical on the server while comparing, never uploaded by this app: never delete.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adopted: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Manifest {
    /// `None` in files of OpenSitePilot.
    pub target: Option<Target>,
    /// Paths relative to the target folder, always with `/`.
    pub files: BTreeMap<String, FileEntry>,
    /// Unix seconds.
    pub uploaded_at: Option<u64>,
    /// Temporary files that may still be on the server.
    pub pending_temp: Vec<String>,
    /// Temporary files that hold the only copy of a replaced file: temporary path to target path.
    /// Removed only after the target path was uploaded again.
    pub kept_temp: BTreeMap<String, String>,
}
