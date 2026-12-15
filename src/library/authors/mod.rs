use axum::{Json, extract};
use mongodb::bson::oid::ObjectId;
use serde::{Deserialize, Serialize};
use tracing::{debug, info};
mod author_metadata;
use crate::{AppState, error::AppError, library::book::Book};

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
    #[serde(default)]
    pub has_metadata: bool,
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
            has_metadata: false,
        }
    }
}

#[derive(Serialize)]
pub struct ScanAuthorsResponse {
    pub added: usize,
    pub skipped: usize,
    pub removed: u64,
}

/// Inserts an `Author` for each book author not already stored, then removes
/// authors with no books.
pub async fn scan_authors(state: AppState) -> Result<ScanAuthorsResponse, AppError> {
    let authored_books = state.mongodb.books.fetch_authors().await?;
    let mut authors: Vec<Author> = authored_books.into_iter().map(Author::from).collect();
    let found = authors.len();

    state.mongodb.authors.insert_many(&mut authors).await?;

    // Duplicates come back without an id.
    let added = authors.iter().filter(|author| author.id.is_some()).count();

    // No authored books at all more likely means the library is being rebuilt,
    // so don't wipe every author.
    let removed = if found == 0 {
        0
    } else {
        state.mongodb.authors.delete_without_books().await?
    };

    let response = ScanAuthorsResponse {
        added,
        skipped: found - added,
        removed,
    };

    debug!(
        found,
        added = response.added,
        skipped = response.skipped,
        removed = response.removed,
        "Author scan complete"
    );

    Ok(response)
}

/// POST `/scan/authors` request handler
pub async fn scan_authors_handler(
    extract::State(state): extract::State<AppState>,
) -> Result<Json<ScanAuthorsResponse>, AppError> {
    Ok(Json(scan_authors(state).await?))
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
    pub openlibrary_id: Option<String>,
    pub book_count: u64,
    #[serde(default)]
    pub has_metadata: bool,
}

/// GET `/authors/info` request handler
pub async fn authors_info_handler(
    extract::State(state): extract::State<AppState>,
) -> Result<Json<Vec<AuthorSummary>>, AppError> {
    let summaries = state.mongodb.authors.fetch_info().await?;

    let with_hardcover_id = summaries
        .iter()
        .filter(|author| author.hardcover_id.is_some())
        .count();
    let with_openlibrary_id = summaries
        .iter()
        .filter(|author| author.openlibrary_id.is_some())
        .count();

    debug!(
        num_authors = summaries.len(),
        with_hardcover_id, with_openlibrary_id, "Author summaries requested"
    );

    Ok(Json(summaries))
}
