use axum::{
    body::Body,
    http::{Request, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use tracing::{Level, enabled, trace};

/// Max request body size buffered for trace logging.
const MAX_LOGGED_BODY: usize = 1024 * 1024;

/// Logs every incoming request (including its body) at TRACE level.
///
/// When TRACE is disabled for this target, the request passes through
/// untouched and the body is never buffered.
pub async fn log_with_body(req: Request<Body>, next: Next) -> Response {
    if !enabled!(Level::TRACE) {
        return next.run(req).await;
    }

    let (parts, body) = req.into_parts();

    let bytes = match axum::body::to_bytes(body, MAX_LOGGED_BODY).await {
        Ok(bytes) => bytes,
        Err(err) => {
            trace!(
                method = %parts.method,
                uri = %parts.uri,
                error = %err,
                "Failed to buffer request body"
            );
            return (StatusCode::PAYLOAD_TOO_LARGE, "request body too large").into_response();
        }
    };

    trace!(
        method = %parts.method,
        uri = %parts.uri,
        headers = ?parts.headers,
        body = ?bytes,
        "Incoming request"
    );

    let req = Request::from_parts(parts, Body::from(bytes));
    next.run(req).await
}
