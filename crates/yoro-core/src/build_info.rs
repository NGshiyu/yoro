use serde::{Deserialize, Serialize};

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildInfo {
    pub version: String,
    pub build_id: String,
    pub built_at: String,
    pub source_sha256: String,
    pub git_revision: String,
}

pub fn current() -> BuildInfo {
    serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/build-info.json")))
        .expect("valid embedded build identity")
}
