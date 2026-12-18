use crate::{
    AppState,
    error::AppError,
    library::{
        book::Book,
        series::Series,
        shelves::{ShelfDetail, ShelfSummary},
    },
};
use axum::{Json, extract};
use mongodb::bson::oid::ObjectId;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tracing::debug;

/// GET `/shelves/info` request handler
pub async fn shelves_info_handler(
    extract::State(state): extract::State<AppState>,
) -> Result<Json<Vec<ShelfSummary>>, AppError> {
    let summaries = state.mongodb.shelves.fetch_info().await?;

    let empty_shelves = summaries
        .iter()
        .filter(|shelf| shelf.book_count == 0)
        .count();

    debug!(
        num_shelves = summaries.len(),
        empty_shelves, "Shelf summaries requested"
    );

    Ok(Json(summaries))
}

/// GET `/shelves/{shelf_id}/info` request handler
pub async fn shelf_info_handler(
    extract::State(state): extract::State<AppState>,
    extract::Path(shelf_id): extract::Path<String>,
) -> Result<Json<ShelfDetail>, AppError> {
    let id = ObjectId::parse_str(&shelf_id).map_err(|_| AppError::InvalidObjectId)?;

    let shelf = state
        .mongodb
        .shelves
        .find_by_id(id)
        .await?
        .ok_or_else(|| AppError::NotFound("shelf not found".to_string()))?;

    debug!(%shelf_id, book_count = shelf.contained_books.len(), "Shelf details requested");

    Ok(Json(ShelfDetail {
        id: shelf_id,
        title: shelf.title,
        ebbooks_slug: shelf.ebbooks_slug,
        description: shelf.description,
        book_count: shelf.contained_books.len(),
        book_ids: shelf.contained_books.iter().map(|id| id.to_hex()).collect(),
        created_ts: shelf.created_ts,
        modified_at: shelf.modified_at,
    }))
}
