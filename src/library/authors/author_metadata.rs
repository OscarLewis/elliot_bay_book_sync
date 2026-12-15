use crate::{
    AppState,
    api::auth,
    error::AppError,
    library::{authors::AuthorImage, book::Book},
    metadata::{authors_by_pk_query, editing::edit_patch::Patch},
};
use axum::{Json, extract};
use mongodb::bson::{DateTime, Document, doc, oid::ObjectId};
use reqwest::StatusCode;
use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};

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
        if let Some(hardcover_res) = authors_by_pk_query(token, hardcover_id as u64).await? {
            author.hardcover_description = hardcover_res.bio;
            author.hardcover_slug = hardcover_res.slug;
            author.hardcover_image = hardcover_res.image.map(|image| AuthorImage {
                id: image.id,
                url: image.url,
                width: image.width,
                height: image.height,
            });
        } else {
            debug!("Author not found on Hardcover");
        }
    }

    if let Some(openlibrary_id) = author.openlibrary_id.as_deref() {
        match state.openlibrary_client.author(openlibrary_id).await {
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
    let authors = state.mongodb.authors.fetch_info().await?;

    for author in authors {
        let Ok(author_id) = ObjectId::parse_str(&author.id) else {
            continue;
        };

        update_author_metadata(state.clone(), author_id).await?;
    }

    Ok(StatusCode::NO_CONTENT)
}
