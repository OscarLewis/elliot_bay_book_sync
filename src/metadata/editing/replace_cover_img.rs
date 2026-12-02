use crate::{
    AppState,
    error::AppError,
    library::book,
    metadata::{
        self, editing::edit_patch::Patch, epub::parse::parse_metadata_ebook,
        hardcover::graphql::book_by_pk_query,
    },
};
use axum::{
    Router,
    extract::{self, DefaultBodyLimit, Multipart},
    http::StatusCode,
    routing::post,
};
use image::{DynamicImage, ImageFormat};
use mongodb::bson::oid::ObjectId;
use tracing::{error, info};

pub(crate) async fn replace_cover_img_with_hc(
    state: AppState,
    book_id: ObjectId,
) -> Result<(), AppError> {
    // TODO: Fetch and download the hardcover image from book.hardcover_img_url and replace the local cover image. Convert to webp if necessary.
    Ok(())
}

#[axum::debug_handler]
pub(crate) async fn upload_cover_img_handler(
    extract::State(state): extract::State<AppState>,
    extract::Path(id): extract::Path<String>,
    mut multipart: Multipart,
) -> Result<StatusCode, (StatusCode, String)> {
    let bad_request =
        |e: axum::extract::multipart::MultipartError| (StatusCode::BAD_REQUEST, e.to_string());

    let book_id = ObjectId::parse_str(&id)
        .map_err(|_| (StatusCode::BAD_REQUEST, format!("invalid book id: {id}")))?;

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
        return Err((
            StatusCode::BAD_REQUEST,
            "missing multipart field \"file\"".to_string(),
        ));
    };

    // load_from_memory sniffs the format, so jpeg/png/etc. all work.
    let image = image::load_from_memory(&bytes).map_err(|e| {
        (
            StatusCode::BAD_REQUEST,
            format!("invalid image upload: {e}"),
        )
    })?;

    save_cover(&state, book_id, image).await.map_err(|e| {
        error!(?e, %book_id, "Failed to save uploaded cover");
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "failed to save cover image".to_string(),
        )
    })?;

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
