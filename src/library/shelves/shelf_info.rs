use crate::{
    AppState,
    api::book_info::BookInfoResponse,
    error::AppError,
    library::{book::Book, series::Series, shelves::ShelfDetail},
};
use axum::{Json, extract};
use mongodb::bson::oid::ObjectId;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use tracing::debug;

/// GET `/shelves/info` request handler
pub async fn shelves_info_handler(
    extract::State(state): extract::State<AppState>,
) -> Result<Json<Vec<ShelfDetail>>, AppError> {
    let shelves = state.mongodb.shelves.fetch_info().await.map_err(|e| {
        tracing::error!(error = ?e, "fetch_info failed");
        e
    })?;
    let empty_shelves = shelves.iter().filter(|shelf| shelf.book_count == 0).count();
    debug!(
        num_shelves = shelves.len(),
        empty_shelves, "Shelf summaries requested"
    );

    Ok(Json(shelves))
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

/// GET `/shelves/{shelf_id}/books` request handler
pub async fn shelf_books_handler(
    extract::State(state): extract::State<AppState>,
    extract::Path(shelf_id): extract::Path<String>,
) -> Result<Json<Vec<BookInfoResponse>>, AppError> {
    let id = ObjectId::parse_str(&shelf_id).map_err(|_| AppError::InvalidObjectId)?;

    let shelf = state
        .mongodb
        .shelves
        .find_by_id(id)
        .await?
        .ok_or_else(|| AppError::NotFound("shelf not found".to_string()))?;

    let books = state
        .mongodb
        .books
        .fetch_by_ids(&shelf.contained_books)
        .await?;

    let responses = futures_util::future::try_join_all(books.into_iter().map(|book| async {
        let oid = book.id;
        let in_series = book.series_name.is_some();
        let mut response = BookInfoResponse::from(book);
        // TODO move series id for book inside of the book struct as a reference so we don't have to manually check
        if let (Some(oid), true) = (oid, in_series) {
            response.series_id = state
                .mongodb
                .series
                .series_id_for_book(oid)
                .await?
                .map(|id| id.to_hex());
        }

        Ok::<BookInfoResponse, AppError>(response)
    }))
    .await?;

    Ok(Json(responses))
}
