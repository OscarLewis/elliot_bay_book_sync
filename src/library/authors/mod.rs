use axum::{Json, extract};
use mongodb::bson::oid::ObjectId;
use serde::{Deserialize, Serialize};
use tracing::info;

use crate::{AppState, error::AppError, library::book::Book};

const NAME_SUFFIXES: [&str; 9] = ["jr", "jr.", "sr", "sr.", "ii", "iii", "iv", "phd", "ph.d."];

/// One author and all of their books.
#[derive(Debug, Clone, Deserialize)]
pub struct AuthorBooks {
    #[serde(rename = "_id")]
    pub name: String,
    pub hardcover_author_id: Option<u64>,
    pub openlibrary_author_id: Option<String>,
    pub books: Vec<Book>,
}

#[derive(Serialize, Deserialize)]
pub struct Author {
    #[serde(rename = "_id", default, skip_serializing_if = "Option::is_none")]
    pub id: Option<ObjectId>,
    pub full_name: String,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub hardcover_id: Option<i64>,
    pub hardcover_slug: Option<String>,
    pub hardcover_description: Option<String>,
    pub openlibrary_id: Option<String>,
    pub openlibrary_description: Option<String>,
    pub wikipedia_link: Option<String>,
    pub wikidata_link: Option<String>,
    pub book_ids: Option<Vec<ObjectId>>,
}

impl From<AuthorBooks> for Author {
    fn from(authored: AuthorBooks) -> Self {
        Self {
            id: None,
            full_name: authored.name,
            first_name: None,
            last_name: None,
            hardcover_id: authored
                .hardcover_author_id
                .and_then(|id| i64::try_from(id).ok()),
            hardcover_slug: None,
            hardcover_description: None,
            openlibrary_id: authored.openlibrary_author_id,
            openlibrary_description: None,
            wikipedia_link: None,
            wikidata_link: None,
            book_ids: Some(authored.books.iter().filter_map(|book| book.id).collect()),
        }
    }
}

/// Inserts an `Author` for each book author not already stored.
/// Returns only the newly inserted authors.
pub async fn scan_authors(state: AppState) -> Result<Vec<Author>, AppError> {
    let authored_books = state.mongodb.books.fetch_authors().await?;
    let mut authors: Vec<Author> = authored_books.into_iter().map(Author::from).collect();

    state.mongodb.authors.insert_many(&mut authors).await?;

    // Duplicates come back without an id.
    authors.retain(|author| author.id.is_some());

    Ok(authors)
}

#[derive(Serialize)]
pub struct ScanAuthorsResponse {
    pub added: usize,
}

/// POST `/scan/authors` request handler
pub async fn scan_authors_handler(
    extract::State(state): extract::State<AppState>,
) -> Result<Json<ScanAuthorsResponse>, AppError> {
    let added = scan_authors(state).await?.len();

    info!(added, "Author scan finished");

    Ok(Json(ScanAuthorsResponse { added }))
}

#[derive(Serialize, Deserialize)]
pub struct AuthorSummary {
    #[serde(rename(deserialize = "_id"))]
    pub id: String,
    pub full_name: String,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub hardcover_id: Option<i64>,
    pub hardcover_slug: Option<String>,
    pub hardcover_description: Option<String>,
    pub openlibrary_id: Option<String>,
    pub openlibrary_description: Option<String>,
    pub wikipedia_link: Option<String>,
    pub wikidata_link: Option<String>,
    pub book_count: u64,
}

/// GET `/authors/info` request handler
pub async fn authors_info_handler(
    extract::State(state): extract::State<AppState>,
) -> Result<Json<Vec<AuthorSummary>>, AppError> {
    Ok(Json(state.mongodb.authors.fetch_info().await?))
}
