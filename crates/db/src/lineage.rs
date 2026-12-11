use std::collections::BTreeSet;

use rustmation_engine::Edge;
use rustmation_expr::{ItemLineage, LinkedOutputs};
use sqlx::types::Json;

use crate::{PgPool, Result, Uuid};

#[derive(sqlx::FromRow)]
pub struct InputPort {
    pub target: String,
    pub node: String,
    pub port: String,
    pub item_count: i32,
    pub lineage: Option<Json<Vec<ItemLineage>>>,
}

/// Read metadata in the same saved-edge order as `queue::input_items`.
pub async fn input_ports(
    pool: &PgPool,
    tenant: Uuid,
    run: Uuid,
    edges: &[&Edge],
) -> Result<Vec<InputPort>> {
    if edges.is_empty() {
        return Ok(Vec::new());
    }
    Ok(sqlx::query_as(
        "SELECT e.target, e.node, e.port, o.item_count, o.lineage
         FROM unnest($2::text[], $3::text[], $4::text[]) WITH ORDINALITY AS e(node, port, target, ord)
         JOIN node_run_outputs o
           ON o.tenant_id = $1 AND o.run_id = $5 AND o.node_id = e.node AND o.port = e.port
         ORDER BY e.ord",
    )
    .bind(tenant)
    .bind(edges.iter().map(|edge| edge.from.as_str()).collect::<Vec<_>>())
    .bind(edges.iter().map(|edge| edge.from_port.as_str()).collect::<Vec<_>>())
    .bind(edges.iter().map(|edge| edge.to_port.as_str()).collect::<Vec<_>>())
    .bind(run)
    .fetch_all(pool)
    .await?)
}

/// Load referenced ports within the same 1 MiB and per-port item budget as
/// positional expressions. Each port is loaded once, even after fan-out.
pub async fn outputs(
    pool: &PgPool,
    tenant: Uuid,
    run: Uuid,
    ports: BTreeSet<(&str, &str)>,
) -> Result<LinkedOutputs> {
    if ports.is_empty() {
        return Ok(LinkedOutputs::new());
    }
    let (nodes, ports): (Vec<_>, Vec<_>) = ports.into_iter().take(32).unzip();
    let rows: Vec<(String, String, Json<Vec<serde_json::Value>>)> = sqlx::query_as(
        "WITH bounded AS (
             SELECT o.node_id, o.port, sum(o.size_bytes) OVER (ORDER BY o.node_id, o.port) AS used
             FROM unnest($3::text[], $4::text[]) AS p(node, port)
             JOIN node_run_outputs o ON o.tenant_id = $1 AND o.run_id = $2
                                    AND o.node_id = p.node AND o.port = p.port
              WHERE o.size_bytes <= 1048576 AND o.item_count <= 10000
         )
         SELECT o.node_id, o.port, o.items FROM bounded b
         JOIN node_run_outputs o ON o.tenant_id = $1 AND o.run_id = $2
                                AND o.node_id = b.node_id AND o.port = b.port
         WHERE b.used <= 1048576",
    )
    .bind(tenant)
    .bind(run)
    .bind(nodes)
    .bind(ports)
    .fetch_all(pool)
    .await?;
    let mut outputs = LinkedOutputs::new();
    for (node, port, Json(items)) in rows {
        outputs.entry(node).or_default().insert(port, items);
    }
    Ok(outputs)
}
