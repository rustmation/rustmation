use std::collections::BTreeSet;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tiktoken_rs::{CoreBPE, cl100k_base_singleton};

use super::descriptor;
use crate::util::{config, schema};
use crate::{MAIN, Node, NodeContext, NodeDescriptor, NodeError, NodeResult};

pub struct DocumentChunks;

const MAX_DOCUMENT_BYTES: usize = 256 * 1024;
const MAX_BATCH_BYTES: usize = 2 * 1024 * 1024;
const MAX_OUTPUT_BYTES: usize = 8 * 1024 * 1024;
pub(super) const MAX_CHUNKS_PER_DOCUMENT: usize = 128;
pub(super) const MAX_BATCH_CHUNKS: usize = 500;

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Config {
    chunk_tokens: usize,
    overlap_tokens: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            chunk_tokens: 512,
            overlap_tokens: 64,
        }
    }
}

fn settings(value: &Value) -> Result<Config, NodeError> {
    let cfg: Config = config(value)?;
    if !(16..=2048).contains(&cfg.chunk_tokens) || cfg.overlap_tokens > cfg.chunk_tokens / 2 {
        return Err(NodeError::Config(
            "set a chunk size of 16–2,048 tokens and overlap of at most half the chunk size".into(),
        ));
    }
    Ok(cfg)
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Source {
    pub source_id: String,
    source_uri: String,
    title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    properties: Option<Value>,
}

impl Source {
    pub(super) fn validate(&self) -> Result<(), &'static str> {
        if self.source_id.trim().is_empty()
            || self.source_id.len() > 200
            || self.source_id.chars().any(char::is_control)
        {
            return Err("sourceId must be 1–200 bytes without control characters");
        }
        let valid_uri = url::Url::parse(&self.source_uri)
            .is_ok_and(|uri| uri.username().is_empty() && uri.password().is_none());
        if self.source_uri.len() > 2048
            || self.source_uri.chars().any(char::is_control)
            || !valid_uri
        {
            return Err("sourceUri must be an absolute URI of at most 2 KiB without credentials");
        }
        if self.title.trim().is_empty() || self.title.len() > 512 {
            return Err("title must be 1–512 bytes");
        }
        if self
            .properties
            .as_ref()
            .is_some_and(|value| !value.is_object() || value.to_string().len() > 2048)
        {
            return Err("metadata must be an object of at most 2 KiB");
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct Document {
    #[serde(flatten)]
    source: Source,
    text: String,
    #[serde(default)]
    metadata: Option<Value>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ChunkMetadata {
    #[serde(flatten)]
    pub source: Source,
    pub ordinal: usize,
    pub chunk_count: usize,
    pub excerpt: String,
}

pub(super) fn chunk_id(source: &str, ordinal: usize) -> String {
    let mut digest = Sha256::new();
    digest.update((ordinal as u32).to_be_bytes());
    digest.update(source.as_bytes());
    format!("doc:{}", hex::encode(&digest.finalize()[..]))
}

fn split<'a>(
    tokenizer: &CoreBPE,
    text: &'a str,
    cfg: &Config,
) -> Result<Vec<&'a str>, &'static str> {
    let tokens = tokenizer.encode_ordinary(text);
    let mut offsets = Vec::with_capacity(tokens.len() + 1);
    offsets.push(0);
    let mut byte_offset = 0;
    for token in &tokens {
        byte_offset += tokenizer
            .decode_bytes(std::slice::from_ref(token))
            .map_err(|_| "could not decode document tokens")?
            .len();
        offsets.push(byte_offset);
    }
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < tokens.len() {
        if chunks.len() == MAX_CHUNKS_PER_DOCUMENT {
            return Err(
                "a document is limited to 128 chunks; increase the chunk size or pre-split the source",
            );
        }
        let mut end = (start + cfg.chunk_tokens).min(tokens.len());
        loop {
            if end == start {
                return Err("cannot create a UTF-8 chunk within the requested token budget");
            }
            if let Some(chunk) = text.get(offsets[start]..offsets[end])
                && tokenizer.count_ordinary(chunk) <= cfg.chunk_tokens
            {
                chunks.push(chunk);
                break;
            }
            end -= 1;
        }
        if end == tokens.len() {
            break;
        }
        // A Unicode code point can span several tokens. Shorten the overlap
        // where necessary so the next chunk starts at a valid character boundary.
        start = (end - cfg.overlap_tokens.min(end)).max(start + 1);
        while !text.is_char_boundary(offsets[start]) {
            start += 1;
        }
    }
    Ok(chunks)
}

#[async_trait]
impl Node for DocumentChunks {
    fn descriptor(&self) -> NodeDescriptor {
        let defaults = Config::default();
        descriptor(
            "ai.documentChunks",
            "Document Chunks",
            "AI",
            "Splits text into bounded token chunks with stable document IDs and source metadata.",
            "files",
            schema::form(vec![
                schema::with(
                    schema::field("chunkTokens", "Tokens per chunk", "number"),
                    "default",
                    json!(defaults.chunk_tokens),
                ),
                schema::with(
                    schema::field("overlapTokens", "Overlap (tokens)", "number"),
                    "default",
                    json!(defaults.overlap_tokens),
                ),
            ]),
        )
    }

    fn check_config(&self, value: &Value) -> Result<(), String> {
        settings(value)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    async fn execute(&self, mut ctx: NodeContext<'_>) -> Result<NodeResult, NodeError> {
        let cfg = settings(ctx.config)?;
        let items = ctx.take_main();
        let tokenizer = cl100k_base_singleton();
        let mut output = Vec::new();
        let mut sources = BTreeSet::new();
        let mut lineage = ctx.output_sources();
        let mut bytes = 0;
        let mut output_bytes = 2;
        for (index, item) in items.into_iter().enumerate() {
            let mut document: Document = serde_json::from_value(item)
                .map_err(|_| NodeError::item(index, "set sourceId, sourceUri, title, and text"))?;
            document.source.properties = document.metadata;
            document
                .source
                .validate()
                .map_err(|error| NodeError::item(index, error))?;
            if document.text.trim().is_empty() || document.text.len() > MAX_DOCUMENT_BYTES {
                return Err(NodeError::item(
                    index,
                    "document text must be 1–262,144 bytes",
                ));
            }
            bytes += document.text.len();
            if bytes > MAX_BATCH_BYTES {
                return Err(NodeError::Execution(
                    "document text exceeds the 2 MiB per-node budget".into(),
                ));
            }
            if !sources.insert(document.source.source_id.clone()) {
                return Err(NodeError::item(
                    index,
                    "duplicate sourceId in document batch",
                ));
            }
            let chunks = split(tokenizer, &document.text, &cfg)
                .map_err(|error| NodeError::item(index, error))?;
            if output.len() + chunks.len() > MAX_BATCH_CHUNKS {
                return Err(NodeError::Execution(
                    "a Document Chunks execution is limited to 500 chunks".into(),
                ));
            }
            let chunk_count = chunks.len();
            for (ordinal, text) in chunks.into_iter().enumerate() {
                let metadata = ChunkMetadata {
                    source: document.source.clone(),
                    ordinal,
                    chunk_count,
                    excerpt: text.chars().take(240).collect(),
                };
                let item = json!({
                    "id": chunk_id(&document.source.source_id, ordinal),
                    "text": text,
                    "metadata": metadata,
                });
                let size = super::parsers::serialized_size(&item).map_err(|_| {
                    NodeError::Execution("could not encode a document chunk".into())
                })?;
                output_bytes += size + usize::from(!output.is_empty());
                if output_bytes > MAX_OUTPUT_BYTES {
                    return Err(NodeError::Execution(
                        "document chunks exceed 8 MiB of output".into(),
                    ));
                }
                output.push(item);
                lineage.record(MAIN, (0, index), None);
            }
        }
        ctx.record_sources(lineage);
        Ok(NodeResult::main(output))
    }
}

#[test]
fn token_chunks_preserve_unicode_and_treat_special_markers_as_text() {
    let tokenizer = cl100k_base_singleton();
    let text = "Käse 🧀, こんにちは, وثيقة العربية, <|endoftext|>\n".repeat(12);
    let mut cfg = Config {
        chunk_tokens: 16,
        overlap_tokens: 0,
    };
    let chunks = split(tokenizer, &text, &cfg).unwrap();
    assert!(chunks.len() > 1);
    assert_eq!(chunks.concat(), text);
    assert!(
        chunks
            .iter()
            .all(|chunk| tokenizer.count_ordinary(chunk) <= 16)
    );
    cfg.overlap_tokens = 8;
    let overlapping = split(tokenizer, &text, &cfg).unwrap();
    assert!(overlapping.len() > chunks.len());
    assert!(
        overlapping
            .iter()
            .all(|chunk| tokenizer.count_ordinary(chunk) <= 16)
    );
}
