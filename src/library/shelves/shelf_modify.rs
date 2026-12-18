use crate::{AppState, error::AppError};
use axum::{Json, extract, http::StatusCode};
use mongodb::bson::oid::ObjectId;
use serde::Deserialize;
use tracing::debug;

#[derive(Debug, Deserialize)]
pub(crate) struct ShelfBooksRequest {
    pub book_ids: Vec<String>,
}
fn parse_ids(raw: &[String]) -> Result<Vec<ObjectId>, AppError> {
    raw.iter()
        .map(|id| ObjectId::parse_str(id).map_err(|_| AppError::InvalidObjectId))
        .collect()
}

/// POST `/shelves/{shelf_id}/books/add` request handler
pub(crate) async fn shelf_add_books_handler(
    extract::State(state): extract::State<AppState>,
    extract::Path(shelf_id): extract::Path<String>,
    Json(request): Json<ShelfBooksRequest>,
) -> Result<StatusCode, AppError> {
    let shelf_id = ObjectId::parse_str(&shelf_id).map_err(|_| AppError::InvalidObjectId)?;
    let book_ids = parse_ids(&request.book_ids)?;

    // Every book must exist before anything is written.
    for id in &book_ids {
        state
            .mongodb
            .books
            .find_by_id(*id)
            .await?
            .ok_or(AppError::NotFound(format!("Book {} not found", id)))?;
    }

    let matched = state.mongodb.shelves.add_books(shelf_id, &book_ids).await?;
    if !matched {
        return Err(AppError::NotFound("shelf not found".to_string()));
    }

    debug!(%shelf_id, requested = book_ids.len(), "Books added to shelf");

    Ok(StatusCode::NO_CONTENT)
}

/// POST `/shelves/{shelf_id}/books/remove` request handler
pub(crate) async fn shelf_remove_books_handler(
    extract::State(state): extract::State<AppState>,
    extract::Path(shelf_id): extract::Path<String>,
    Json(request): Json<ShelfBooksRequest>,
) -> Result<StatusCode, AppError> {
    let shelf_id = ObjectId::parse_str(&shelf_id).map_err(|_| AppError::InvalidObjectId)?;
    let book_ids = parse_ids(&request.book_ids)?;

    let matched = state
        .mongodb
        .shelves
        .remove_books(shelf_id, &book_ids)
        .await?;
    if !matched {
        return Err(AppError::NotFound("shelf not found".to_string()));
    }

    debug!(%shelf_id, requested = book_ids.len(), "Books removed from shelf");

    Ok(StatusCode::NO_CONTENT)
}
