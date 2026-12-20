use crate::{
    AppState,
    api::{images::image_handler_with_quality, middleware::sync_auth_middleware},
    error::AppError,
    library::{SortBy, book::Book},
    opds::{ACQ_TYPE, BookFeed, PAGE_SIZE, PageParams, feed_header, skip_for, write_entry},
};
use axum::{
    Router,
    body::Body,
    extract::{OriginalUri, Path, Query, State},
    http::{HeaderMap, HeaderValue, Method, Request, Uri, header},
    middleware,
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::Utc;
use mongodb::bson::oid::ObjectId;
use reqwest::StatusCode;
use serde::Deserialize;
use std::{collections::HashMap, fmt::Write};
use tower::ServiceExt;
use tower_http::services::ServeFile;
use tracing::debug;

/// GET /opds/{token}/shelf/{shelf_slug}?page=N
///
/// Shelves ignore device subscriptions: any valid token sees the whole shelf.
pub(super) async fn shelf_books(
    State(state): State<AppState>,
    Path((token, shelf_slug)): Path<(String, String)>,
    OriginalUri(uri): OriginalUri,
) -> Result<Response, AppError> {
    debug!(%uri, %shelf_slug, "OPDS shelf request");

    let params = match Query::<PageParams>::try_from_uri(&uri) {
        Ok(Query(params)) => params,
        Err(err) => {
            debug!(%err, "OPDS shelf query rejected");
            return Ok((StatusCode::BAD_REQUEST, err.to_string()).into_response());
        }
    };
    let shelf = state
        .mongodb
        .shelves
        .find_by_slug(&shelf_slug)
        .await?
        .ok_or_else(|| AppError::NotFound("Shelf not found".into()))?;

    let page = params.page();
    let sort = params.sort;
    let skip = skip_for(page);

    let (books, total) = state
        .mongodb
        .books
        .fetch_page_by_ids(&shelf.contained_books, skip, PAGE_SIZE, sort)
        .await?;

    Ok(BookFeed {
        id: &format!("urn:ebbooks:shelf:{}", shelf.ebbooks_slug),
        title: &shelf.title,
        token: &token,
        path: &format!("/opds/{token}/shelf/{}", shelf.ebbooks_slug),
        uri: &uri,
        page,
        sort,
        books: &books,
        total,
    }
    .render())
}
