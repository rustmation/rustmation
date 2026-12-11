use async_trait::async_trait;
use futures_util::{StreamExt, TryStreamExt};
use rustmation_db::{PgPool, Uuid, binary};
use rustmation_nodes::binary::{BinaryReference, BinaryStore, ByteStream};

#[derive(Debug)]
pub struct PostgresBinaryStore(pub PgPool);

#[async_trait]
impl BinaryStore for PostgresBinaryStore {
    async fn read(&self, tenant: Uuid, id: Uuid) -> Result<(i64, ByteStream), String> {
        let size = binary::size(&self.0, tenant, id)
            .await
            .map_err(|error| error.to_string())?
            .ok_or("binary object not found")?;
        let pool = self.0.clone();
        let source = async_stream::try_stream! {
            let mut chunks = binary::chunks(&pool, tenant, id);
            let mut remaining = size;
            while let Some(chunk) = chunks.try_next().await.map_err(|error| error.to_string())? {
                remaining -= chunk.len() as i64;
                if remaining < 0 {
                    Err("binary object size changed during transfer")?;
                }
                yield chunk;
            }
            if remaining != 0 {
                Err("binary object disappeared during transfer")?;
            }
        };
        Ok((size, source.boxed()))
    }

    async fn write(
        &self,
        tenant: Uuid,
        run: Uuid,
        content_length: Option<u64>,
        source: ByteStream,
    ) -> Result<BinaryReference, String> {
        if content_length.is_some_and(|size| size > binary::MAX_BYTES as u64) {
            return Err(binary::WriteError::TooLarge.to_string());
        }
        let reference = binary::write(&self.0, tenant, run, source)
            .await
            .map_err(|error| error.to_string())?;
        Ok(BinaryReference {
            id: reference.id,
            size: reference.size,
        })
    }
}
