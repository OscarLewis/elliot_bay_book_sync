use axum::{Json, extract, http::StatusCode};
use mongodb::bson::oid::ObjectId;
use serde::Deserialize;
use tracing::debug;

use crate::{AppState, error::AppError};

#[derive(Debug, Deserialize)]
pub(crate) struct SubscribeBookRequest {
    book_id: String,
}

pub(crate) async fn subscribe_book_handler(
    extract::State(state): extract::State<AppState>,
    extract::Path(id): extract::Path<String>,
    Json(request): Json<SubscribeBookRequest>,
) -> Result<StatusCode, AppError> {
    let device_id = ObjectId::parse_str(&id).map_err(|_| AppError::InvalidObjectId)?;

    let book_id = ObjectId::parse_str(&request.book_id).map_err(|_| AppError::InvalidObjectId)?;

    let book = state
        .mongodb
        .books
        .find_by_id(book_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Book {book_id} not found")))?;

    let updated = state
        .mongodb
        .devices
        .subscribe_to_book(device_id, book_id)
        .await?;

    if updated {
        debug!(
            device_id = %device_id,
            book_id = %book_id,
            book_name = %book.name,
            "Successfully subscribed device to book"
        );
        Ok(StatusCode::NO_CONTENT)
    } else {
        Ok(StatusCode::NOT_FOUND)
    }
}

pub(crate) async fn unsubscribe_book_handler(
    extract::State(state): extract::State<AppState>,
    extract::Path(id): extract::Path<String>,
    Json(request): Json<SubscribeBookRequest>,
) -> Result<StatusCode, AppError> {
    let device_id = ObjectId::parse_str(&id).map_err(|_| AppError::InvalidObjectId)?;

    let book_id = ObjectId::parse_str(&request.book_id).map_err(|_| AppError::InvalidObjectId)?;

    let updated = state
        .mongodb
        .devices
        .unsubscribe_from_book(device_id, book_id)
        .await?;

    if updated {
        debug!(
            device_id = %device_id,
            book_id = %book_id,
            "Successfully unsubscribed device from book"
        );
        Ok(StatusCode::NO_CONTENT)
    } else {
        Ok(StatusCode::NOT_FOUND)
    }
}

pub(crate) async fn subscribe_to_all_books_handler(
    extract::State(state): extract::State<AppState>,
    extract::Path(id): extract::Path<String>,
) -> Result<StatusCode, AppError> {
    let device_id = ObjectId::parse_str(&id).map_err(|_| AppError::InvalidObjectId)?;

    let books = state.mongodb.books.fetch_all().await?;

    let book_ids: Vec<ObjectId> = books.into_iter().filter_map(|book| book.id).collect();

    let updated = state
        .mongodb
        .devices
        .subscribe_to_all_books(device_id, &book_ids)
        .await?;

    if updated {
        debug!(
            device_id = %device_id,
            book_count = book_ids.len(),
            "Successfully subscribed device to all books"
        );
        Ok(StatusCode::NO_CONTENT)
    } else {
        Ok(StatusCode::NOT_FOUND)
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct SetSubscribeToAllRequest {
    subscribed_to_all_books: bool,
}

pub(crate) async fn set_subscribed_to_all_books_handler(
    extract::State(state): extract::State<AppState>,
    extract::Path(id): extract::Path<String>,
    Json(request): Json<SetSubscribeToAllRequest>,
) -> Result<StatusCode, AppError> {
    let device_id = ObjectId::parse_str(&id).map_err(|_| AppError::InvalidObjectId)?;

    let updated = state
        .mongodb
        .devices
        .set_subscribed_to_all_books(device_id, request.subscribed_to_all_books)
        .await?;

    let books = state.mongodb.books.fetch_all().await?;

    let book_ids: Vec<ObjectId> = books.into_iter().filter_map(|book| book.id).collect();

    let _past_books_updated = state
        .mongodb
        .devices
        .subscribe_to_all_books(device_id, &book_ids)
        .await?;

    if updated {
        debug!(
            device_id = %device_id,
            subscribed_to_all_books = request.subscribed_to_all_books,
            "Updated device subscribed_to_all_books flag"
        );
        Ok(StatusCode::NO_CONTENT)
    } else {
        Ok(StatusCode::NOT_FOUND)
    }
}
