use axum::{Json, extract};
use serde::{Deserialize, Serialize};

use crate::{
    AppState, DEFAULT_PER_PAGE, MAX_PER_PAGE,
    error::AppError,
    library::{SortBy, book::Book},
};

#[derive(Serialize)]
pub struct LibraryBookResponse {
    #[serde(rename = "_id")]
    id: Option<String>,
    name: String,
    title: Option<String>,
    author: Option<String>,
    has_image: bool,
    series_name: Option<String>,
    series_position: Option<f64>,
}

impl From<Book> for LibraryBookResponse {
    fn from(book: Book) -> Self {
        Self {
            id: book.id.map(|id| id.to_hex()),
            name: book.name,
            title: book.title,
            author: book.author,
            has_image: book.has_image,
            series_name: book.series_name,
            series_position: book.series_position,
        }
    }
}

/// GET `/library/list?page=1&per_page=50&sort=title`
pub async fn library_list_handler(
    extract::State(state): extract::State<AppState>,
    extract::Query(params): extract::Query<PaginationParams>,
) -> Result<Json<ListResponse<LibraryBookResponse>>, AppError> {
    let (_, per_page) = params.normalized();

    let (books, total) = state
        .mongodb
        .books
        .fetch_page(params.skip(), per_page as i64, params.sort)
        .await?;

    Ok(Json(ListResponse::new(
        books.into_iter().map(LibraryBookResponse::from).collect(),
        total,
        &params,
        "/library/list",
    )))
}

#[derive(Debug, Deserialize)]
pub struct PaginationParams {
    #[serde(default = "default_page")]
    pub page: u64,
    #[serde(default = "default_per_page")]
    pub per_page: u64,
    #[serde(default)]
    pub sort: SortBy,
}

fn default_page() -> u64 {
    1
}
fn default_per_page() -> u64 {
    DEFAULT_PER_PAGE
}

impl PaginationParams {
    /// Clamp user input to sane values.
    pub fn normalized(&self) -> (u64, u64) {
        let page = self.page.max(1);
        let per_page = self.per_page.clamp(1, MAX_PER_PAGE);
        (page, per_page)
    }

    pub fn skip(&self) -> u64 {
        let (page, per_page) = self.normalized();
        (page - 1).saturating_mul(per_page).min(i64::MAX as u64)
    }
}

#[derive(Debug, Serialize)]
pub struct ListResponse<T> {
    pub data: Vec<T>,
    pub has_more: bool,
    /// URI of the next page, if there is one.
    pub next_page: Option<String>,
    pub page: u64,
    pub per_page: u64,
    pub total_items: u64,
    pub total_pages: u64,
}

impl<T> ListResponse<T> {
    pub fn new(
        data: Vec<T>,
        total_items: u64,
        params: &PaginationParams,
        base_path: &str, // e.g. "/library/list"
    ) -> Self {
        let (page, per_page) = params.normalized();
        let total_pages = total_items.div_ceil(per_page);
        let has_more = page < total_pages;
        let next_page = has_more.then(|| {
            format!(
                "{base_path}?page={}&per_page={per_page}&sort={}",
                page + 1,
                params.sort.as_str()
            )
        });

        Self {
            data,
            has_more,
            next_page,
            page,
            per_page,
            total_items,
            total_pages,
        }
    }
}
