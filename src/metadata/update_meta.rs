use crate::{
    AppState,
    error::AppError,
    library::{authors::scan_authors, book::Book, polish::replace_book_cover, series::scan_series},
    metadata::{
        epub::parse::parse_metadata_ebook, extract_images::extract_imgs_for_books,
        fetch_meta::fetch_metadata_for_book, match_results::match_metadata_for_book,
    },
};
use chrono::Utc;
use strsim::jaro_winkler;
use tracing::debug;

pub async fn update_metadata(
    state: AppState,
    books_needing_metadata: Vec<Book>,
) -> Result<(), AppError> {
    // TODO - Somewhere this is wiping previous metadata for books that already have metadata. Need to figure out why.

    for mut book in books_needing_metadata {
        let metadata = parse_metadata_ebook(book.path.clone().into()).await?;
        debug!(
            book_name = %book.name,
            book_id = ?book.id,
            "Book loaded for metadata update"
        );

        let book_id = book.id.ok_or(AppError::InvalidObjectId)?;
        let before = book.clone();
        let had_metadata = before.has_metadata;
        if let Some(token) = state.hardcover_api_token.as_deref() {
            debug!(
                book_id = ?book_id,
                hardcover_api_enabled = true,
                "Updating metadata for book using Hardcover"
            );

            let search_results = fetch_metadata_for_book(token, &book.name, &metadata).await?;
            let result = match_metadata_for_book(&book.name, search_results, &metadata).await?;

            let mut authors = result
                .contributions
                .iter()
                .filter_map(|c| c.author.as_ref());

            let author = match metadata.author.as_deref() {
                Some(epub) => authors.max_by(|a, b| {
                    jaro_winkler(epub, &a.name).total_cmp(&jaro_winkler(epub, &b.name))
                }),
                None => authors.next(),
            };

            book.hardcover_id = Some(result.id);
            book.hardcover_slug = Some(result.slug);
            book.title = Some(result.title);
            book.description = result.description;

            book.hardcover_author_id = author.map(|a| a.id); // new field on Book
            book.author = author.map(|a| a.name.clone());

            book.hardcover_series_id = result
                .featured_series
                .as_ref()
                .and_then(|series| series.series.as_ref())
                .and_then(|series| series.id)
                .map(|id| id as u64);

            book.series_name = result
                .featured_series
                .as_ref()
                .and_then(|series| series.series.as_ref())
                .and_then(|series| series.name.clone());

            book.series_position = result
                .featured_series
                .as_ref()
                .and_then(|series| series.position);

            book.hardcover_img_id = result
                .image
                .as_ref()
                .and_then(|image| image.id as Option<u64>);

            book.hardcover_img_url = result.image.as_ref().and_then(|image| image.url.clone());

            let openlibrary_res = state
                .openlibrary_client
                .search(metadata.title.as_deref(), metadata.author.as_deref())
                .await?;

            let openlibrary_title = openlibrary_res.docs.first().map(|d| d.title.clone());
            let openlibrary_author_id = openlibrary_res.docs.first().map(|d| d.author_key.clone());
            let openlibrary_series_key = openlibrary_res.docs.first().map(|d| d.series_key.clone());

            book.openlibrary_work = openlibrary_res
                .docs
                .first()
                .map(|d| d.key.trim_start_matches("/works/").to_string());

            book.openlibrary_author_id =
                openlibrary_author_id.and_then(|keys| keys.into_iter().next());

            book.openlibrary_series_id =
                openlibrary_series_key.and_then(|keys| keys.into_iter().next());

            debug!(
                title = book.title,
                openlibrary_title = openlibrary_title,
                openlibrary_work = book.openlibrary_work,
                openlibrary_author_id = book.openlibrary_author_id,
                openlibrary_series_id = book.openlibrary_series_id,
                "OpenLibrary work found for book"
            );

            book.has_metadata = true;
        } else {
            debug!(
                book_id = ?book_id,
                hardcover_api_enabled = false,
                "Updating metadata for book using epub metadata"
            );

            book.title = metadata.title;
            book.author = metadata.author;
            book.has_metadata = true;
        }
        let same = book.same_metadata(&before);
        debug!(book_id = ?book_id, had_metadata, same, "Metadata comparison");
        if had_metadata && book.same_metadata(&before) {
            debug!(book_id = ?book_id, "Metadata unchanged, skipping update");
            continue;
        }
        book.modified_at = Utc::now();
        state.mongodb.books.update(book_id, &book).await?;
    }

    let books_needing_images = state.mongodb.books.find_books_needing_images().await?;

    extract_and_store_imgs(books_needing_images, state.clone()).await?;
    // scan_authors(state.clone()).await?;
    // scan_series(state).await?;

    debug!("Finished metadata refresh");
    Ok(())
}

/// Extract images and persist the image fields with a partial update.
/// For batch callers that don't hold a mutable `Book` to write afterwards.
pub(crate) async fn extract_and_store_imgs(
    book_list: Vec<Book>,
    state: AppState,
) -> Result<(), AppError> {
    let results = extract_imgs_for_books(book_list, state.clone(), true).await?;

    for (book_id, path) in results {
        let path_str = path.to_string_lossy();

        if !state.mongodb.books.set_image(book_id, &path_str).await? {
            tracing::warn!(book_id = %book_id, "set_image matched no document");
            continue;
        }

        if let Some(ebook_polish) = state.ebook_polish_path.clone() {
            let book = state
                .mongodb
                .books
                .find_by_id(book_id)
                .await?
                .ok_or_else(|| AppError::NotFound(format!("book {book_id} not found")))?;

            replace_book_cover(
                &state.mongodb.books,
                book_id,
                ebook_polish,
                &book.path,
                &path,
            )
            .await?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::AppConfig, library::book::Book, test_helpers::AppTestContext};
    use std::path::PathBuf;
    use test_context::test_context;
    use test_log::test;
    use tracing::debug;

    #[test_context(AppTestContext)]
    #[test(tokio::test)]
    async fn test_update_metadata(
        ctx: &mut AppTestContext,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let epub_path = PathBuf::from(
            "test ebooks/Absolute Martian Manhunter Vol. 1_ Martian Vision - Deniz Camp.epub",
        );

        assert!(
            epub_path.exists(),
            "Test EPUB fixture not found: {}",
            epub_path.display()
        );

        let mut book = Book::from_path(epub_path);

        let book_id = ctx.state.mongodb.books.insert(&mut book).await?;

        let state = ctx.state.clone();

        update_metadata(state.clone(), vec![book]).await?;

        let updated = state
            .mongodb
            .books
            .find_by_id(book_id)
            .await?
            .expect("Book should still exist");

        debug!(?updated, "Updated book");
        assert!(updated.has_metadata);

        Ok(())
    }
}
