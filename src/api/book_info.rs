use std::path::Path;

use crate::{
    AppState,
    error::AppError,
    library::book::Book,
    metadata::{
        HardcoverBookWithEditions, book_with_editions_by_pk_query, openlibrary::EditionsResponse,
    },
};
use axum::{Json, extract};
use futures::{StreamExt, stream};
use mongodb::bson::oid::ObjectId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Clone, Deserialize)]
pub(crate) struct BookInfoResponse {
    pub id: String,
    pub name: String,
    pub title: Option<String>,
    pub author: Option<String>,
    pub series_name: Option<String>,
    pub series_position: Option<f64>,
    pub series_id: Option<String>,
    pub description: Option<String>,
    pub initial_format: Option<String>,
    pub disk_format: Option<String>,
    pub hardcover_id: Option<u64>,
    pub hardcover_slug: Option<String>,
    pub hardcover_author_id: Option<u64>,
    pub size_kb: u64,
    pub path: String,
    pub has_image: bool,
    pub has_metadata: bool,
    pub openlibrary_work: Option<String>,
    pub openlibrary_author_id: Option<String>,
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
            series_id: None,
            description: book.description,
            initial_format: book.initial_format,
            disk_format: book.disk_format,
            hardcover_id: book.hardcover_id,
            hardcover_slug: book.hardcover_slug,
            hardcover_author_id: book.hardcover_author_id,
            size_kb: book.size_kb,
            path: book.path.to_string_lossy().into_owned(),
            has_image: book.has_image,
            has_metadata: book.has_metadata,
            openlibrary_work: book.openlibrary_work,
            openlibrary_author_id: book.openlibrary_author_id,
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

    let oid = book.id;
    let in_series = book.series_name.is_some();
    let mut response = BookInfoResponse::from(book);

    if let (Some(oid), true) = (oid, in_series) {
        response.series_id = state
            .mongodb
            .series
            .series_id_for_book(oid)
            .await?
            .map(|id| id.to_hex());
    }

    Ok(Json(response))
}
#[derive(Deserialize)]
pub(crate) struct RecentBooksQuery {
    n: Option<i64>,
}

pub(crate) async fn recent_books_info_handler(
    extract::State(state): extract::State<AppState>,
    extract::Query(query): extract::Query<RecentBooksQuery>,
) -> Result<Json<Vec<BookInfoResponse>>, AppError> {
    let books = state
        .mongodb
        .books
        .fetch_recent(query.n.unwrap_or(10))
        .await?;

    let ids: Vec<ObjectId> = books.iter().filter_map(|b| b.id).collect();
    let series_by_book = state.mongodb.series.series_ids_by_book(&ids).await?;

    Ok(Json(
        books
            .into_iter()
            .map(|book| {
                let series_id = book
                    .id
                    .and_then(|id| series_by_book.get(&id))
                    .map(|s| s.to_hex());
                let mut response = BookInfoResponse::from(book);
                response.series_id = series_id;
                response
            })
            .collect(),
    ))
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
    #[serde(rename = "hc_edition_id")]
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

pub(crate) async fn hc_book_editions_info_handler(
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

    let mut response: BookEditionsResponse = hc_book.into();

    response.editions.sort_by_key(|edition| {
        if Some(edition.id) == response.default_ebook_edition_id {
            0
        } else if Some(edition.id) == response.default_cover_edition_id {
            1
        } else {
            2
        }
    });

    Ok(Json(response))
}

#[derive(Debug, Deserialize)]
pub(crate) struct EditionsQuery {
    #[serde(default)]
    sizes: bool,
}

#[axum::debug_handler]
pub(crate) async fn openlibrary_book_editions_info_handler(
    extract::Path(book_id): extract::Path<String>,
    extract::Query(query): extract::Query<EditionsQuery>,
    extract::State(state): extract::State<AppState>,
) -> Result<Json<EditionsResponse>, AppError> {
    let book = match ObjectId::parse_str(&book_id) {
        Ok(oid) => state.mongodb.books.find_by_id(oid).await?,
        Err(_) => None,
    }
    .ok_or_else(|| AppError::NotFound(format!("book {book_id} not found")))?;

    let ol_work_id = book.openlibrary_work.ok_or_else(|| {
        AppError::NotFound(format!("book {book_id} is missing a OpenLibrary Work ID"))
    })?;
    let mut editions = state
        .openlibrary_client
        .editions(&ol_work_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("OpenLibrary work {ol_work_id} not found")))?;

    if query.sizes {
        let client = &state.openlibrary_client;
        let futures: Vec<_> = editions
            .entries
            .iter()
            .map(|edition| client.cover_size(edition))
            .collect();
        let sizes: Vec<Option<(u32, u32)>> = stream::iter(futures)
            .buffered(8)
            .map(|size| size.ok().flatten())
            .collect()
            .await;

        for (edition, size) in editions.entries.iter_mut().zip(sizes) {
            if let Some((width, height)) = size {
                edition.cover_width = Some(width);
                edition.cover_height = Some(height);
            }
        }
    }

    Ok(Json(editions))
}
