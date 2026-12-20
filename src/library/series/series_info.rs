// TODO Series info handlers
// .route("/series/{series_id}/info", get(series_info_by_id_handler))
// .route("/series/info", get(all_series_info_handler))
use crate::{
    AppState,
    error::AppError,
    library::{book::Book, series::Series},
};
use axum::{Json, extract};
use mongodb::bson::oid::ObjectId;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeriesBookInfo {
    pub book_id: String,
    pub book_name: String,
    pub series_position: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SeriesInfoResponse {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub author_id: Option<String>,
    pub author_name: Option<String>,
    pub hardcover_id: Option<u64>,
    pub hardcover_slug: Option<String>,
    pub hardcover_description: Option<String>,
    pub has_hc_metadata: bool,
    pub series_books_count_disk: i64,
    pub series_primary_books_count_disk: i64,
    pub series_books_count: i64,
    pub series_primary_books_count: i64,
    pub is_completed: bool,
    pub contained_books: Vec<SeriesBookInfo>,
}

impl SeriesInfoResponse {
    pub fn from_series(series: Series, books: &HashMap<ObjectId, Book>) -> Result<Self, AppError> {
        let contained_books = series
            .contained_books
            .iter()
            .filter_map(|id| books.get(id).map(|b| SeriesBookInfo::from_book(*id, b)))
            .collect();

        Ok(Self {
            id: series.id.ok_or(AppError::InvalidObjectId)?.to_hex(),
            name: series.name,
            description: series.description,
            author_id: series.author_id.map(|a| a.to_hex()),
            author_name: series.author_name,
            hardcover_id: series.hardcover_id,
            hardcover_slug: series.hardcover_slug,
            hardcover_description: series.hardcover_description,
            has_hc_metadata: series.has_hc_metadata,
            series_books_count_disk: series.series_books_count_disk,
            series_primary_books_count_disk: series.series_primary_books_count_disk,
            series_books_count: series.series_books_count,
            series_primary_books_count: series.series_primary_books_count,
            is_completed: series.is_completed,
            contained_books,
        })
    }
}

impl SeriesBookInfo {
    fn from_book(id: ObjectId, book: &Book) -> Self {
        Self {
            book_id: id.to_hex(),
            book_name: book.title.clone().unwrap_or_else(|| book.name.clone()),
            series_position: book.series_position,
        }
    }
}

async fn build_series_info_response(
    state: &AppState,
    series: Vec<Series>,
) -> Result<Vec<SeriesInfoResponse>, AppError> {
    let ids: Vec<ObjectId> = series
        .iter()
        .flat_map(|s| s.contained_books.iter().copied())
        .collect();

    let books_by_id: HashMap<ObjectId, Book> = state
        .mongodb
        .books
        .fetch_by_ids(&ids)
        .await?
        .into_iter()
        .filter_map(|b| Some((b.id?, b)))
        .collect();

    series
        .into_iter()
        .map(|s| SeriesInfoResponse::from_series(s, &books_by_id))
        .collect()
}

pub async fn all_series_info(state: &AppState) -> Result<Vec<SeriesInfoResponse>, AppError> {
    let series = state.mongodb.series.find_all().await?;
    build_series_info_response(state, series).await
}

pub async fn series_info_by_id(
    state: &AppState,
    id: ObjectId,
) -> Result<SeriesInfoResponse, AppError> {
    let series = state
        .mongodb
        .series
        .find_by_id(id)
        .await?
        .ok_or_else(|| AppError::NotFound("series not found".to_string()))?;

    build_series_info_response(state, vec![series])
        .await?
        .pop()
        .ok_or_else(|| AppError::NotFound("series not found".to_string()))
}

pub async fn series_info_by_id_handler(
    extract::State(state): extract::State<AppState>,
    extract::Path(series_id): extract::Path<String>,
) -> Result<Json<SeriesInfoResponse>, AppError> {
    let id = ObjectId::parse_str(&series_id).map_err(|_| AppError::InvalidObjectId)?;
    Ok(Json(series_info_by_id(&state, id).await?))
}

pub async fn all_series_info_handler(
    extract::State(state): extract::State<AppState>,
) -> Result<Json<Vec<SeriesInfoResponse>>, AppError> {
    Ok(Json(all_series_info(&state).await?))
}
