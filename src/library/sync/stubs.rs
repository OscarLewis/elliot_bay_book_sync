use std::collections::HashMap;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{OriginalUri, Path, State},
    http::{HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::any,
};
use serde_json::json;
use tracing::info;

use crate::{
    AppState,
    api::make_requests::{get_store_url_for_current_request, redirect_or_proxy_request},
    error::AppError,
};

pub async fn dummy_proxy_handler(
    State(state): State<AppState>,
    OriginalUri(uri): OriginalUri,
    method: Method,
    headers: HeaderMap,
    Path(params): Path<HashMap<String, String>>,
    body: Bytes,
) -> Result<Response, AppError> {
    info!(
        method = %method,
        path = %uri.path().rsplit("/v1/").next().unwrap_or_default(),
        proxy_kobo_store = state.config.proxy_kobo_store,
        "Unimplemented Kobo request received"
    );

    if state.config.proxy_kobo_store {
        let token = params.get("token").cloned().unwrap_or_default();
        let store_url = get_store_url_for_current_request(state.clone(), &uri, &token).await?;

        return Ok(redirect_or_proxy_request(
            &state.req_client,
            state.config.proxy_kobo_store,
            method,
            &store_url,
            headers,
            body,
            None,
        )
        .await
        .into_response());
    }

    // Return empty 200 OK to keep Nickel happy when not proxying
    Ok((StatusCode::OK, Json(json!({}))).into_response())
}

pub async fn wishlist_stub_handler() -> impl IntoResponse {
    Json(json!({
        "Items": [],
        "Page": 0,
        "PageSize": 100,
        "TotalCount": 0
    }))
}
