pub mod authors;
pub mod book;
mod download;
mod export_library_list;
pub mod kepubify;
mod library_list_handler;
pub mod polish;
pub mod search;
pub mod series;
pub mod shelves;
pub mod sync;
pub mod upload;
pub use download::library_ui_download_handler;
pub use export_library_list::export_book_list_handler;
pub use library_list_handler::library_list_handler;
use serde::Deserialize;
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortBy {
    #[default]
    Title,
    Series,
    Author,
}

impl SortBy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Series => "series",
            Self::Author => "author",
        }
    }
}
