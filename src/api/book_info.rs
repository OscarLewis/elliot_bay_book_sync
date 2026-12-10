use std::path::Path;

use crate::{
    AppState,
    error::AppError,
    library::book::Book,
    metadata::{HardcoverBookWithEditions, book_with_editions_by_pk_query},
};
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

#[derive(Debug, Serialize)]
pub(crate) struct EditionImageResponse {
    pub id: i64,
    pub url: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
}

/// The default ebook / default cover editions (the query doesn't select their `id`)
#[derive(Debug, Serialize)]
pub(crate) struct DefaultEditionResponse {
    pub id: i64,
    pub isbn_13: Option<String>,
    pub isbn_10: Option<String>,
    pub image: Option<EditionImageResponse>,
}

#[derive(Debug, Serialize)]
pub(crate) struct EditionResponse {
    pub id: i64,
    pub isbn_13: Option<String>,
    pub isbn_10: Option<String>,
    pub image: Option<EditionImageResponse>,
}

#[derive(Debug, Serialize)]
pub(crate) struct BookEditionsResponse {
    pub hardcover_id: i64,
    pub slug: Option<String>,
    pub title: Option<String>,
    pub editions_count: i64,
    pub default_ebook_edition_id: Option<i64>,
    pub default_cover_edition_id: Option<i64>,
    pub editions: Vec<EditionResponse>,
}

impl From<HardcoverBookWithEditions> for BookEditionsResponse {
    fn from(b: HardcoverBookWithEditions) -> Self {
        Self {
            hardcover_id: b.id,
            slug: b.slug,
            title: b.title,
            editions_count: b.editions_count,
            default_ebook_edition_id: b.default_ebook_edition.map(|e| e.id),
            default_cover_edition_id: b.default_cover_edition.map(|e| e.id),
            editions: b
                .editions
                .into_iter()
                .map(|e| EditionResponse {
                    id: e.id,
                    isbn_13: e.isbn_13,
                    isbn_10: e.isbn_10,
                    image: e.image.map(|i| EditionImageResponse {
                        id: i.id,
                        url: i.url,
                        width: i.width,
                        height: i.height,
                    }),
                })
                .collect(),
        }
    }
}

pub(crate) async fn book_editions_info_handler(
    extract::Path(book_id): extract::Path<String>,
    extract::State(state): extract::State<AppState>,
) -> Result<Json<BookEditionsResponse>, AppError> {
    let book = match ObjectId::parse_str(&book_id) {
        Ok(oid) => state.mongodb.books.find_by_id(oid).await?,
        Err(_) => None,
    }
    .ok_or_else(|| AppError::NotFound(format!("book {book_id} not found")))?;

    let hc_id = book
        .hardcover_id
        .ok_or_else(|| AppError::NotFound(format!("book {book_id} is missing a Hardcover ID")))?;

    let Some(hc_token) = state.hardcover_api_token.as_deref() else {
        return Err(AppError::Internal(
            "Hardcover API token not set".to_string(),
        ));
    };

    let hc_book = book_with_editions_by_pk_query(hc_token, hc_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("Hardcover book {hc_id} not found")))?;

    Ok(Json(hc_book.into()))
}
