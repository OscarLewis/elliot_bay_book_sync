use crate::{
    AppState,
    error::AppError,
    library::book::Book,
    metadata::{
        extract_images::extract_imgs_for_books,
        hardcover::graphql::{book_by_pk_query, book_by_slug_query},
    },
};
use axum::{
    extract::{self},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use chrono::Utc;
use mongodb::bson::{doc, oid::ObjectId};
use serde::Deserialize;
use tracing::debug;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct BookReconcileForm {
    pub hardcover_id: Option<i64>,
    pub hardcover_slug: Option<String>,
}

#[axum::debug_handler]
pub async fn reconcile_book_with_hc_handler(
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

    debug!(
        book_id = book_id.to_hex(),
        ?reconcile_form,
        "Reconciliation request received for book"
    );
    let book = match (
        reconcile_form.hardcover_id,
        reconcile_form.hardcover_slug.as_deref(),
    ) {
        (Some(hc_id), Some(slug)) => {
            let book = reconcile_book_with_hc_id(&state, book_id, hc_id).await?;

            if book.hardcover_slug.as_deref() != Some(slug) {
                return Err(AppError::BadRequest(format!(
                    "hardcover_id {hc_id} does not match hardcover_slug '{slug}'"
                )));
            }

            book
        }
        (Some(hc_id), None) => reconcile_book_with_hc_id(&state, book_id, hc_id).await?,
        (None, Some(slug)) => {
            reconcile_book_with_hc_slug(&state, book_id, &slug.to_string()).await?
        }
        (None, None) => {
            return Err(AppError::BadRequest(
                "hardcover_id or hardcover_slug is required".to_string(),
            ));
        }
    };

    state.mongodb.books.update(book_id, &book).await?;

    Ok(StatusCode::OK.into_response())
}

pub async fn reconcile_book_with_hc_id(
    state: &AppState,
    book_id: ObjectId,
    hardcover_id: i64,
) -> Result<Book, AppError> {
    let Some(token) = state.hardcover_api_token.as_deref() else {
        return Err(AppError::Internal(
            "Hardcover API token not set".to_string(),
        ));
    };

    let Some(result) = book_by_pk_query(token, hardcover_id).await? else {
        return Err(AppError::NotFound(format!("Hardcover book {hardcover_id}")));
    };

    let Some(mut book) = state.mongodb.books.find_by_id(book_id).await? else {
        return Err(AppError::NotFound(format!("Book not found: {book_id}")));
    };

    let before = book.clone();

    let featured = result.featured_book_series.as_ref();
    let series = featured.and_then(|fbs| fbs.series.as_ref());

    let hc_book_id = u64::try_from(hardcover_id)
        .map_err(|_| AppError::BadRequest(format!("Invalid Hardcover id: {hardcover_id}")))?;

    book.hardcover_id = Some(hc_book_id);
    book.hardcover_slug = result.slug;
    book.title = result.title;
    book.description = result.description;

    book.hardcover_series_id = series.map(|s| s.id as u64);
    book.series_name = series.map(|s| s.name.clone());
    book.series_position = featured.and_then(|fbs| fbs.position);

    book.hardcover_img_id = result.image.as_ref().map(|i| i.id as u64);
    book.hardcover_img_url = result.image.as_ref().and_then(|i| i.url.clone());
    // book.hardcover_author_id = result.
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

    book.hardcover_author_id = result
        .contributions
        .iter()
        .filter(|c| {
            c.contribution.as_deref().map_or(true, |role| {
                role.is_empty() || role.eq_ignore_ascii_case("author")
            })
        })
        .find_map(|c| c.author.as_ref())
        .and_then(|a| u64::try_from(a.id).ok());

    book.has_metadata = true;

    // TODO: apply reconcile_form overrides here (before the same_metadata check)

    if book.same_metadata(&before) && book.has_image {
        return Ok(before);
    }

    book.modified_at = Utc::now();

    let image_paths = extract_imgs_for_books(vec![book.clone()], state.clone(), true).await?;

    if let Some((_, path)) = image_paths.into_iter().next() {
        book.image_path = Some(path.to_string_lossy().into_owned());
        book.has_image = true;
    }

    let openlibrary_res = state
        .openlibrary_client
        .search(book.title.as_deref(), book.author.as_deref())
        .await?;

    let openlibrary_title = openlibrary_res.docs.first().map(|d| d.title.clone());
    let openlibrary_author_id = openlibrary_res.docs.first().map(|d| d.author_key.clone());
    let openlibrary_series_key = openlibrary_res.docs.first().map(|d| d.series_key.clone());
    book.openlibrary_series_id = openlibrary_series_key.and_then(|keys| keys.into_iter().next());

    book.openlibrary_work = openlibrary_res
        .docs
        .first()
        .map(|d| d.key.trim_start_matches("/works/").to_string());

    book.openlibrary_author_id = openlibrary_author_id.and_then(|keys| keys.into_iter().next());

    debug!(
        title = book.title,
        openlibrary_title = openlibrary_title,
        openlibrary_work = book.openlibrary_work,
        openlibrary_author_id = book.openlibrary_author_id,
        openlibrary_series_id = book.openlibrary_series_id,
        "OpenLibrary work found for book"
    );
    Ok(book)
}

pub async fn reconcile_book_with_hc_slug(
    state: &AppState,
    book_id: ObjectId,
    hardcover_slug: &String,
) -> Result<Book, AppError> {
    let Some(token) = state.hardcover_api_token.as_deref() else {
        return Err(AppError::Internal(
            "Hardcover API token not set".to_string(),
        ));
    };

    let Some(result) = book_by_slug_query(token, hardcover_slug).await? else {
        return Err(AppError::NotFound(format!(
            "Hardcover book {hardcover_slug}"
        )));
    };

    let Some(mut book) = state.mongodb.books.find_by_id(book_id).await? else {
        return Err(AppError::NotFound(format!("Book not found: {book_id}")));
    };

    let before = book.clone();

    let featured = result.featured_book_series.as_ref();
    let series = featured.and_then(|fbs| fbs.series.as_ref());
    let result_id = result.id;
    let hc_book_id = u64::try_from(result_id)
        .map_err(|_| AppError::BadRequest(format!("Invalid Hardcover id: {result_id}")))?;

    book.hardcover_id = Some(hc_book_id);
    book.hardcover_slug = Some(hardcover_slug.clone());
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

    if book.same_metadata(&before) && book.has_image {
        return Ok(before);
    }

    book.modified_at = Utc::now();

    let image_paths = extract_imgs_for_books(vec![book.clone()], state.clone(), true).await?;

    if let Some((_, path)) = image_paths.into_iter().next() {
        book.image_path = Some(path.to_string_lossy().into_owned());
        book.has_image = true;
    }

    let openlibrary_res = state
        .openlibrary_client
        .search(book.title.as_deref(), book.author.as_deref())
        .await?;

    book.openlibrary_work = openlibrary_res
        .docs
        .first()
        .map(|d| d.key.trim_start_matches("/works/").to_string());

    Ok(book)
}
