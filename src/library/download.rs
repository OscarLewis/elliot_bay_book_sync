use crate::{AppState, error::AppError};
use axum::{
    body::Body,
    extract,
    http::{HeaderMap, HeaderValue, Method, Request, header},
    response::{IntoResponse, Response},
};
use mongodb::bson::oid::ObjectId;
use tower::ServiceExt;
use tower_http::services::ServeFile;
use tracing::debug;

/// GET /books/{book_id}/download
pub async fn library_ui_download_handler(
    extract::State(state): extract::State<AppState>,
    extract::Path(book_id): extract::Path<String>,
    method: Method,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let oid = ObjectId::parse_str(&book_id).map_err(|_| AppError::InvalidObjectId)?;

    let book = state
        .mongodb
        .books
        .find_by_id(oid)
        .await?
        .ok_or_else(|| AppError::NotFound("Book not found in database".into()))?;

    let filename = book
        .path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| AppError::NotFound("Invalid book filename".into()))?
        .to_string();

    debug!(
        id=?book.id,
        title=book.title, "UI library download request received for book"
    );

    // ServeFile streams from disk and handles Range and conditional requests.
    let mut request = Request::builder()
        .method(method)
        .uri("/")
        .body(Body::empty())?;

    *request.headers_mut() = headers;

    let mut response = ServeFile::new(&book.path)
        .oneshot(request)
        .await
        .into_response();

    if let Ok(value) = HeaderValue::from_str(&format!(
        r#"attachment; filename="{}""#,
        filename.replace('"', "")
    )) {
        response
            .headers_mut()
            .insert(header::CONTENT_DISPOSITION, value);
    }

    Ok(response)
}
