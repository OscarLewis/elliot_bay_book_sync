use crate::{
    AppState,
    api::{images::image_handler_with_quality, middleware::sync_auth_middleware},
    error::AppError,
    library::{SortBy, book::Book},
    opds::shelf_router::shelf_books,
};
use axum::{
    Router,
    body::Body,
    extract::{OriginalUri, Path, Query, State},
    http::{HeaderMap, HeaderValue, Method, Request, header},
    middleware,
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::Utc;
use mongodb::bson::oid::ObjectId;
use serde::Deserialize;
use std::fmt::Write;
use tower::ServiceExt;
use tower_http::services::ServeFile;
use tracing::debug;
mod opds_search;
mod renderer;
mod shelf_router;
pub(crate) use opds_search::{opds_search, opds_search_description};
pub(crate) use renderer::BookFeed;
const PAGE_SIZE: i64 = 40;
const NAV_TYPE: &str = "application/atom+xml;profile=opds-catalog;kind=navigation";
const ACQ_TYPE: &str = "application/atom+xml;profile=opds-catalog;kind=acquisition";
const SEARCH_TYPE: &str = "application/opensearchdescription+xml";

/// Same pattern as `kobo_routes`
/// auth layer is applied last, so every route above it is protected.
pub fn opds_routes(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/opds/{token}", get(root))
        .route("/opds/{token}/", get(root))
        .route("/opds/{token}/all", get(all_books))
        .route("/opds/{token}/shelf/{shelf_slug}", get(shelf_books))
        .route("/opds/{token}/download/{book_id}", get(download))
        // Same handler as the Kobo cover route, but without the Governor limiter
        .route(
            "/opds/{token}/cover/{book_uuid}/{width}/{height}/{quality}/{is_greyscale}",
            get(image_handler_with_quality),
        )
        .route("/opds/{token}/search.xml", get(opds_search_description))
        .route("/opds/{token}/search/{query}", get(opds_search))
        .route_layer(middleware::from_fn_with_state(state, sync_auth_middleware))
}

/// Returns `None` for the legacy library-wide key, or the device's
/// subscribed book IDs for a registered device token.
async fn subscribed_book_ids(
    state: &AppState,
    token: &str,
) -> Result<Option<Vec<ObjectId>>, AppError> {
    // The legacy key retains access to the entire library.
    if token == state.config.ebbooks_auth_key {
        return Ok(None);
    }

    // A non-legacy token must belong to a registered device.
    let device = state
        .mongodb
        .devices
        .find_by_sync_key(token)
        .await?
        .ok_or_else(|| AppError::NotFound("Device not found".into()))?;

    Ok(Some(device.subscribed_books))
}

#[derive(Deserialize)]
pub(crate) struct PageParams {
    page: Option<u64>,
    #[serde(default)]
    sort: SortBy,
}

impl PageParams {
    /// 1-based page number, clamped to at least 1.
    fn page(&self) -> u64 {
        self.page.unwrap_or(1).max(1)
    }
}

/// Number of books to skip for a 1-based page number.
fn skip_for(page: u64) -> u64 {
    page.saturating_sub(1)
        .saturating_mul(PAGE_SIZE as u64)
        .min(i64::MAX as u64)
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn feed_header(
    out: &mut String,
    id: &str,
    title: &str,
    self_href: &str,
    start_href: &str,
    kind: &str,
) {
    let _ = write!(
        out,
        r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:dc="http://purl.org/dc/terms/" xmlns:opds="http://opds-spec.org/2010/catalog">
<id>{}</id><title>{}</title><updated>{}</updated>
<author><name>ebbooks</name></author>
<link rel="self" href="{}" type="{kind}"/>
<link rel="start" href="{}" type="{NAV_TYPE}"/>
<link rel="search" href="{}/search.xml" type="{SEARCH_TYPE}"/>
"#,
        esc(id),
        esc(title),
        Utc::now().to_rfc3339(),
        esc(self_href),
        esc(start_href),
        esc(start_href),
    );
}

/// GET /opds/{token}
async fn root(Path(token): Path<String>, OriginalUri(uri): OriginalUri) -> Response {
    let base = format!("/opds/{token}");
    let mut out = String::new();
    feed_header(
        &mut out,
        "urn:ebbooks:root",
        "ebbooks",
        &uri.to_string(),
        &base,
        NAV_TYPE,
    );
    let _ = write!(
        out,
        r#"<entry><title>All books</title><id>urn:ebbooks:all</id><updated>{}</updated>
<content type="text">Browse the whole library</content>
<link rel="subsection" href="{base}/all" type="{ACQ_TYPE}"/></entry>
</feed>"#,
        Utc::now().to_rfc3339(),
    );
    ([(header::CONTENT_TYPE, NAV_TYPE)], out).into_response()
}

/// GET /opds/{token}/all?page=N
async fn all_books(
    State(state): State<AppState>,
    Path(token): Path<String>,
    OriginalUri(uri): OriginalUri,
    Query(params): Query<PageParams>,
) -> Result<Response, AppError> {
    let page = params.page();
    let sort = params.sort;
    let skip = skip_for(page);

    debug!(page, ?sort, skip, "OPDS request received");

    // The legacy key sees the whole library. Device keys only see
    // books that have been subscribed to that device.
    let (books, total) = match subscribed_book_ids(&state, &token).await? {
        None => {
            state
                .mongodb
                .books
                .fetch_page(skip, PAGE_SIZE, sort)
                .await?
        }
        Some(ids) => {
            state
                .mongodb
                .books
                .fetch_page_by_ids(&ids, skip, PAGE_SIZE, sort)
                .await?
        }
    };

    Ok(BookFeed {
        id: "urn:ebbooks:all",
        title: "Books",
        token: &token,
        path: &format!("/opds/{token}/all"),
        uri: &uri,
        page,
        sort,
        books: &books,
        total,
    }
    .render())
}

fn mime_for(book: &Book) -> &'static str {
    match book.initial_format.as_deref() {
        Some("epub") | Some("kepub") => "application/epub+zip",
        Some("pdf") => "application/pdf",
        Some("cbz") => "application/vnd.comicbook+zip",
        Some("mobi") => "application/x-mobipocket-ebook",
        _ => "application/octet-stream",
    }
}

fn write_entry(out: &mut String, book: &Book, base: &str) {
    let Some(id) = book.id else { return };
    let hex = id.to_hex();
    let title = book.title.as_deref().unwrap_or(&book.name);

    let _ = write!(
        out,
        "<entry><title>{}</title><id>urn:ebbooks:book:{hex}</id><updated>{}</updated>",
        esc(title),
        book.modified_at.to_rfc3339()
    );
    if let Some(author) = &book.author {
        let _ = write!(out, "<author><name>{}</name></author>", esc(author));
    }

    // OPDS has no standard series field, so surface it in the summary
    let mut summary = String::new();
    if let Some(series) = &book.series_name {
        match book.series_position {
            Some(pos) => {
                let _ = write!(summary, "{series} #{pos}\n\n");
            }
            None => {
                let _ = write!(summary, "{series}\n\n");
            }
        }
    }
    if let Some(desc) = &book.description {
        summary.push_str(desc);
    }
    if !summary.is_empty() {
        let _ = write!(out, r#"<summary type="text">{}</summary>"#, esc(&summary));
    }

    // The image handler returns 404 if has_image is false, so only link when present
    if book.has_image {
        let _ = write!(
            out,
            r#"<link rel="http://opds-spec.org/image" href="{base}/cover/{hex}/600/900/85/false" type="image/jpeg"/>"#
        );
        let _ = write!(
            out,
            r#"<link rel="http://opds-spec.org/image/thumbnail" href="{base}/cover/{hex}/150/225/75/false" type="image/jpeg"/>"#
        );
    }
    let _ = write!(
        out,
        r#"<link rel="http://opds-spec.org/acquisition" href="{base}/download/{hex}" type="{}"/>"#,
        mime_for(book)
    );
    out.push_str("</entry>\n");
}

/// GET /opds/{token}/download/{book_id}
async fn download(
    State(state): State<AppState>,
    Path((token, book_id)): Path<(String, String)>,
    method: Method,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let oid = ObjectId::parse_str(&book_id).map_err(|_| AppError::InvalidObjectId)?;

    // A valid device token does not grant access to every book.
    // The legacy key is exempt because it has library-wide access.
    if let Some(book_ids) = subscribed_book_ids(&state, &token).await? {
        if !book_ids.contains(&oid) {
            return Err(AppError::NotFound("Book not found".into()));
        }
    }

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
        title=book.title, "OPDS Download request received for book"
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

// TODO Add tests for OPDS routes that are equivilent to what KoReader uses.
// Currently OPDS does not work.
