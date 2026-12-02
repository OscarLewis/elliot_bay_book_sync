use crate::{
    AppState,
    error::AppError,
    metadata::{
        self, editing::edit_patch::Patch, epub::parse::parse_metadata_ebook,
        hardcover::graphql::book_by_pk_query,
    },
};
use axum::{
    Json, Router,
    extract::{self},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::patch,
};
use chrono::Utc;
use mongodb::bson::{Bson, DateTime, Document, doc, oid::ObjectId};
use serde::{Deserialize, Deserializer};
use tracing::debug;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct BookReconcileForm {
    pub hardcover_id: Option<u64>,
}
#[axum::debug_handler]
pub async fn reconcile_book_with_hc(
    extract::State(state): extract::State<AppState>,
    extract::Path(id): extract::Path<String>,
    extract::Json(reconcile_form): extract::Json<BookReconcileForm>,
) -> Result<Response, AppError> {
    let Some(token) = state.hardcover_api_token.as_deref() else {
        return Err(AppError::Internal(
            "Hardcover API token not set".to_string(),
        ));
    };

    // Path is the local book id; the Hardcover id comes from the form.
    let book_id = ObjectId::parse_str(&id).map_err(|_| AppError::InvalidObjectId)?;

    let Some(hc_id) = reconcile_form.hardcover_id else {
        return Err(AppError::BadRequest("hardcover_id is required".to_string()));
    };

    let hc_book_id = i64::try_from(hc_id)
        .map_err(|_| AppError::BadRequest(format!("Invalid Hardcover id: {hc_id}")))?;

    let Some(result) = book_by_pk_query(token, hc_book_id).await? else {
        return Err(AppError::NotFound(format!("Hardcover book {hc_book_id}")));
    };

    let Some(mut book) = state.mongodb.books.find_by_id(book_id).await? else {
        return Err(AppError::NotFound(format!("Book not found: {book_id}")));
    };

    let before = book.clone();

    let featured = result.featured_book_series.as_ref();
    let series = featured.and_then(|fbs| fbs.series.as_ref());

    book.hardcover_id = Some(hc_id);
    book.hardcover_slug = result.slug;
    book.title = result.title;
    book.description = result.description;

    book.hardcover_series_id = series.map(|s| s.id as u64);
    book.series_name = series.map(|s| s.name.clone());
    book.series_position = featured.and_then(|fbs| fbs.position);

    book.hardcover_img_id = result.image.as_ref().map(|i| i.id as u64);
    book.hardcover_img_url = result.image.as_ref().and_then(|i| i.url.clone());

    book.author = result
        .contributions
        .iter()
        .filter(|c| {
            c.contribution.as_deref().map_or(true, |role| {
                role.is_empty() || role.eq_ignore_ascii_case("author")
            })
        })
        .find_map(|c| c.author.as_ref())
        .map(|a| a.name.clone());

    book.has_metadata = true;

    // TODO: apply reconcile_form overrides here (before the same_metadata check)

    if book.same_metadata(&before) {
        debug!(book_id = ?book_id, "Metadata unchanged, skipping update");
        return Ok(StatusCode::OK.into_response());
    }

    book.modified_at = Utc::now();
    state.mongodb.books.update(book_id, &book).await?;

    Ok(StatusCode::OK.into_response())
}
