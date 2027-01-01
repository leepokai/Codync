//! Values exchanged between an isolated script and its executor.
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub struct WorkerRequest {
    pub total: Option<i64>,
    pub script: String,
    pub payload: String,
    pub calls: Vec<WorkerCall>,
}

#[derive(Serialize, Deserialize)]
pub struct WorkerCall {
    pub tokens: i64,
    pub index: i64,
    pub status: String,
    pub output: Option<String>,
    pub error: Option<String>,
    pub schema: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
pub struct WorkerFresh {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<crate::request::Request>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub optional: bool,
    pub index: i64,
    pub kind: String,
    pub bot: String,
    pub prompt: String,
    pub label: String,
    pub phase: String,
    pub schema: Option<String>,
    pub target: String,
    pub text: String,
    pub fail: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct WorkerNote {
    pub kind: String,
    pub text: String,
}

#[derive(Default, Serialize, Deserialize)]
pub struct WorkerReply {
    pub cancelled: Vec<i64>,
    pub pending: bool,
    pub fresh: Vec<WorkerFresh>,
    pub notes: Vec<WorkerNote>,
    pub fatal: Option<String>,
    pub phase: Option<String>,
    pub output: Option<String>,
    pub error: Option<String>,
}
