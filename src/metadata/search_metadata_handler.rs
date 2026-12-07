use axum::{Json, extract};
use serde::{Deserialize, Serialize};
use tracing::debug;

use crate::{
    AppState,
    error::AppError,
    metadata::{
        self,
        epub::parse::EpubDiskMetadata,
        fetch_meta::{IntermediateBookSearchResult, fetch_metadata_for_book},
        match_results::match_metadata_for_book,
    },
};

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct BookSearchForm {
    pub title: Option<String>,
    pub author: Option<String>,
    pub series: Option<String>,
    pub series_position: Option<f64>,
}

#[axum::debug_handler]
pub(crate) async fn search_hc_for_book_handler(
    extract::State(state): extract::State<AppState>,
    extract::Json(form): extract::Json<BookSearchForm>,
) -> Result<Json<BookSearchResult>, AppError> {
    Ok(Json(search_hc_for_book(&state, form).await?))
}

#[derive(Debug, Serialize)]
pub struct BookSearchResult {
    pub matched_book: IntermediateBookSearchResult,
    pub all_results: Vec<IntermediateBookSearchResult>,
}

pub(crate) async fn search_hc_for_book(
    state: &AppState,
    form: BookSearchForm,
) -> Result<BookSearchResult, AppError> {
    let Some(token) = state.hardcover_api_token.as_deref() else {
        return Err(AppError::Internal(
            "Hardcover API token not set".to_string(),
        ));
    };

    if form.title.is_none() && form.author.is_none() && form.series.is_none() {
        return Err(AppError::BadRequest(
            "At least one search field is required".to_string(),
        ));
    }

    let metadata = EpubDiskMetadata {
        title: form.title.clone(),
        author: form.author,
        series: form.series,
        series_position: form.series_position,
    };

    let title = form.title.unwrap_or_default();
    let results = fetch_metadata_for_book(token, &title, &metadata).await?;
    let matched_book = match_metadata_for_book(&title, results.clone(), &metadata).await?;

    debug!(?matched_book, "Matched Hardcover search result for book");

    Ok(BookSearchResult {
        matched_book,
        all_results: results,
    })
}
