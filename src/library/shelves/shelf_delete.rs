use crate::{AppState, error::AppError};
use axum::{extract, http::StatusCode};
use mongodb::bson::oid::ObjectId;
use tracing::debug;

/// DELETE `/shelves/{shelf_id}` request handler
pub(crate) async fn shelf_delete_handler(
    extract::State(state): extract::State<AppState>,
    extract::Path(shelf_id): extract::Path<String>,
) -> Result<StatusCode, AppError> {
    let shelf_id = ObjectId::parse_str(&shelf_id).map_err(|_| AppError::InvalidObjectId)?;

    let deleted = state.mongodb.shelves.delete(shelf_id).await?;
    if !deleted {
        return Err(AppError::NotFound("shelf not found".to_string()));
    }

    debug!(%shelf_id, "Shelf deleted");

    Ok(StatusCode::NO_CONTENT)
}
