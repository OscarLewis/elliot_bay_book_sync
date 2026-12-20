use std::{io, path::Path, sync::Arc};

use axum::extract;
use chrono::{DateTime, Utc};
use mongodb::bson::oid::ObjectId;
use reqwest::StatusCode;
use subprocess::Redirection;
use tracing::{debug, info, warn};

use crate::{AppState, database::BookRepository, error::AppError};

#[derive(Debug, thiserror::Error)]
pub enum PolishCoverError {
    #[error("ebook-polish is not available on this server")]
    Unavailable,
    #[error("book not found")]
    NotFound,
    #[error("book has no cover image")]
    NoCover,
    #[error("book format is not supported")]
    UnsupportedFormat,
    #[error("ebook-polish failed: {0}")]
    Polish(String),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Task(#[from] tokio::task::JoinError),
    #[error("database error: {0}")]
    Database(Box<AppError>),
    #[error("cover image processing failed: {0}")]
    Image(String),
}

pub(crate) async fn run_ebook_polish_replace_cover(
    ebook_polish: &Path,
    source: &Path,
    cover: &Path,
    output: &Path,
) -> Result<(), PolishCoverError> {
    let exec = subprocess::Exec::cmd(ebook_polish)
        .arg("-c")
        .arg(cover)
        .arg(source)
        .arg(output)
        .stderr(Redirection::Merge);

    debug!(
        binary = %ebook_polish.display(),
        source = %source.display(),
        cover = %cover.display(),
        output = %output.display(),
        "Running ebook-polish cover replace"
    );

    let result = tokio::task::spawn_blocking(move || exec.capture()).await??;

    if !result.success() {
        return Err(PolishCoverError::Polish(result.stdout_str()));
    }

    debug!(output = %result.stdout_str(), "ebook-polish cover replace finished");
    Ok(())
}

pub async fn replace_book_cover(
    books: &BookRepository,
    id: ObjectId,
    ebook_polish: Arc<Path>,
    book_path: &Path,
    cover_path: &Path,
) -> Result<(), PolishCoverError> {
    if !tokio::fs::try_exists(book_path).await? {
        return Err(PolishCoverError::NotFound);
    }

    if !tokio::fs::try_exists(cover_path).await? {
        return Err(PolishCoverError::NoCover);
    }

    let extension = book_path
        .extension()
        .ok_or(PolishCoverError::UnsupportedFormat)?;

    if !extension.eq_ignore_ascii_case("epub") && !extension.eq_ignore_ascii_case("kepub") {
        return Err(PolishCoverError::UnsupportedFormat);
    }

    let id = ObjectId::new();
    let temp = book_path.with_file_name(format!(".{id}.tmp.epub"));
    let temp_cover = cover_path.with_file_name(format!(".{id}.tmp.jpg"));

    let result = async {
        convert_cover(cover_path, &temp_cover).await?;

        run_ebook_polish_replace_cover(&ebook_polish, book_path, &temp_cover, &temp).await?;

        let meta = tokio::fs::metadata(&temp).await?;
        let modified: DateTime<Utc> = meta.modified()?.into();

        tokio::fs::rename(&temp, book_path).await?;

        books
            .update_file_info(id, meta.len() / 1024, modified)
            .await
            .map_err(|e| PolishCoverError::Database(Box::new(e)))?;

        Ok::<(), PolishCoverError>(())
    }
    .await;

    for path in [&temp, &temp_cover] {
        if let Err(err) = tokio::fs::remove_file(path).await
            && err.kind() != io::ErrorKind::NotFound
        {
            warn!(%err, path = %path.display(), "Failed to remove temporary file");
        }
    }

    result?;

    info!(
        path = %book_path.display(),
        "Book cover replaced successfully"
    );

    Ok(())
}

async fn convert_cover(cover: &Path, output: &Path) -> Result<(), PolishCoverError> {
    let cover = cover.to_path_buf();
    let output = output.to_path_buf();

    tokio::task::spawn_blocking(move || {
        let image = image::open(&cover).map_err(|err| PolishCoverError::Image(err.to_string()))?;

        image
            .save_with_format(output, image::ImageFormat::Jpeg)
            .map_err(|err| PolishCoverError::Image(err.to_string()))?;

        Ok(())
    })
    .await?
}

pub async fn ebook_polish_replace_cover_handler(
    extract::State(state): extract::State<AppState>,
    extract::Path(book_id): extract::Path<String>,
) -> Result<StatusCode, AppError> {
    let book_id = ObjectId::parse_str(&book_id).map_err(|_| AppError::InvalidObjectId)?;

    let book = state
        .mongodb
        .books
        .find_by_id(book_id)
        .await?
        .ok_or_else(|| AppError::NotFound(format!("book {book_id} not found")))?;

    let ebook_polish = state
        .ebook_polish_path
        .clone()
        .ok_or(PolishCoverError::Unavailable)?;

    let image_path = book
        .image_path
        .as_deref()
        .map(Path::new)
        .ok_or(PolishCoverError::NoCover)?;

    if !tokio::fs::try_exists(image_path).await? {
        return Err(PolishCoverError::NoCover.into());
    }

    replace_book_cover(
        &state.mongodb.books,
        book_id,
        ebook_polish,
        &book.path,
        image_path,
    )
    .await?;

    Ok(StatusCode::OK)
}

pub async fn ebook_polish_replace_all_covers_handler(
    extract::State(state): extract::State<AppState>,
) -> Result<StatusCode, AppError> {
    let books = state.mongodb.books.fetch_all().await?;

    let ebook_polish = state
        .ebook_polish_path
        .clone()
        .ok_or(PolishCoverError::Unavailable)?;

    for book in books {
        let book_id = book.id.ok_or(PolishCoverError::NotFound)?;
        let image_path = book
            .image_path
            .as_deref()
            .map(Path::new)
            .ok_or(PolishCoverError::NoCover)?;

        if !tokio::fs::try_exists(image_path).await? {
            return Err(PolishCoverError::NoCover.into());
        }

        replace_book_cover(
            &state.mongodb.books,
            book_id,
            ebook_polish.clone(),
            &book.path,
            image_path,
        )
        .await?;
    }
    Ok(StatusCode::OK)
}
