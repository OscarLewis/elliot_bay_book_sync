use crate::{AppState, error::AppError};
use axum::{extract, http::header, response::IntoResponse};

pub async fn export_book_list_handler(
    extract::State(state): extract::State<AppState>,
) -> Result<impl IntoResponse, AppError> {
    let books = state.mongodb.books.fetch_titles_and_authors().await?;

    let text: String = books
        .iter()
        .map(|(title, author)| {
            let author = author.as_deref().unwrap_or("Unknown author");
            format!("{title} - {author}\n")
        })
        .collect();

    Ok((
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"books.txt\"",
            ),
        ],
        text,
    ))
}
