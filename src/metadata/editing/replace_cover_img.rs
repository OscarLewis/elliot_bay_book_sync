use std::{path::Path, time::Duration};

use crate::{
    AppState,
    error::AppError,
    library::{
        book,
        polish::{PolishCoverError, replace_book_cover},
    },
    metadata::{
        self, editing::edit_patch::Patch, epub::parse::parse_metadata_ebook,
        hardcover::graphql::book_by_pk_query,
    },
};
use axum::{
    Json, Router,
    extract::{self, DefaultBodyLimit, Multipart},
    http::StatusCode,
    routing::post,
};
use image::{DynamicImage, ImageFormat};
use mongodb::bson::oid::ObjectId;
use serde::Deserialize;
use tracing::{debug, error, info};

const MAX_COVER_BYTES: usize = 10 * 1024 * 1024;
const ALLOWED_HOSTS: [&str; 3] = ["archive.org", "hardcover.app", "openlibrary.org"];

#[axum::debug_handler]
pub(crate) async fn upload_cover_img_handler(
    extract::State(state): extract::State<AppState>,
    extract::Path(id): extract::Path<String>,
    mut multipart: Multipart,
) -> Result<StatusCode, AppError> {
    let bad_request =
        |e: axum::extract::multipart::MultipartError| AppError::BadRequest(e.to_string());

    let book_id = ObjectId::parse_str(&id).map_err(|_| AppError::InvalidObjectId)?;

    // Find the field named "file"; ignore anything else in the form.
    let mut upload = None;

    while let Some(field) = multipart.next_field().await.map_err(bad_request)? {
        if field.name() != Some("file") {
            continue;
        }

        let file_name = field.file_name().map(str::to_owned);
        let content_type = field.content_type().map(str::to_owned);
        let bytes = field.bytes().await.map_err(bad_request)?;

        info!(
            ?file_name,
            ?content_type,
            size_bytes = bytes.len(),
            %book_id,
            "Received cover upload"
        );

        upload = Some(bytes);
        break;
    }

    let Some(bytes) = upload else {
        return Err(AppError::BadRequest(
            "missing multipart field \"file\"".to_string(),
        ));
    };

    // load_from_memory sniffs the format, so jpeg/png/etc. all work.
    let image = image::load_from_memory(&bytes).map_err(AppError::Image)?;

    save_cover(&state, book_id, image).await.map_err(|e| {
        error!(?e, %book_id, "Failed to save uploaded cover");
        AppError::Internal("failed to save cover image".to_string())
    })?;

    if let Some(ebook_polish) = state.ebook_polish_path.clone() {
        let book = state
            .mongodb
            .books
            .find_by_id(book_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("book {book_id} not found")))?;

        let image_path = book
            .image_path
            .as_deref()
            .map(Path::new)
            .ok_or(PolishCoverError::NoCover)?;

        replace_book_cover(
            &state.mongodb.books,
            book_id,
            ebook_polish,
            &book.path,
            image_path,
        )
        .await?;
    }

    Ok(StatusCode::NO_CONTENT)
}

/// Encodes `image` as WebP in `image_dir` and points the book at it.
async fn save_cover(
    state: &AppState,
    book_id: ObjectId,
    image: DynamicImage,
) -> Result<(), AppError> {
    let image_path = state.config.image_dir.join(format!("{book_id}.webp"));

    // Write the file first so the DB never points at a missing image.
    image.save_with_format(&image_path, ImageFormat::WebP)?;

    let matched = state
        .mongodb
        .books
        .set_image(book_id, &image_path.to_string_lossy())
        .await?;

    if !matched {
        // Book was deleted mid-flight; don't leave an orphaned file.
        let _ = tokio::fs::remove_file(&image_path).await;
        return Err(AppError::InvalidObjectId); // or a NotFound variant
    }

    Ok(())
}

#[derive(Deserialize)]
pub(crate) struct CoverUrlRequest {
    url: String,
}

/// True for the allowed domains and their subdomains.
fn is_allowed_url(url: &reqwest::Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(|host| {
            ALLOWED_HOSTS.iter().any(|allowed| {
                host == *allowed
                    || host
                        .strip_suffix(allowed)
                        .is_some_and(|prefix| prefix.ends_with('.'))
            })
        })
}

#[axum::debug_handler]
pub(crate) async fn set_cover_from_url_handler(
    extract::State(state): extract::State<AppState>,
    extract::Path(id): extract::Path<String>,
    Json(request): Json<CoverUrlRequest>,
) -> Result<StatusCode, AppError> {
    let book_id = ObjectId::parse_str(&id).map_err(|_| AppError::InvalidObjectId)?;

    let url = reqwest::Url::parse(&request.url)
        .map_err(|e| AppError::BadRequest(format!("invalid url: {e}")))?;

    if !is_allowed_url(&url) {
        return Err(AppError::BadRequest(
            "url must be from archive.org or hardcover.app".to_string(),
        ));
    }

    debug!(
        book_id = id,
        %url, "Attempting to set cover for book from URL"
    );

    let bytes = download_capped(&state.req_client, url).await?;

    // Decoding is the real check that this is an image.
    // Content-Type headers can be missing or wrong.
    let image = image::load_from_memory(&bytes)
        .map_err(|e| AppError::BadRequest(format!("url did not return a valid image: {e}")))?;

    save_cover(&state, book_id, image).await.map_err(|e| {
        error!(?e, %book_id, "Failed to save cover from url");
        AppError::Internal("failed to save cover image".to_string())
    })?;

    if let Some(ebook_polish) = state.ebook_polish_path.clone() {
        let book = state
            .mongodb
            .books
            .find_by_id(book_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("book {book_id} not found")))?;

        let image_path = book
            .image_path
            .as_deref()
            .map(Path::new)
            .ok_or(PolishCoverError::NoCover)?;

        replace_book_cover(
            &state.mongodb.books,
            book_id,
            ebook_polish,
            &book.path,
            image_path,
        )
        .await?;
    }

    info!(%book_id, size_bytes = bytes.len(), "Replaced cover from url");

    Ok(StatusCode::NO_CONTENT)
}

/// Fetches `url`, giving up if the body exceeds `MAX_COVER_BYTES`.
async fn download_capped(client: &reqwest::Client, url: reqwest::Url) -> Result<Vec<u8>, AppError> {
    let fetch_failed =
        |e: reqwest::Error| AppError::BadRequest(format!("failed to fetch image: {e}"));

    let too_large = || AppError::BadRequest("image is too large".to_string());

    let mut response = client
        .get(url)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(fetch_failed)?;

    // Reject early if the server declares an oversized body.
    if response
        .content_length()
        .is_some_and(|len| len > MAX_COVER_BYTES as u64)
    {
        return Err(too_large());
    }

    if !is_allowed_url(response.url()) {
        return Err(AppError::BadRequest(
            "url redirected to a disallowed host".to_string(),
        ));
    }

    // Content-Length can be absent, so enforce the cap while reading too.
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(fetch_failed)? {
        if bytes.len() + chunk.len() > MAX_COVER_BYTES {
            return Err(too_large());
        }
        bytes.extend_from_slice(&chunk);
    }

    Ok(bytes)
}
