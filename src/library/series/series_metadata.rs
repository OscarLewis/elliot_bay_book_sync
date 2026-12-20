use super::Series;
use crate::{
    AppState,
    error::AppError,
    metadata::{HardcoverSeries, series_by_ids_query},
};
use axum::{extract, http::StatusCode};
use mongodb::bson::oid::ObjectId;
use std::{collections::HashMap, time::Duration};
use tracing::{debug, error, info};

/// Series per Hardcover request.
const HARDCOVER_BATCH: usize = 50;

fn apply_hardcover_series(series: &mut Series, hc: HardcoverSeries) {
    series.hardcover_slug = Some(hc.slug);
    series.hardcover_description = hc.description;
    series.series_books_count = hc.books_count;
    series.series_primary_books_count = hc.primary_books_count.unwrap_or(0);
    series.is_completed = hc.is_completed.unwrap_or(false);
    series.has_hc_metadata = true;
}

pub async fn update_series_metadata(state: AppState, series_id: ObjectId) -> Result<(), AppError> {
    debug!(%series_id, "Updating series metadata");

    let mut series = state
        .mongodb
        .series
        .find_by_id(series_id)
        .await?
        .ok_or_else(|| AppError::NotFound("series not found".to_string()))?;

    let Some(token) = state.hardcover_api_token.as_deref() else {
        return Err(AppError::Internal(
            "Hardcover API token not set".to_string(),
        ));
    };

    if let Some(hardcover_id) = series.hardcover_id {
        let hc_id = i64::try_from(hardcover_id).map_err(|_| AppError::InvalidId(hardcover_id))?;
        debug!(%series_id, hardcover_id, "Fetching series from Hardcover");

        match series_by_ids_query(token, &[hc_id]).await?.remove(&hc_id) {
            Some(res) => apply_hardcover_series(&mut series, res),
            None => debug!(%series_id, hardcover_id, "Series not found on Hardcover"),
        }
    } else {
        debug!(%series_id, "Series has no Hardcover id, skipping Hardcover lookup");
    }

    state.mongodb.series.update(&series).await?;

    debug!(%series_id, "Series metadata updated");

    Ok(())
}

pub async fn update_series_metadata_handler(
    extract::State(state): extract::State<AppState>,
    extract::Path(series_id): extract::Path<String>,
) -> Result<StatusCode, AppError> {
    let series_id = ObjectId::parse_str(&series_id).map_err(|_| AppError::InvalidObjectId)?;
    update_series_metadata(state, series_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Starts a background refresh of every series that has a Hardcover id.
/// Returns once the task is spawned, not when the refresh finishes.
pub async fn spawn_series_metadata_refresh(state: AppState) -> Result<(), AppError> {
    let Some(token) = state.hardcover_api_token.clone() else {
        return Err(AppError::Internal(
            "Hardcover API token not set".to_string(),
        ));
    };

    let targets = state.mongodb.series.fetch_hardcover_ids().await?;
    debug!(total = targets.len(), "Starting series metadata refresh");

    tokio::spawn(async move {
        let total = targets.len();
        let mut failed = 0usize;

        for chunk in targets.chunks(HARDCOVER_BATCH) {
            let ids: Vec<i64> = chunk
                .iter()
                .filter_map(|(_, hc)| i64::try_from(*hc).ok())
                .collect();

            // One Hardcover request for the whole chunk.
            let mut hardcover: HashMap<i64, HardcoverSeries> =
                match series_by_ids_query(&token, &ids).await {
                    Ok(m) => m,
                    Err(e) => {
                        error!("Hardcover series batch failed: {e}");
                        failed += chunk.len();
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        continue;
                    }
                };

            for (series_id, hc_id) in chunk {
                let Some(res) = i64::try_from(*hc_id)
                    .ok()
                    .and_then(|id| hardcover.remove(&id))
                else {
                    debug!(%series_id, hardcover_id = hc_id, "Series not found on Hardcover");
                    continue;
                };

                // Reload so the write reflects current data, then apply.
                match state.mongodb.series.find_by_id(*series_id).await {
                    Ok(Some(mut series)) => {
                        apply_hardcover_series(&mut series, res);
                        if let Err(e) = state.mongodb.series.update(&series).await {
                            failed += 1;
                            error!(%series_id, "save series failed: {e}");
                        }
                    }
                    Ok(None) => debug!(%series_id, "Series deleted during refresh"),
                    Err(e) => {
                        failed += 1;
                        error!(%series_id, "load series failed: {e}");
                    }
                }
            }

            // Breathing room for Hardcover between batches.
            tokio::time::sleep(Duration::from_secs(2)).await;
        }

        info!("series metadata refresh done: {failed} failures out of {total} series");
    });

    Ok(())
}

pub async fn update_all_series_metadata_handler(
    extract::State(state): extract::State<AppState>,
) -> Result<StatusCode, AppError> {
    spawn_series_metadata_refresh(state).await?;
    Ok(StatusCode::ACCEPTED)
}
