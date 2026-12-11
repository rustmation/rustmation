use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Message, Tool, Usage};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Step {
    pub message: Message,
    pub created_at: chrono::DateTime<chrono::Utc>,
    #[serde(default)]
    pub usage: Option<Usage>,
}

pub enum FlowToolResult {
    Waiting,
    Output(Vec<Value>),
}

#[derive(Debug)]
pub struct VectorInput {
    pub id: String,
    pub embedding: Vec<f32>,
    pub metadata: Value,
}

#[derive(Debug)]
pub struct DocumentVectors {
    pub source_id: String,
    pub chunks: Vec<VectorInput>,
}

#[derive(Debug, Serialize)]
pub struct VectorMatch {
    pub id: String,
    pub metadata: Value,
    pub distance: f64,
    pub rank: usize,
}

/// Scope for a single node attempt, supplied by the worker.
#[async_trait::async_trait]
pub trait Runtime: Send + Sync {
    async fn steps(&self, item: usize) -> Result<Vec<Step>, String>;
    async fn append_step(&self, item: usize, ordinal: usize, step: &Step) -> Result<(), String>;
    async fn within_budget(&self) -> Result<bool, String>;
    async fn memory(&self, session: &str) -> Result<Vec<Message>, String>;
    async fn remember(
        &self,
        session: &str,
        item: usize,
        messages: &[Message],
    ) -> Result<(), String>;
    async fn flow_tool(&self, flow: &str, name: &str) -> Result<Tool, String>;
    async fn call_flow(
        &self,
        flow: &str,
        item: usize,
        ordinal: usize,
        input: Value,
        deadline: chrono::DateTime<chrono::Utc>,
    ) -> Result<FlowToolResult, String>;
    async fn upsert_vectors(
        &self,
        collection: &str,
        vectors: Vec<VectorInput>,
    ) -> Result<(), String>;
    async fn replace_documents(
        &self,
        collection: &str,
        documents: Vec<DocumentVectors>,
    ) -> Result<(), String>;
    async fn find_vectors(
        &self,
        collection: &str,
        embedding: &[f32],
        filter: &Value,
        limit: u32,
    ) -> Result<Vec<VectorMatch>, String>;
}
