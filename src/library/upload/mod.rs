use crate::{AppState, library::kepubify::run_kepubify, scan::scanner::run_library_scan};
use axum::{
    body::Bytes,
    extract::{self, Multipart, multipart::MultipartError},
    http::StatusCode,
};
use mongodb::bson::oid::ObjectId;
use std::{
    io,
    path::{Path, PathBuf},
};
use tracing::{error, info, warn};

/// Saves an uploaded epub into the library, converting it first if `kepubify` is set.
/// Returns the final path of the saved book.
async fn save_book(
    state: &AppState,
    file_name: &str,
    bytes: Bytes,
    kepubify: bool,
) -> io::Result<PathBuf> {
    // Hidden staging dir on the same filesystem, so the final rename is atomic
    let staging = state
        .config
        .library_path
        .join(format!(".upload-{}", ObjectId::new()));
    tokio::fs::create_dir(&staging).await?;

    let result = stage_and_install(state, &staging, file_name, bytes, kepubify).await;

    // Clean up whether or not the install succeeded
    if let Err(err) = tokio::fs::remove_dir_all(&staging).await {
        warn!(%err, path = %staging.display(), "Failed to remove staging dir");
    }

    result
}

/// Writes the upload to `staging`, optionally converts it, then moves it into the library.
async fn stage_and_install(
    state: &AppState,
    staging: &Path,
    file_name: &str,
    bytes: Bytes,
    kepubify: bool,
) -> io::Result<PathBuf> {
    let source = staging.join(file_name);
    tokio::fs::write(&source, &bytes).await?;

    // Never convert a file that is already a kepub
    let lower = file_name.to_ascii_lowercase();
    let is_kepub = lower.ends_with(".kepub") || lower.ends_with(".kepub.epub");

    // Pick which staged file to install, and under what name
    let (staged, final_name) = match &state.kepubify_path {
        Some(binary) if kepubify && !is_kepub => {
            // The handler has already checked for the ".epub" suffix
            let stem = &file_name[..file_name.len() - ".epub".len()];
            let converted = staging.join(format!("{}.kepub", ObjectId::new()));

            run_kepubify(binary, &source, &converted)
                .await
                .map_err(io::Error::other)?;

            (converted, format!("{stem}.kepub"))
        }
        _ => (source, file_name.to_owned()),
    };

    // Refuse to overwrite an existing book
    let target = state.config.library_path.join(final_name);
    if tokio::fs::try_exists(&target).await? {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    tokio::fs::rename(&staged, &target).await?;

    Ok(target)
}

/// Uploads a book to the library and starts a scan.
///
/// Multipart fields: `file` (required) and `kepubify` (optional checkbox).
pub(crate) async fn upload_book_handler(
    extract::State(state): extract::State<AppState>,
    mut multipart: Multipart,
) -> Result<StatusCode, (StatusCode, String)> {
    let bad_multipart = |e: MultipartError| (e.status(), e.body_text());
    let bad_request = |msg: &str| (StatusCode::BAD_REQUEST, msg.to_string());

    let mut upload = None;
    let mut wants_kepub = false;

    // Read every field, since `kepubify` may come after `file`
    while let Some(field) = multipart.next_field().await.map_err(bad_multipart)? {
        match field.name() {
            Some("file") => {
                // Keep only the final component to block path traversal
                let name = field
                    .file_name()
                    .and_then(|n| Path::new(n).file_name())
                    .and_then(|n| n.to_str())
                    .map(str::to_owned);
                let bytes = field.bytes().await.map_err(bad_multipart)?;
                upload = Some((name, bytes));
            }
            Some("kepubify") => {
                // HTML checkboxes send "on" when ticked
                let value = field.text().await.map_err(bad_multipart)?;
                wants_kepub = matches!(value.as_str(), "on" | "true" | "1");
            }
            _ => {}
        }
    }

    let Some((Some(file_name), bytes)) = upload else {
        return Err(bad_request("missing file or file name"));
    };

    // Reject hidden files and anything that isn't an epub or kepub
    let lower = file_name.to_ascii_lowercase();
    if file_name.starts_with('.') || !(lower.ends_with(".epub") || lower.ends_with(".kepub")) {
        return Err(bad_request("only .epub and .kepub files are accepted"));
    }

    // Fail early if conversion was requested but isn't possible
    if wants_kepub && state.kepubify_path.is_none() {
        return Err(bad_request("kepubify is not available"));
    }

    // Own task, so a dropped request can't abandon the save or skip the scan
    let task = tokio::spawn(async move {
        let library = state.config.library_path.clone();
        let path = save_book(&state, &file_name, bytes, wants_kepub).await?;
        info!(path = %path.display(), "Saved uploaded book");

        // The book is saved at this point, so a scan failure is only logged
        match state.mongodb.scans.start().await {
            Ok(scan_id) => {
                tokio::spawn(run_library_scan(
                    state.clone(),
                    state.mongodb.clone(),
                    scan_id.clone(),
                    state.config.library_path.clone(),
                ));
            }
            Err(err) => error!(?err, "Failed to start scan after upload"),
        }

        Ok::<_, io::Error>(())
    });

    // Map the task outcome to an HTTP response
    match task.await {
        Ok(Ok(())) => Ok(StatusCode::CREATED),
        Ok(Err(err)) if err.kind() == io::ErrorKind::AlreadyExists => Err((
            StatusCode::CONFLICT,
            "a book with that file name already exists".to_string(),
        )),
        Ok(Err(err)) => {
            error!(%err, "Failed to save uploaded book");
            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                "failed to save book".to_string(),
            ))
        }
        Err(err) => {
            error!(%err, "Upload task failed");
            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                "failed to save book".to_string(),
            ))
        }
    }
}
