use std::path::Path;

use crate::{AppState, error::AppError, library::book::Book};
use axum::{Json, extract};
use mongodb::bson::oid::ObjectId;
use serde::Serialize;

#[derive(Debug, Serialize)]
pub(crate) struct BookInfoResponse {
    pub id: String,
    pub name: String,
    pub title: Option<String>,
    pub author: Option<String>,
    pub series_name: Option<String>,
    pub series_position: Option<f64>,
    pub description: Option<String>,
    pub initial_format: Option<String>,
    pub disk_format: Option<String>,
    pub hardcover_id: Option<u64>,
    pub hardcover_slug: Option<String>,
    pub size_kb: u64,
    pub path: String,
    pub has_image: bool,
    pub has_metadata: bool,
}

impl From<Book> for BookInfoResponse {
    fn from(book: Book) -> Self {
        Self {
            id: book.id.map(|id| id.to_hex()).unwrap_or_default(),
            name: book.name,
            title: book.title,
            author: book.author,
            series_name: book.series_name,
            series_position: book.series_position,
            description: book.description,
            initial_format: book.initial_format,
            disk_format: book.disk_format,
            hardcover_id: book.hardcover_id,
            hardcover_slug: book.hardcover_slug,
            size_kb: book.size_kb,
            path: book.path.to_string_lossy().into_owned(),
            has_image: book.has_image,
            has_metadata: book.has_metadata,
        }
    }
}

pub(crate) async fn book_info_handler(
    extract::Path(book_id): extract::Path<String>,
    extract::State(state): extract::State<AppState>,
) -> Result<Json<BookInfoResponse>, AppError> {
    let book = match ObjectId::parse_str(&book_id) {
        Ok(oid) => state.mongodb.books.find_by_id(oid).await?,
        Err(_) => None,
    }
    .ok_or_else(|| AppError::NotFound(format!("book {book_id} not found")))?;

    Ok(Json(BookInfoResponse::from(book)))
}
