use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{AppState, database::BookRepository, error::AppError};
use axum::extract;
use chrono::{DateTime, Utc};
use mongodb::bson::oid::ObjectId;
use reqwest::StatusCode;
use subprocess::{Exec, Redirection};
use tracing::{Instrument, Span, debug, info, instrument, warn};

#[derive(Debug, thiserror::Error)]
pub enum KepubifyError {
    #[error("kepubify is not available on this server")]
    Unavailable,
    #[error("book not found")]
    NotFound,
    #[error("book is not a plain .epub file")]
    NotEpub,
    #[error("target file already exists: {0}")]
    TargetExists(PathBuf),
    #[error("kepubify failed: {0}")]
    Conversion(String),
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Task(#[from] tokio::task::JoinError),
    #[error("database error: {0}")]
    Database(Box<AppError>),
}

fn db_err(err: AppError) -> KepubifyError {
    KepubifyError::Database(Box::new(err))
}

fn target_path(source: &Path) -> Option<PathBuf> {
    let is_epub = source.extension()?.eq_ignore_ascii_case("epub");
    let stem = Path::new(source.file_stem()?);
    let is_kepub = stem
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("kepub"));

    // Book.epub -> Book.kepub
    (is_epub && !is_kepub).then(|| source.with_extension("kepub"))
}

/// Converts a book to kepub on its own task, so a dropped request
/// can't abandon it halfway through.
pub async fn kepubify_book(
    books: BookRepository,
    kepubify: Arc<Path>,
    id: ObjectId,
) -> Result<PathBuf, KepubifyError> {
    tokio::spawn(convert(books, kepubify, id).instrument(Span::current())).await?
}

pub(crate) async fn run_kepubify(
    kepubify: &Path,
    source: &Path,
    output: &Path,
) -> Result<(), KepubifyError> {
    let exec = Exec::cmd(kepubify)
        .arg("-o")
        .arg(output)
        .arg(source)
        .stderr(Redirection::Merge);

    debug!(binary = %kepubify.display(), output = %output.display(), "Running kepubify");

    // subprocess blocks, so keep it off the async workers
    let result = tokio::task::spawn_blocking(move || exec.capture()).await??;
    if !result.success() {
        return Err(KepubifyError::Conversion(result.stdout_str()));
    }
    debug!(output = %result.stdout_str(), "kepubify finished");
    Ok(())
}

#[instrument(name = "kepubify", skip(books, kepubify, id), fields(book_id = %id), err)]
async fn convert(
    books: BookRepository,
    kepubify: Arc<Path>,
    id: ObjectId,
) -> Result<PathBuf, KepubifyError> {
    let book = books
        .find_by_id(id)
        .await
        .map_err(db_err)?
        .ok_or(KepubifyError::NotFound)?;

    let source = book.path.to_path_buf();
    let target = target_path(&source).ok_or(KepubifyError::NotEpub)?;
    if tokio::fs::try_exists(&target).await? {
        return Err(KepubifyError::TargetExists(target));
    }

    // Same directory as the target, so the rename stays on one filesystem
    let temp = source.with_file_name(format!(".{}.tmp.kepub.epub", ObjectId::new()));

    info!(source = %source.display(), target = %target.display(), "Starting kepub conversion");

    let result = install(&books, &kepubify, id, &source, &temp, &target).await;
    if result.is_err() {
        // Already gone if the rename happened
        if let Err(err) = tokio::fs::remove_file(&temp).await
            && err.kind() != io::ErrorKind::NotFound
        {
            warn!(%err, path = %temp.display(), "Failed to remove temp file");
        }
    }
    result?;

    match tokio::fs::remove_file(&source).await {
        Ok(()) => debug!(path = %source.display(), "Removed original epub"),
        Err(err) => warn!(%err, path = %source.display(), "Failed to remove original epub"),
    }

    info!(path = %target.display(), "Kepub conversion complete");
    Ok(target)
}

async fn install(
    books: &BookRepository,
    kepubify: &Path,
    id: ObjectId,
    source: &Path,
    temp: &Path,
    target: &Path,
) -> Result<(), KepubifyError> {
    run_kepubify(kepubify, source, temp).await?;

    let meta = tokio::fs::metadata(temp).await?;
    let modified: DateTime<Utc> = meta.modified()?.into();

    tokio::fs::rename(temp, target).await?;

    let updated = books
        .set_converted_file(id, target, meta.len() / 1024, modified)
        .await
        .map_err(db_err)
        .and_then(|found| found.then_some(()).ok_or(KepubifyError::NotFound));

    match &updated {
        Ok(()) => debug!("Database record updated"),
        Err(err) => {
            warn!(%err, "Database update failed, removing converted file");
            if let Err(err) = tokio::fs::remove_file(target).await {
                warn!(%err, path = %target.display(), "Failed to remove converted file");
            }
        }
    }
    updated
}

pub async fn kepubify_handler(
    extract::State(state): extract::State<AppState>,
    extract::Path(id): extract::Path<String>,
) -> Result<StatusCode, AppError> {
    let id = ObjectId::parse_str(&id).map_err(|_| AppError::InvalidObjectId)?;
    let kepubify = state
        .kepubify_path
        .clone()
        .ok_or(KepubifyError::Unavailable)?;

    kepubify_book(state.mongodb.books.clone(), kepubify, id).await?;
    Ok(StatusCode::OK)
}
