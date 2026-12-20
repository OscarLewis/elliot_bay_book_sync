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
        openlibrary,
    },
};

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct BookSearchForm {
    pub title: Option<String>,
    pub author: Option<String>,
    pub series: Option<String>,
    pub series_position: Option<f64>,
    pub hardcover_id: Option<i64>,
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
    if form.hardcover_id.is_some() {
        debug!(
            form.hardcover_id,
            form.title, "Hardcover search triggered with HC ID already set"
        )
    }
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

#[axum::debug_handler]
pub(crate) async fn search_openlibrary_for_book_handler(
    extract::State(state): extract::State<AppState>,
    extract::Json(form): extract::Json<BookSearchForm>,
) -> Result<Json<Vec<OpenLibraryBookResult>>, AppError> {
    let title = form
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let author = form
        .author
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if title.is_none() && author.is_none() {
        return Err(AppError::BadRequest(
            "at least one of title or author is required".to_string(),
        ));
    }
    let res = state.openlibrary_client.search(title, author).await?;

    Ok(Json(res.docs.into_iter().map(Into::into).collect()))
}

#[derive(Debug, Serialize)]
pub struct OpenLibraryBookResult {
    pub work_key: String,
    pub url: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub authors: Vec<String>,
    pub first_publish_year: Option<i32>,
    pub edition_count: Option<u32>,
    pub cover_url: Option<String>,
    pub isbns: Vec<String>,
    pub languages: Vec<String>,
    pub series: Option<String>,
    pub series_position: Option<String>,
}

impl From<openlibrary::Doc> for OpenLibraryBookResult {
    fn from(d: openlibrary::Doc) -> Self {
        Self {
            url: d.url(),
            cover_url: d.cover_url('L'),
            work_key: d.key,
            title: d.title,
            subtitle: d.subtitle,
            authors: d.author_name,
            first_publish_year: d.first_publish_year,
            edition_count: d.edition_count,
            isbns: d.isbn,
            languages: d.language,
            series: d.series_name.into_iter().next(),
            series_position: d.series_position.into_iter().next(),
        }
    }
}
