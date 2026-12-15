use axum::{Json, extract};
use chrono::{DateTime, Utc};
use mongodb::bson::oid::ObjectId;
use mongodb::bson::{Document, doc};
use serde::{Deserialize, Serialize};
use tracing::{debug, info};
mod author_metadata;
use crate::database::bson_chrono_datetime::bson_chrono_datetime;
use crate::metadata::editing::edit_patch::Patch;
use crate::{AppState, error::AppError, library::book::Book};
pub use author_metadata::{update_all_authors_metadata_handler, update_author_metadata_handler};

/// One author and all of their books.
#[derive(Debug, Clone, Deserialize)]
pub struct AuthorBooks {
    #[serde(rename = "_id")]
    pub name: String,
    pub hardcover_author_id: Option<u64>,
    pub openlibrary_author_id: Option<String>,
    pub books: Vec<Book>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct AuthorImage {
    pub url: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub id: i64,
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
    #[serde(default)]
    pub hardcover_image: Option<AuthorImage>,
    pub openlibrary_id: Option<String>,
    pub openlibrary_description: Option<String>,
    pub wikipedia_link: Option<String>,
    pub wikidata_link: Option<String>,
    pub book_ids: Option<Vec<ObjectId>>,
    #[serde(default)]
    pub has_metadata: bool,
    #[serde(default, with = "bson_chrono_datetime")]
    pub modified_at: DateTime<Utc>,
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
            hardcover_image: None,
            openlibrary_id: authored.openlibrary_author_id,
            openlibrary_description: None,
            wikipedia_link: None,
            wikidata_link: None,
            book_ids: Some(authored.books.iter().filter_map(|book| book.id).collect()),
            has_metadata: false,
            modified_at: Utc::now(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AuthorMetadataUpdate {
    pub full_name: Patch<String>,
    pub first_name: Patch<String>,
    pub last_name: Patch<String>,
    pub hardcover_slug: Patch<String>,
    pub hardcover_id: Patch<i64>,
    pub hardcover_description: Patch<String>,
    pub openlibrary_id: Patch<String>,
    pub openlibrary_description: Patch<String>,
    pub wikipedia_link: Patch<String>,
    pub wikidata_link: Patch<String>,
}

impl AuthorMetadataUpdate {
    /// Trims string fields; blank ones become `Patch::Clear`.
    pub fn clean(self) -> Self {
        Self {
            full_name: self.full_name.trimmed(),
            first_name: self.first_name.trimmed(),
            last_name: self.last_name.trimmed(),
            hardcover_slug: self.hardcover_slug.trimmed(),
            hardcover_description: self.hardcover_description.trimmed(),
            openlibrary_id: self.openlibrary_id.trimmed(),
            openlibrary_description: self.openlibrary_description.trimmed(),
            wikipedia_link: self.wikipedia_link.trimmed(),
            wikidata_link: self.wikidata_link.trimmed(),
            ..self
        }
    }

    /// Builds the Mongo update document.
    pub fn into_mongo_update(self) -> Document {
        let mut set = doc! { "modified_at": mongodb::bson::DateTime::now() };
        let mut unset = Document::new();

        self.full_name.apply("full_name", &mut set, &mut unset);
        self.first_name.apply("first_name", &mut set, &mut unset);
        self.last_name.apply("last_name", &mut set, &mut unset);
        self.hardcover_slug
            .apply("hardcover_slug", &mut set, &mut unset);
        self.hardcover_id
            .apply("hardcover_id", &mut set, &mut unset);
        self.hardcover_description
            .apply("hardcover_description", &mut set, &mut unset);
        self.openlibrary_id
            .apply("openlibrary_id", &mut set, &mut unset);
        self.openlibrary_description
            .apply("openlibrary_description", &mut set, &mut unset);
        self.wikipedia_link
            .apply("wikipedia_link", &mut set, &mut unset);
        self.wikidata_link
            .apply("wikidata_link", &mut set, &mut unset);

        let mut update = doc! { "$set": set };

        if !unset.is_empty() {
            update.insert("$unset", unset);
        }

        update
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
    pub hardcover_image: Option<AuthorImage>,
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
