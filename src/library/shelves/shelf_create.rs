use axum::{Json, extract, http::StatusCode};
use chrono::Utc;
use mongodb::bson::oid::ObjectId;
use serde::{Deserialize, Serialize};
use tracing::debug;

use crate::{
    AppState,
    error::AppError,
    library::shelves::{self, Shelf},
};

fn slugify(title: &str) -> String {
    title
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

#[derive(Debug, Deserialize)]
pub(crate) struct CreateShelfRequest {
    pub title: String,
    pub description: Option<String>,
    pub initial_book_set: Option<Vec<String>>,
}
pub(crate) async fn shelf_create_handler(
    extract::State(state): extract::State<AppState>,
    Json(request): Json<CreateShelfRequest>,
) -> Result<StatusCode, AppError> {
    let book_ids = request.initial_book_set.unwrap_or_default();
    let mut contained_books = Vec::with_capacity(book_ids.len());

    for book_id in &book_ids {
        let id = ObjectId::parse_str(book_id).map_err(|_| AppError::InvalidObjectId)?;

        state
            .mongodb
            .books
            .find_by_id(id)
            .await?
            .ok_or(AppError::NotFound(format!("Book {} not found", id)))?;

        contained_books.push(id);
    }

    let now = Utc::now();
    let mut shelf = Shelf {
        id: None,
        ebbooks_slug: slugify(&request.title),
        title: request.title,
        description: request.description,
        contained_books,
        created_ts: now,
        modified_at: now,
    };
    debug!(shelf_title = shelf.title, "Shelf created");
    state.mongodb.shelves.insert(&mut shelf).await?;
    Ok(StatusCode::CREATED)
}
