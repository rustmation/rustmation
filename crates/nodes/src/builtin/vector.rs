use std::collections::BTreeMap;

use async_trait::async_trait;
use rustmation_ai::{DocumentVectors, VectorInput};
use serde::Deserialize;
use serde_json::{Value, json};

use super::descriptor;
use super::document_chunks::{
    ChunkMetadata, MAX_BATCH_CHUNKS, MAX_CHUNKS_PER_DOCUMENT, Source, chunk_id,
};
use crate::{
    Node, NodeContext, NodeDescriptor, NodeError, NodeResult,
    util::{config, schema},
};

pub struct VectorStore;

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Config {
    collection: String,
    operation: Operation,
    limit: Option<u32>,
    filter: Value,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Operation {
    Upsert,
    #[serde(rename = "replaceDocuments")]
    ReplaceDocuments,
    #[default]
    Search,
}

#[async_trait]
impl Node for VectorStore {
    fn descriptor(&self) -> NodeDescriptor {
        descriptor(
            "ai.vectorStore",
            "Vector Store",
            "AI",
            "Upsert embeddings, replace document chunks, or search by similarity in PostgreSQL.",
            "database-search",
            schema::form(vec![
                schema::field("collection", "Collection", "string"),
                schema::select(
                    "operation",
                    "Operation",
                    &[
                        ("search", "Search"),
                        ("upsert", "Upsert"),
                        ("replaceDocuments", "Replace documents"),
                    ],
                    "search",
                ),
                schema::show_if(
                    schema::field("limit", "Result count", "number"),
                    "operation",
                    &["search"],
                ),
                schema::show_if(
                    schema::field("filter", "Metadata filter (JSON object)", "code"),
                    "operation",
                    &["search"],
                ),
            ]),
        )
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg: Config = config(ctx.config)?;
        let collection = cfg.collection.trim();
        if collection.is_empty() || collection.len() > 200 {
            return Err(NodeError::Config(
                "provide a collection name up to 200 bytes".into(),
            ));
        }
        let runtime = ctx
            .ai
            .ok_or_else(|| NodeError::Execution("vector storage is unavailable".into()))?;
        let items = ctx.take_main();
        if items.len() > MAX_BATCH_CHUNKS {
            return Err(NodeError::Execution(
                "vector nodes process at most 500 items per execution".into(),
            ));
        }
        match cfg.operation {
            Operation::Upsert => {
                let vectors = items
                    .iter()
                    .enumerate()
                    .map(|(index, item)| vector(item, index))
                    .collect::<Result<Vec<_>, _>>()?;
                runtime
                    .upsert_vectors(collection, vectors)
                    .await
                    .map_err(NodeError::Execution)?;
                Ok(NodeResult::main(items))
            }
            Operation::ReplaceDocuments => {
                let documents = document_vectors(&items)?;
                runtime
                    .replace_documents(collection, documents)
                    .await
                    .map_err(NodeError::Execution)?;
                Ok(NodeResult::main(items))
            }
            Operation::Search => {
                let filter = match cfg.filter {
                    Value::Null => json!({}),
                    Value::String(text) if text.trim().is_empty() => json!({}),
                    Value::String(text) => serde_json::from_str(&text)
                        .map_err(|_| NodeError::Config("metadata filter must be JSON".into()))?,
                    value => value,
                };
                if !filter.is_object() {
                    return Err(NodeError::Config(
                        "metadata filter must be a JSON object".into(),
                    ));
                }
                let mut output = Vec::new();
                for (index, item) in items.iter().enumerate() {
                    let query = embedding(item, index)?;
                    let matches = runtime
                        .find_vectors(
                            collection,
                            &query,
                            &filter,
                            cfg.limit.unwrap_or(5).clamp(1, 50),
                        )
                        .await
                        .map_err(NodeError::Execution)?;
                    output.push(json!({"matches": matches}));
                }
                Ok(NodeResult::main(output))
            }
        }
    }
}

fn vector(item: &Value, index: usize) -> Result<VectorInput, NodeError> {
    let id = item["id"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 200)
        .ok_or_else(|| NodeError::item(index, "set a string id of up to 200 bytes"))?;
    let metadata = item.get("metadata").cloned().unwrap_or_else(|| json!({}));
    if !metadata.is_object() {
        return Err(NodeError::item(index, "metadata must be an object"));
    }
    Ok(VectorInput {
        id: id.into(),
        embedding: embedding(item, index)?,
        metadata,
    })
}

struct DocumentBatch {
    source: Source,
    expected: usize,
    chunks: BTreeMap<usize, VectorInput>,
}

fn document_vectors(items: &[Value]) -> Result<Vec<DocumentVectors>, NodeError> {
    let mut groups = BTreeMap::new();
    for (index, item) in items.iter().enumerate() {
        let chunk = vector(item, index)?;
        let metadata: ChunkMetadata =
            serde_json::from_value(chunk.metadata.clone()).map_err(|_| {
                NodeError::item(index, "replace documents requires Document Chunks metadata")
            })?;
        metadata
            .source
            .validate()
            .map_err(|error| NodeError::item(index, error))?;
        if !(1..=MAX_CHUNKS_PER_DOCUMENT).contains(&metadata.chunk_count)
            || metadata.ordinal >= metadata.chunk_count
            || metadata.excerpt.chars().count() > 240
            || chunk.id != chunk_id(&metadata.source.source_id, metadata.ordinal)
        {
            return Err(NodeError::item(
                index,
                "invalid document chunk ID, ordinal, count, or excerpt",
            ));
        }
        let group = groups
            .entry(metadata.source.source_id.clone())
            .or_insert_with(|| DocumentBatch {
                source: metadata.source.clone(),
                expected: metadata.chunk_count,
                chunks: BTreeMap::new(),
            });
        if group.source != metadata.source || group.expected != metadata.chunk_count {
            return Err(NodeError::item(
                index,
                "inconsistent metadata for the same document",
            ));
        }
        if group.chunks.insert(metadata.ordinal, chunk).is_some() {
            return Err(NodeError::item(index, "duplicate chunk ordinal"));
        }
    }
    groups
        .into_iter()
        .map(|(source_id, group)| {
            if group.chunks.len() != group.expected {
                return Err(NodeError::Execution(
                    "replace documents requires every chunk of each document; batch documents before chunking".into(),
                ));
            }
            Ok(DocumentVectors { source_id, chunks: group.chunks.into_values().collect() })
        })
        .collect()
}

fn embedding(item: &Value, index: usize) -> Result<Vec<f32>, NodeError> {
    let vector: Vec<f32> = serde_json::from_value(item["embedding"].clone())
        .map_err(|_| NodeError::item(index, "embedding must be a numeric array"))?;
    if vector.is_empty()
        || vector.len() > 4096
        || vector.iter().any(|value| !value.is_finite())
        || vector.iter().all(|value| *value == 0.0)
    {
        return Err(NodeError::item(
            index,
            "embedding must have 1–4096 finite entries and a nonzero norm",
        ));
    }
    Ok(vector)
}
