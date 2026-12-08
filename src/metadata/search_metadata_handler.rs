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
) -> Result<Json<Vec<BookSearchResult>>, AppError> {
    Ok(Json(search_hc_for_book(&state, form).await?))
}

#[derive(Debug, Serialize)]
pub struct BookSearchResult {
    #[serde(flatten)]
    pub book: IntermediateBookSearchResult,
    pub is_best_match: bool,
}
// TODO Order matches by priority with the best result first - flag it in response no need for this weird json {} {}

pub(crate) async fn search_hc_for_book(
    state: &AppState,
    form: BookSearchForm,
) -> Result<Vec<BookSearchResult>, AppError> {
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
    let mut results = fetch_metadata_for_book(token, &title, &metadata).await?;
    let best = match_metadata_for_book(&title, results.clone(), &metadata).await?;

    debug!(?best, "Matched Hardcover search result for book");

    // Drop the best match from the list so it isn't returned twice
    results.retain(|book| book.id != best.id);

    let best = BookSearchResult {
        book: best,
        is_best_match: true,
    };
    let others = results.into_iter().map(|book| BookSearchResult {
        book,
        is_best_match: false,
    });

    Ok(std::iter::once(best).chain(others).collect())
}
