// TODO implement a search feature

mod mongo;
mod query;
pub(crate) use query::{Query, parse};

use axum::{Json, Router, extract};
use serde::{Deserialize, Serialize};

use crate::{AppState, api::book_info::BookInfoResponse, error::AppError, library::SortBy};

const DEFAULT_PER_PAGE: i64 = 24;
const MAX_PER_PAGE: i64 = 100;
const MAX_QUERY_CHARS: usize = 256;

#[derive(Debug, Deserialize)]
pub struct SearchParams {
    /// Raw search string, e.g. `wind a:brandon`.
    #[serde(default)]
    q: String,
    /// 1-based page number.
    page: Option<u64>,
    per_page: Option<i64>,
    sort: Option<SortBy>,
}

#[derive(Debug, Serialize)]
pub struct SearchResponse {
    books: Vec<BookInfoResponse>,
    total: u64,
    page: u64,
    per_page: i64,
    total_pages: u64,
}

pub(crate) async fn search_books(
    extract::State(state): extract::State<AppState>,
    extract::Query(params): extract::Query<SearchParams>,
) -> Result<Json<SearchResponse>, AppError> {
    let raw: String = params.q.chars().take(MAX_QUERY_CHARS).collect();
    let query = parse(&raw);

    let page = params.page.unwrap_or(1).max(1);
    let per_page = params
        .per_page
        .unwrap_or(DEFAULT_PER_PAGE)
        .clamp(1, MAX_PER_PAGE);
    let skip = (page - 1).saturating_mul(per_page as u64);
    let sort = params.sort.unwrap_or(SortBy::Title);

    let (books, total) = state
        .mongodb
        .books
        .search(&query, skip, per_page, sort)
        .await?;

    Ok(Json(SearchResponse {
        books: books.into_iter().map(BookInfoResponse::from).collect(),
        total,
        page,
        per_page,
        total_pages: total.div_ceil(per_page as u64),
    }))
}
