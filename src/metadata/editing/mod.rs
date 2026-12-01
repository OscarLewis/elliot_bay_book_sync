/// Module for editing metadata of books.
use crate::AppState;
use axum::{Router, extract, routing::post};

pub fn editing_routes(state: AppState) -> Router<AppState> {
    Router::new()
        .route("/metadata/edit", post(edit_metadata_handler))
        .with_state(state)
}

#[axum::debug_handler]
pub async fn edit_metadata_handler(extract::State(state): extract::State<AppState>) {
    // TODO Implement metadata editing handler
    todo!()
}
