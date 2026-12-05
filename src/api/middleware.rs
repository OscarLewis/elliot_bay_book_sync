use crate::AppState;
use axum::{
    body::Body,
    extract::{Path, State},
    http::{Request, StatusCode},
    middleware::Next,
    response::Response,
};
use serde::Deserialize;
use tracing::debug;

#[derive(Deserialize)]
pub struct TokenParam {
    token: String,
}

/// Middleware to check if the provided token matches the configured auth key.
/// If the token is valid, the request is passed to the next handler;
/// otherwise, a 401 Unauthorized response is returned.
/// sync key or the configured legacy auth key.
pub async fn sync_auth_middleware(
    Path(TokenParam { token }): Path<TokenParam>,
    State(state): State<AppState>,
    req: Request<Body>,
    next: Next,
) -> Result<Response, StatusCode> {
    let valid_token = if token == state.config.ebbooks_auth_key {
        true
    } else {
        state
            .mongodb
            .devices
            .find_by_sync_key(&token)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .is_some()
    };

    if valid_token {
        debug!("Sync auth middleware passed successfully");
        Ok(next.run(req).await)
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}
