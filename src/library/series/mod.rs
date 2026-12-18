mod series_info;
mod series_metadata;
use crate::{AppState, error::AppError};
use axum::{Json, extract};
use mongodb::bson::oid::ObjectId;
use serde::{Deserialize, Serialize};
pub use series_info::*;
pub use series_metadata::*;
use std::collections::HashMap;
use tracing::{debug, error};

/// One series, as grouped from the books collection.
#[derive(Debug, Clone, Deserialize)]
pub struct SeriesBooks {
    pub name: String,
    pub author: Option<String>,
    pub hardcover_series_id: Option<u64>,
    pub book_ids: Vec<ObjectId>,
    pub books_count: i64,
    pub primary_books_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Series {
    #[serde(rename = "_id", default, skip_serializing_if = "Option::is_none")]
    pub id: Option<ObjectId>,
    pub name: String,
    pub description: Option<String>,
    pub author_id: Option<ObjectId>,
    pub author_name: Option<String>,
    pub hardcover_id: Option<u64>,
    pub hardcover_slug: Option<String>,
    pub hardcover_description: Option<String>,
    pub has_hc_metadata: bool,
    pub series_books_count_disk: i64,
    pub series_primary_books_count_disk: i64,
    pub series_books_count: i64,
    pub series_primary_books_count: i64,
    pub is_completed: bool,
    pub contained_books: Vec<ObjectId>,
}

impl Series {
    pub fn from_books(group: SeriesBooks, author_id: Option<ObjectId>) -> Self {
        Self {
            id: None,
            name: group.name,
            description: None,
            author_id,
            author_name: group.author,
            hardcover_id: group.hardcover_series_id,
            hardcover_slug: None,
            hardcover_description: None,
            has_hc_metadata: false,
            series_books_count_disk: group.books_count,
            series_primary_books_count_disk: group.primary_books_count,
            series_books_count: 0,
            series_primary_books_count: 0,
            is_completed: false,
            contained_books: group.book_ids,
        }
    }
}

#[derive(Serialize)]
pub struct ScanSeriesResponse {
    pub added: usize,
    pub updated: usize,
    pub removed: u64,
}

/// Upserts a `Series` for each (series name, author) found on books, refreshes
/// their book lists and on-disk counts, then removes series that no longer
/// have books.
pub async fn scan_series(state: AppState) -> Result<ScanSeriesResponse, AppError> {
    let groups = state.mongodb.books.fetch_series().await?;
    let found = groups.len();

    // Authors are matched by name, case-insensitively, to match the book grouping.
    let author_ids: HashMap<String, ObjectId> = state
        .mongodb
        .authors
        .fetch_info()
        .await?
        .into_iter()
        .filter_map(|a| Some((a.full_name.to_lowercase(), ObjectId::parse_str(&a.id).ok()?)))
        .collect();

    let mut kept = Vec::with_capacity(found);
    let mut added = 0;

    for group in groups {
        let author_id = group
            .author
            .as_ref()
            .and_then(|name| author_ids.get(&name.to_lowercase()))
            .copied();

        let series = Series::from_books(group, author_id);
        let (id, is_new) = state.mongodb.series.upsert_from_books(&series).await?;

        added += usize::from(is_new);
        kept.push(id);
    }

    // No series at all more likely means the library is being rebuilt,
    // so don't wipe every series.
    let removed = if found == 0 {
        0
    } else {
        state.mongodb.series.delete_not_in(&kept).await?
    };

    let response = ScanSeriesResponse {
        added,
        updated: found - added,
        removed,
    };

    debug!(
        found,
        added = response.added,
        updated = response.updated,
        removed = response.removed,
        "Series scan complete"
    );
    // The scan has already succeeded, so don't fail it if the refresh can't start.
    if let Err(e) = spawn_series_metadata_refresh(state).await {
        error!("could not start series metadata refresh: {e:?}");
    }

    Ok(response)
}

/// POST `/scan/series` request handler
pub async fn scan_series_handler(
    extract::State(state): extract::State<AppState>,
) -> Result<Json<ScanSeriesResponse>, AppError> {
    Ok(Json(scan_series(state).await?))
}
