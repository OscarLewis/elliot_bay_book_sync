/// Module for editing metadata of books.
///
pub(crate) mod edit_patch;
pub(crate) mod reconcile_metadata_with_slug;
pub(crate) mod replace_cover_img;

use crate::{
    AppState,
    api::book_info::BookInfoResponse,
    error::AppError,
    library::{polish::ebook_polish_replace_cover_handler, upload::upload_book_handler},
    metadata::editing::{
        edit_patch::Patch,
        reconcile_metadata_with_slug::reconcile_book_with_hc_handler,
        replace_cover_img::{set_cover_from_url_handler, upload_cover_img_handler},
    },
};
use axum::{
    Json, Router,
    extract::{self, DefaultBodyLimit},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{patch, post},
};
use mongodb::bson::{DateTime, Document, doc, oid::ObjectId};
use serde::Deserialize;

pub(crate) fn editing_routes(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/books/{id}/metadata", patch(edit_metadata_handler))
        .route(
            "/books/{id}/reconcile",
            post(reconcile_book_with_hc_handler),
        )
        .merge(upload_routes(state.clone()))
        .with_state(state)
}

pub(crate) fn upload_routes(state: AppState) -> Router<AppState> {
    Router::new()
        .route(
            "/books/{id}/cover/upload",
            post(upload_cover_img_handler).layer(DefaultBodyLimit::max(10 * 1024 * 1024)),
        )
        .route(
            "/books/{id}/cover/url",
            post(set_cover_from_url_handler).layer(DefaultBodyLimit::max(10 * 1024 * 1024)),
        )
        .route(
            "/books/{book_id}/cover/polish",
            post(ebook_polish_replace_cover_handler),
        )
        .route(
            "/books/upload",
            post(upload_book_handler)
                // ebooks with lots of images can be large
                .layer(DefaultBodyLimit::max(200 * 1024 * 1024)),
        )
        .with_state(state)
}

#[axum::debug_handler]
/// `PATCH /books/{id}/metadata`
///
/// Partially updates a book's metadata. Per field:
/// - omitted    -> left unchanged
/// - `null`/""  -> cleared
/// - a value    -> set
///
/// Responds with the updated book.
pub async fn edit_metadata_handler(
    extract::State(state): extract::State<AppState>,
    extract::Path(id): extract::Path<String>,
    extract::Json(update): extract::Json<BookMetadataUpdate>,
) -> Result<Response, AppError> {
    let Ok(id) = ObjectId::parse_str(&id) else {
        return Ok((StatusCode::BAD_REQUEST, "invalid book id").into_response());
    };

    let update = update.clean();

    if let Patch::Set(pos) = update.series_position {
        if !pos.is_finite() || pos < 0.0 {
            return Ok((
                StatusCode::UNPROCESSABLE_ENTITY,
                "series_position must be a non-negative number",
            )
                .into_response());
        }
    }

    let books = &state.mongodb.books;

    if !books.update_metadata(id, update).await? {
        return Ok(StatusCode::NOT_FOUND.into_response());
    }

    // Return the fresh document so the client doesn't need a second request.
    match books.find_by_id(id).await? {
        Some(book) => Ok(Json(BookInfoResponse::from(book)).into_response()),
        None => Ok(StatusCode::NOT_FOUND.into_response()), // deleted between calls
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BookMetadataUpdate {
    pub title: Patch<String>,
    pub author: Patch<String>,
    pub series_name: Patch<String>,
    pub series_position: Patch<f64>,
    pub description: Patch<String>,
    #[serde(default)]
    pub hardcover_slug: Patch<String>,
    #[serde(default)]
    pub hardcover_id: Patch<i64>,
    #[serde(default)]
    pub openlibrary_work: Patch<String>,
}

impl BookMetadataUpdate {
    /// Trims string fields; blank ones become `Patch::Clear`.
    /// `series_position` passes through unchanged via `..self`.
    pub fn clean(self) -> Self {
        Self {
            title: self.title.trimmed(),
            author: self.author.trimmed(),
            series_name: self.series_name.trimmed(),
            description: self.description.trimmed(),
            hardcover_slug: self.hardcover_slug.trimmed(),
            openlibrary_work: self.openlibrary_work.trimmed(),
            ..self
        }
    }

    /// Builds the Mongo update document:
    /// `{ "$set": { modified_at, ...}, "$unset": { ... } }`
    ///
    /// `modified_at` is always bumped so sync sees the edit, which also
    /// keeps `$set` non-empty (Mongo rejects empty operators).
    pub fn into_mongo_update(self) -> Document {
        let mut set = doc! { "modified_at": DateTime::now() };
        let mut unset = Document::new();

        // Keep -> untouched, Set -> `set`, Clear -> `unset`.
        // Keys must match the `Book` field names.
        self.title.apply("title", &mut set, &mut unset);
        self.author.apply("author", &mut set, &mut unset);
        self.series_name.apply("series_name", &mut set, &mut unset);
        self.series_position
            .apply("series_position", &mut set, &mut unset);
        self.description.apply("description", &mut set, &mut unset);
        self.hardcover_slug
            .apply("hardcover_slug", &mut set, &mut unset);
        self.hardcover_id
            .apply("hardcover_id", &mut set, &mut unset);
        self.openlibrary_work
            .apply("openlibrary_work", &mut set, &mut unset);

        let mut update = doc! { "$set": set };

        // Only add `$unset` if non-empty (Mongo rejects an empty one).
        if !unset.is_empty() {
            update.insert("$unset", unset);
        }

        update
    }
}
