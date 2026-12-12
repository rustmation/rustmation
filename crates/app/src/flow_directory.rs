use chrono::{Duration, Utc};
use schemars::JsonSchema;
use serde::Deserialize;
use wormation_db::{PgPool, Uuid, flow_directory as store};

use crate::{Error, Result};

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VersionView {
    #[default]
    Draft,
    Published,
}

#[derive(Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SubflowRole {
    #[default]
    Any,
    Caller,
    Callable,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActivityFilter {
    #[default]
    Any,
    Never,
    Idle,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Filters {
    pub search: String,
    /// Folder UUID. Omit for all folders.
    pub folder_id: Option<String>,
    pub include_subfolders: bool,
    pub unfiled: bool,
    pub active: Option<bool>,
    pub tags: Vec<String>,
    pub untagged: bool,
    pub subflow_role: SubflowRole,
    pub version: VersionView,
    pub activity: ActivityFilter,
    /// Idle window: 30, 90 (default), or 180 days.
    pub idle_days: Option<u32>,
    pub production_only: bool,
    pub include_activity: bool,
}

impl Filters {
    pub fn needs_activity(&self) -> bool {
        self.include_activity || self.activity != ActivityFilter::Any
    }

    pub fn checked_selection(&self) -> Result<(Option<Uuid>, u32)> {
        let folder_id = self
            .folder_id
            .as_deref()
            .map(str::parse::<Uuid>)
            .transpose()
            .map_err(|_| Error::Invalid("expected a folder UUID".into()))?;
        if self.unfiled && folder_id.is_some() {
            return Err(Error::Invalid("select a folder or Unfiled".into()));
        }
        if self.untagged && !self.tags.is_empty() {
            return Err(Error::Invalid("select tags or Untagged".into()));
        }
        let days = self.idle_days.unwrap_or(90);
        if self.activity == ActivityFilter::Idle && !matches!(days, 30 | 90 | 180) {
            return Err(Error::Invalid(
                "select an idle window of 30, 90, or 180 days".into(),
            ));
        }
        Ok((folder_id, days))
    }
}

pub async fn list(
    pool: &PgPool,
    tenant: Uuid,
    filters: Option<&Filters>,
) -> Result<Vec<store::Entry>> {
    let defaults = Filters::default();
    let include_calls = filters.is_some();
    let filters = filters.unwrap_or(&defaults);
    let (folder_id, days) = filters.checked_selection()?;
    let cutoff = Utc::now() - Duration::days(i64::from(days));
    let search = filters.search.trim().to_lowercase();
    let rows = store::list(
        pool,
        tenant,
        filters.version == VersionView::Published,
        include_calls,
        filters.needs_activity(),
        filters.production_only,
    )
    .await?;
    Ok(rows
        .into_iter()
        .filter(|flow| {
            let tags = &flow.settings.0.tags;
            (!filters.unfiled || flow.folder_id.is_none())
                && folder_id.is_none_or(|id| {
                    if filters.include_subfolders {
                        flow.folder_ancestors.contains(&id)
                    } else {
                        flow.folder_id == Some(id)
                    }
                })
                && filters.active.is_none_or(|active| active == flow.enabled)
                && (!filters.untagged || tags.is_empty())
                && filters.tags.iter().all(|tag| tags.contains(tag))
                && match filters.subflow_role {
                    SubflowRole::Any => true,
                    SubflowRole::Caller => flow.subflow_count != 0,
                    SubflowRole::Callable => flow.has_subflow_trigger,
                }
                && match filters.activity {
                    ActivityFilter::Any => true,
                    ActivityFilter::Never => {
                        flow.history_complete && flow.last_started_at.is_none()
                    }
                    ActivityFilter::Idle => {
                        !flow.in_flight
                            && flow.observed_since.is_some_and(|time| time <= cutoff)
                            && flow.last_started_at.is_none_or(|time| time < cutoff)
                    }
                }
                && (search.is_empty()
                    || flow.name.to_lowercase().contains(&search)
                    || tags.iter().any(|tag| tag.to_lowercase().contains(&search))
                    || flow
                        .folder_path
                        .join(" › ")
                        .to_lowercase()
                        .contains(&search))
        })
        .collect())
}

pub async fn subflows(
    pool: &PgPool,
    tenant: Uuid,
    id: Uuid,
    version: VersionView,
    offset: u32,
    limit: u32,
) -> Result<(Vec<store::Subflow>, Option<u32>)> {
    let limit = if limit == 0 { 20 } else { limit.min(50) };
    let mut rows = store::subflows(
        pool,
        tenant,
        id,
        version == VersionView::Published,
        i64::from(offset),
        i64::from(limit) + 1,
    )
    .await?;
    if rows.is_empty() && offset == 0 && !wormation_db::flows::exists(pool, tenant, id).await? {
        return Err(Error::NotFound("flow"));
    }
    let next = (rows.len() > limit as usize).then(|| offset.saturating_add(limit));
    rows.truncate(limit as usize);
    Ok((rows, next))
}

pub async fn folders(pool: &PgPool, tenant: Uuid) -> Result<(Vec<store::Folder>, Vec<String>)> {
    let folders = store::folders(pool, tenant).await?;
    let tags = store::tags(pool, tenant).await?;
    Ok((folders, tags))
}

pub async fn save_folder(
    pool: &PgPool,
    tenant: Uuid,
    id: Option<Uuid>,
    parent: Option<Uuid>,
    name: Option<&str>,
) -> Result<store::Folder> {
    let name = name.map(str::trim);
    if name.map_or(id.is_none(), |name| {
        name.is_empty() || name.chars().count() > 120
    }) {
        return Err(Error::Invalid(
            "provide a folder name up to 120 characters".into(),
        ));
    }
    store::save_folder(pool, tenant, id, parent, name)
        .await
        .map_err(|error| {
            if error.is_unique_violation() {
                Error::AlreadyExists("a folder with that name already exists here")
            } else {
                error.into()
            }
        })
}

pub async fn delete_folder(pool: &PgPool, tenant: Uuid, id: Uuid) -> Result<()> {
    Ok(store::delete_folder(pool, tenant, id).await?)
}

pub async fn move_flow(pool: &PgPool, tenant: Uuid, id: Uuid, folder: Option<Uuid>) -> Result<()> {
    move_flows(pool, tenant, vec![id], folder).await
}

pub async fn move_flows(
    pool: &PgPool,
    tenant: Uuid,
    mut ids: Vec<Uuid>,
    folder: Option<Uuid>,
) -> Result<()> {
    if ids.is_empty() {
        return Err(Error::Invalid("select at least one flow to move".into()));
    }
    ids.sort_unstable();
    ids.dedup();
    if !store::move_flows(pool, tenant, &ids, folder).await? {
        return Err(Error::NotFound("flow"));
    }
    Ok(())
}

pub fn normalize_tags(tags: &[String]) -> Result<Vec<String>> {
    let mut tags: Vec<_> = tags
        .iter()
        .map(|tag| tag.trim())
        .filter(|tag| !tag.is_empty())
        .map(str::to_owned)
        .collect();
    tags.sort_unstable();
    tags.dedup();
    if tags.len() > 20 || tags.iter().any(|tag| tag.chars().count() > 40) {
        return Err(Error::Invalid(
            "provide up to 20 tags of 40 characters each".into(),
        ));
    }
    Ok(tags)
}

pub async fn update_tags(
    pool: &PgPool,
    tenant: Uuid,
    id: Uuid,
    expected: i64,
    tags: &[String],
    actor: Option<Uuid>,
) -> Result<()> {
    if expected < 1 {
        return Err(Error::Invalid("provide the expected draft version".into()));
    }
    let tags = normalize_tags(tags)?;
    match store::update_tags(pool, tenant, id, expected, &tags, actor).await? {
        store::TagUpdate::Saved => Ok(()),
        store::TagUpdate::Missing => Err(Error::NotFound("flow")),
        store::TagUpdate::Conflict => {
            Err(Error::Conflict("the draft changed; reload and try again"))
        }
    }
}
