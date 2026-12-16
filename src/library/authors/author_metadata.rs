use crate::{
    AppState,
    api::auth,
    error::AppError,
    library::{
        authors::{Author, AuthorImage},
        book::Book,
    },
    metadata::{HardcoverAuthor, authors_by_ids_query, editing::edit_patch::Patch},
};
use axum::{Json, extract};
use mongodb::bson::{DateTime, Document, doc, oid::ObjectId};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, time::Duration};
use tracing::{debug, error, info, warn};

/// Authors per Hardcover request.
const HARDCOVER_BATCH: usize = 50;

fn apply_hardcover(author: &mut Author, res: HardcoverAuthor) {
    author.hardcover_description = res.bio;
    author.hardcover_slug = res.slug;
    author.hardcover_image = res.image.map(|image| AuthorImage {
        id: image.id,
        url: image.url,
        width: image.width,
        height: image.height,
    });
}

/// Open Library + Wikidata step. Never fails: errors are logged so the
/// Hardcover data already applied isn't lost.
async fn apply_openlibrary(state: &AppState, author: &mut Author) {
    let Some(openlibrary_id) = author.openlibrary_id.clone() else {
        return;
    };

    match state.openlibrary_client.author(&openlibrary_id).await {
        Ok(Some(ol)) => {
            author.openlibrary_description = ol.bio_text().map(str::to_owned);

            let mut wiki = ol.wikipedia_url();
            if wiki.is_none() {
                if let Some(qid) = ol.remote_ids.wikidata.as_deref() {
                    wiki = state
                        .openlibrary_client
                        .wikipedia_from_wikidata(qid)
                        .await
                        .unwrap_or_else(|e| {
                            warn!("Wikidata lookup failed: {e}");
                            None
                        });
                }
            }
            author.wikipedia_link = wiki.or(author.wikipedia_link.take());
            author.wikidata_link = ol.wikidata_url().or(author.wikidata_link.take());

            // If the author was merged, store the canonical id going forward.
            author.openlibrary_id = Some(ol.olid().to_string());
        }
        Ok(None) => debug!("Author not found on OpenLibrary"),
        Err(e) => warn!("OpenLibrary lookup failed: {e}"),
    }
}

pub async fn update_author_metadata(state: AppState, author_id: ObjectId) -> Result<(), AppError> {
    let mut author = state
        .mongodb
        .authors
        .find_by_id(author_id)
        .await?
        .ok_or_else(|| AppError::NotFound("author not found".to_string()))?;
    let Some(token) = state.hardcover_api_token.as_deref() else {
        return Err(AppError::Internal(
            "Hardcover API token not set".to_string(),
        ));
    };

    if let Some(hardcover_id) = author.hardcover_id {
        match authors_by_ids_query(token, &[hardcover_id])
            .await?
            .remove(&hardcover_id)
        {
            Some(res) => apply_hardcover(&mut author, res),
            None => debug!("Author not found on Hardcover"),
        }
    }

    apply_openlibrary(&state, &mut author).await;

    state.mongodb.authors.update(&author).await?;

    Ok(())
}

pub async fn update_author_metadata_handler(
    extract::State(state): extract::State<AppState>,
    extract::Path(author_id): extract::Path<String>,
) -> Result<StatusCode, AppError> {
    let author_id = ObjectId::parse_str(&author_id).map_err(|_| AppError::InvalidObjectId)?;
    update_author_metadata(state, author_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn update_all_authors_metadata_handler(
    extract::State(state): extract::State<AppState>,
) -> Result<StatusCode, AppError> {
    let Some(token) = state.hardcover_api_token.clone() else {
        return Err(AppError::Internal(
            "Hardcover API token not set".to_string(),
        ));
    };
    let infos = state.mongodb.authors.fetch_info().await?;

    // Runs in the background: Open Library/Wikidata are per-author calls,
    // so a big library takes minutes.
    tokio::spawn(async move {
        let total = infos.len();
        let mut failed = 0usize;

        for chunk in infos.chunks(HARDCOVER_BATCH) {
            // Load the full author documents for this chunk.
            let mut authors = Vec::with_capacity(chunk.len());
            for info in chunk {
                let Ok(oid) = ObjectId::parse_str(&info.id) else {
                    continue;
                };
                match state.mongodb.authors.find_by_id(oid).await {
                    Ok(Some(a)) => authors.push(a),
                    Ok(None) => {}
                    Err(e) => {
                        failed += 1;
                        error!("load author {} failed: {e}", info.id);
                    }
                }
            }

            // One Hardcover request for the whole chunk.
            let ids: Vec<i64> = authors.iter().filter_map(|a| a.hardcover_id).collect();
            let mut hardcover: HashMap<i64, HardcoverAuthor> = if ids.is_empty() {
                HashMap::new()
            } else {
                match authors_by_ids_query(&token, &ids).await {
                    Ok(m) => m,
                    Err(e) => {
                        // Still refresh the other sources for this chunk.
                        error!("Hardcover batch failed: {e}");
                        HashMap::new()
                    }
                }
            };

            for mut author in authors {
                if let Some(res) = author.hardcover_id.and_then(|id| hardcover.remove(&id)) {
                    apply_hardcover(&mut author, res);
                }

                apply_openlibrary(&state, &mut author).await;

                if let Err(e) = state.mongodb.authors.update(&author).await {
                    failed += 1;
                    error!("save author {:?} failed: {e}", author.id);
                }

                // Be polite to Open Library / Wikidata.
                tokio::time::sleep(Duration::from_millis(200)).await;
            }

            // Breathing room for Hardcover between batches.
            tokio::time::sleep(Duration::from_secs(2)).await;
        }

        info!("author metadata refresh done: {failed} failures out of {total} authors");
    });

    Ok(StatusCode::ACCEPTED)
}

/// Starts a background refresh of every author's metadata.
/// Returns once the task is spawned, not when the refresh finishes.
pub async fn spawn_authors_metadata_refresh(state: AppState) -> Result<(), AppError> {
    let Some(token) = state.hardcover_api_token.clone() else {
        return Err(AppError::Internal(
            "Hardcover API token not set".to_string(),
        ));
    };
    let infos = state.mongodb.authors.fetch_info().await?;

    // Runs in the background: Open Library/Wikidata are per-author calls,
    // so a big library takes minutes.
    tokio::spawn(async move {
        let total = infos.len();
        let mut failed = 0usize;

        for chunk in infos.chunks(HARDCOVER_BATCH) {
            // Load the full author documents for this chunk.
            let mut authors = Vec::with_capacity(chunk.len());
            for info in chunk {
                let Ok(oid) = ObjectId::parse_str(&info.id) else {
                    continue;
                };
                match state.mongodb.authors.find_by_id(oid).await {
                    Ok(Some(a)) => authors.push(a),
                    Ok(None) => {}
                    Err(e) => {
                        failed += 1;
                        error!("load author {} failed: {e}", info.id);
                    }
                }
            }

            // One Hardcover request for the whole chunk.
            let ids: Vec<i64> = authors.iter().filter_map(|a| a.hardcover_id).collect();
            let mut hardcover: HashMap<i64, HardcoverAuthor> = if ids.is_empty() {
                HashMap::new()
            } else {
                match authors_by_ids_query(&token, &ids).await {
                    Ok(m) => m,
                    Err(e) => {
                        // Still refresh the other sources for this chunk.
                        error!("Hardcover batch failed: {e}");
                        HashMap::new()
                    }
                }
            };

            for mut author in authors {
                if let Some(res) = author.hardcover_id.and_then(|id| hardcover.remove(&id)) {
                    apply_hardcover(&mut author, res);
                }

                apply_openlibrary(&state, &mut author).await;

                if let Err(e) = state.mongodb.authors.update(&author).await {
                    failed += 1;
                    error!("save author {:?} failed: {e}", author.id);
                }

                // Be polite to Open Library / Wikidata.
                tokio::time::sleep(Duration::from_millis(200)).await;
            }

            // Breathing room for Hardcover between batches.
            tokio::time::sleep(Duration::from_secs(2)).await;
        }

        info!("author metadata refresh done: {failed} failures out of {total} authors");
    });

    Ok(())
}
