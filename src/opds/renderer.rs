use crate::{
    AppState,
    api::{images::image_handler_with_quality, middleware::sync_auth_middleware},
    error::AppError,
    library::{SortBy, book::Book},
    opds::{ACQ_TYPE, feed_header, skip_for, write_entry},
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
use serde::Deserialize;
use std::fmt::Write;
use tower::ServiceExt;
use tower_http::services::ServeFile;
use tracing::debug;

/// A paginated acquisition feed. `path` is the route the feed is served at
/// (e.g. `/opds/{token}/all`) and is used for the prev/next links.
pub(crate) struct BookFeed<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub token: &'a str,
    pub path: &'a str,
    pub uri: &'a Uri,
    pub page: u64,
    pub sort: SortBy,
    pub books: &'a [Book],
    pub total: u64,
}

impl BookFeed<'_> {
    pub(crate) fn render(&self) -> Response {
        let base = format!("/opds/{}", self.token);
        let path = self.path;
        let sort = self.sort.as_str();

        let mut out = String::new();
        feed_header(
            &mut out,
            self.id,
            self.title,
            &self.uri.to_string(),
            &base,
            ACQ_TYPE,
        );

        // Only include a previous-page link when we're beyond the first page.
        if self.page > 1 {
            let _ = writeln!(
                out,
                r#"<link rel="previous" href="{path}?page={}&amp;sort={sort}" type="{ACQ_TYPE}"/>"#,
                self.page - 1,
            );
        }

        // Only include a next-page link when there are more books to show.
        let shown = skip_for(self.page).saturating_add(self.books.len() as u64);
        if shown < self.total {
            let _ = writeln!(
                out,
                r#"<link rel="next" href="{path}?page={}&amp;sort={sort}" type="{ACQ_TYPE}"/>"#,
                self.page + 1,
            );
        }

        for book in self.books {
            write_entry(&mut out, book, &base);
        }
        out.push_str("</feed>");

        ([(header::CONTENT_TYPE, ACQ_TYPE)], out).into_response()
    }
}
