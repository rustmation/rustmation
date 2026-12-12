use std::fmt::Debug;

use async_trait::async_trait;
use bytes::Bytes;
use futures_util::stream::BoxStream;
use serde::Serialize;
use uuid::Uuid;

pub type ByteStream = BoxStream<'static, Result<Bytes, String>>;

#[derive(Serialize)]
pub struct BinaryReference {
    pub id: Uuid,
    pub size: i64,
}

/// Run-scoped files owned by a tenant. Readers may consume a reference
/// from an earlier run in the same tenant, for example on resume.
#[async_trait]
pub trait BinaryStore: Debug + Send + Sync {
    async fn read(&self, tenant: Uuid, id: Uuid) -> Result<(i64, ByteStream), String>;

    async fn read_in_run(
        &self,
        tenant: Uuid,
        run: Uuid,
        id: Uuid,
    ) -> Result<(i64, ByteStream), String>;

    async fn write(
        &self,
        tenant: Uuid,
        run: Uuid,
        content_length: Option<u64>,
        source: ByteStream,
    ) -> Result<BinaryReference, String>;
}
