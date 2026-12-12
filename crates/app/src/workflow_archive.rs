use std::collections::BTreeMap;

use serde::Serialize;
use sqlx::{Postgres, Transaction};
use wormation_db::{PgPool, Uuid, workflow_archive as store};

use crate::{Error, Result, published_fleet};

const MAX_PAGE: usize = 50;

pub async fn set_archived(
    pool: &PgPool,
    tenant: Uuid,
    flow: Uuid,
    actor: Option<Uuid>,
    archived: bool,
) -> Result<()> {
    if !store::set_archived(pool, tenant, flow, actor, archived).await? {
        return Err(Error::NotFound("standalone flow"));
    }
    Ok(())
}

#[derive(Default, Serialize)]
pub struct Dependencies {
    pub count: u32,
    pub examples: Vec<String>,
}

#[derive(Serialize)]
pub struct Candidate {
    #[serde(flatten)]
    pub flow: store::Archived,
    pub dependencies: Dependencies,
}

#[derive(Serialize)]
pub struct Preview {
    pub flows: Vec<Candidate>,
    pub next_after: Option<Uuid>,
    pub dynamic_references: u32,
}

pub async fn preview(
    pool: &PgPool,
    tenant: Uuid,
    after: Option<Uuid>,
    limit: Option<u32>,
) -> Result<Preview> {
    let limit = limit.unwrap_or(25).clamp(1, MAX_PAGE as u32) as usize;
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await?;
    let mut flows = store::page(&mut tx, tenant, after, limit as i64 + 1).await?;
    let more = flows.len() > limit;
    flows.truncate(limit);
    let next_after = if more {
        flows.last().map(|flow| flow.id)
    } else {
        None
    };
    let (mut dependencies, dynamic_references) =
        dependencies(&mut tx, tenant, flows.iter().map(|flow| flow.id).collect()).await?;
    tx.commit().await?;
    Ok(Preview {
        flows: flows
            .into_iter()
            .map(|flow| Candidate {
                dependencies: dependencies.remove(&flow.id).unwrap_or_default(),
                flow,
            })
            .collect(),
        next_after,
        dynamic_references,
    })
}

async fn dependencies(
    tx: &mut Transaction<'_, Postgres>,
    tenant: Uuid,
    ids: Vec<Uuid>,
) -> Result<(BTreeMap<Uuid, Dependencies>, u32)> {
    let mut counts: BTreeMap<_, Dependencies> =
        ids.iter().map(|id| (*id, Default::default())).collect();
    let mut dynamic = 0u32;
    if ids.is_empty() {
        return Ok((counts, dynamic));
    }
    let mut after = None;
    loop {
        let rows = store::published_graphs(tx, tenant, after).await?;
        let Some(last) = rows.last() else { break };
        after = Some(last.id);
        for row in rows {
            for link in published_fleet::references(&row.definition.0, row.settings.0.error_flow_id)
            {
                if link.status == published_fleet::DependencyStatus::Dynamic {
                    dynamic = dynamic.saturating_add(1);
                }
                // A reference from the graph being deleted doesn't survive its deletion.
                if let Some(target) = link.target_id.filter(|id| *id != row.id)
                    && let Some(dependents) = counts.get_mut(&target)
                {
                    dependents.count = dependents.count.saturating_add(1);
                    if dependents.examples.len() < 5 {
                        let name = row.name.chars().take(200).collect();
                        if !dependents.examples.contains(&name) {
                            dependents.examples.push(name);
                        }
                    }
                }
            }
        }
    }
    for (id, count, names) in store::endpoint_dependencies(tx, tenant, &ids).await? {
        if let Some(dependents) = counts.get_mut(&id) {
            dependents.count = dependents
                .count
                .saturating_add(u32::try_from(count).unwrap_or(u32::MAX));
            dependents.examples.extend(
                names
                    .into_iter()
                    .map(|name| format!("MCP endpoint: {name}"))
                    .take(5 - dependents.examples.len()),
            );
        }
    }
    Ok((counts, dynamic))
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Purged,
    ArchiveChanged,
    HasDependencies,
    UnfinishedRuns,
}

/// IDs from preview are optimistic selections, not authority to delete.
pub async fn purge(
    pool: &PgPool,
    tenant: Uuid,
    actor: Option<Uuid>,
    selections: Vec<(Uuid, Uuid)>,
) -> Result<Vec<(Uuid, Outcome)>> {
    let count = selections.len();
    let selections: BTreeMap<_, _> = selections.into_iter().collect();
    if count == 0 || count > MAX_PAGE || count != selections.len() {
        return Err(Error::Invalid(
            "select between 1 and 50 distinct archived flows from preview".into(),
        ));
    }
    let mut tx = pool.begin().await?;
    store::lock_published_dependencies(&mut tx, tenant).await?;
    let ids: Vec<_> = selections.keys().copied().collect();
    let locked: BTreeMap<_, _> = store::lock_archived(&mut tx, tenant, &ids)
        .await?
        .into_iter()
        .collect();
    let (dependencies, _) = dependencies(&mut tx, tenant, locked.keys().copied().collect()).await?;
    let mut results = Vec::with_capacity(count);
    for (flow, archive) in selections {
        let outcome = if locked.get(&flow) != Some(&archive) {
            Outcome::ArchiveChanged
        } else if dependencies.get(&flow).is_some_and(|links| links.count > 0) {
            Outcome::HasDependencies
        } else if store::has_unfinished_runs(&mut tx, tenant, flow).await? {
            Outcome::UnfinishedRuns
        } else {
            store::purge_locked(&mut tx, tenant, flow, archive, actor).await?;
            Outcome::Purged
        };
        results.push((flow, outcome));
    }
    tx.commit().await?;
    Ok(results)
}
